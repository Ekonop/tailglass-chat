// Tailglass Chat — browser client.
//
// The TCH1 envelope, port numbers, and invite parsing all come from the Rust
// core (compiled to wasm in pkg/tailglass_web.js). This file wires the DOM,
// animated onboarding/sign-in flow, Reverse OTP sheet, and responsive chat
// workspace to that engine.

import init, {
  packText, packHello, packFile, unpackEnvelope, ports,
} from "../pkg/tailglass_web.js";
import { ProfileClient } from "./profile.js";
import { VerificationFlow, isMobile, whatsappWebLink } from "./verify.js";

const DERP_MAP_URL = new URL("./derpmap.json", location.href).toString();
const KEY_STORAGE = "tailglass-web-key";
const ONBOARDED_KEY = "tailglass-onboarded";
const SALT_CACHE_PREFIX = "tailglass-salt:";
const SETTINGS_KEY = "tailglass-settings";

const DEFAULT_SETTINGS = {
  displayName: "",
  enterToSend: true,
  autoplayVoice: false,
  notifications: true,
  derpMapUrl: "",
};

function loadSettings() {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    return raw ? { ...DEFAULT_SETTINGS, ...JSON.parse(raw) } : { ...DEFAULT_SETTINGS };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

function saveSettingsLocal(s) {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
  } catch { /* ignore quota */ }
}

function effectiveDerpMapUrl() {
  const custom = (settings.derpMapUrl || "").trim();
  return custom || DERP_MAP_URL;
}

function syncedProfilePayload() {
  return {
    schemaVersion: 1,
    displayName: settings.displayName || "",
    settings: {
      enterToSend: settings.enterToSend !== false,
      autoplayVoice: Boolean(settings.autoplayVoice),
      notifications: settings.notifications !== false,
      // derpMapUrl is intentionally device-local and excluded from cloud sync.
    },
  };
}

function applyRestoredProfile(row) {
  if (!row || !row.data) return;
  profileVersion = row.version || 1;
  const d = row.data;
  if (typeof d.displayName === "string") settings.displayName = d.displayName;
  if (d.settings && typeof d.settings === "object") {
    if (typeof d.settings.enterToSend === "boolean") settings.enterToSend = d.settings.enterToSend;
    if (typeof d.settings.autoplayVoice === "boolean") settings.autoplayVoice = d.settings.autoplayVoice;
    if (typeof d.settings.notifications === "boolean") settings.notifications = d.settings.notifications;
  }
  saveSettingsLocal(settings);
  if (profileClient.handle) updateIdentityUI(profileClient.handle);
}

function setComposerEnabled(enabled) {
  $("msg").disabled = !enabled;
  $("send").disabled = !enabled;
  $("file").disabled = !enabled;
  $("ptt").disabled = !enabled;
  if (!enabled) {
    $("msg").placeholder = "Start a room or join with an invite to message";
  } else {
    $("msg").placeholder = settings.enterToSend
      ? "Message — Enter to send, Shift+Enter for newline"
      : "Message — Shift+Enter or Ctrl+Enter to send";
  }
}

function isNearBottom(el) {
  return el.scrollHeight - el.scrollTop - el.clientHeight < 96;
}

const $ = (id) => document.getElementById(id);

let P = { legacy: 1, control: 100, text: 101, file: 102, voice: 103 };
let settings = loadSettings();
let profileVersion = 0;
let listener = null;   // { addr, privateKeyJSON, close }
let ourAddr = "";      // our listener address
let peerAddr = "";     // active peer address
let authMode = "signin";
let otpCountdown = null;

const profileClient = new ProfileClient();

// ---- toast notifications --------------------------------------------------
function toast(message, kind = "") {
  const host = $("toast-host");
  if (!host) return;
  const el = document.createElement("div");
  el.className = "toast" + (kind ? ` ${kind}` : "");
  el.textContent = message;
  host.append(el);
  setTimeout(() => el.remove(), 3200);
}

// ---- onboarding & sign-in flow -------------------------------------------
const OB_STEPS = {
  intro: $("ob-intro"),
  auth: $("ob-auth"),
  otp: $("ob-otp"),
};

function showObStep(name) {
  for (const [k, el] of Object.entries(OB_STEPS)) {
    const active = k === name;
    el.hidden = !active;
    el.classList.toggle("active", active);
  }
  document.querySelectorAll(".ob-dot").forEach((d) => {
    d.classList.toggle("active", d.dataset.dot === name);
  });
}

function openOnboarding(step = "intro") {
  const ob = $("onboarding");
  ob.classList.remove("leaving", "hidden");
  showObStep(step);
}

function closeOnboarding() {
  localStorage.setItem(ONBOARDED_KEY, "1");
  const ob = $("onboarding");
  ob.classList.add("leaving");
  setTimeout(() => ob.classList.add("hidden"), 260);
}

function friendlyError(codeOrMsg) {
  const s = String(codeOrMsg || "");
  if (s.includes("invalid_credentials")) return "That handle and password don't match.";
  if (s.includes("handle_taken")) return "That handle is taken — try another.";
  if (s.includes("invalid_handle")) return "Handle must be 3–32 chars (lowercase letters, numbers, . _ -).";
  if (s.includes("rate_limited")) return "Too many attempts. Please wait a moment and try again.";
  if (s.includes("unauthorized")) return "Your session expired. Please sign in again.";
  if (s.includes("conflict")) return "Your profile was updated elsewhere. Refresh and try again.";
  if (s.includes("not_configured")) return "This feature isn't configured on the server yet.";
  return s || "Something went wrong. Please try again.";
}

function setAuthMode(mode) {
  authMode = mode;
  const isSignIn = mode === "signin";
  $("tab-signin").classList.toggle("active", isSignIn);
  $("tab-signin").setAttribute("aria-selected", String(isSignIn));
  $("tab-signup").classList.toggle("active", !isSignIn);
  $("tab-signup").setAttribute("aria-selected", String(!isSignIn));
  $("auth-heading").textContent = isSignIn ? "Sign in" : "Create account";
  $("auth-submit").textContent = isSignIn ? "Sign in" : "Create encrypted profile";
  $("auth-password").autocomplete = isSignIn ? "current-password" : "new-password";
  $("auth-confirm-field").hidden = isSignIn;
  $("auth-norecovery-row").hidden = isSignIn;
  $("auth-error").hidden = true;
}

function updateIdentityUI(handle, verified = false) {
  const display = (settings.displayName || "").trim();
  const label = display && handle ? `${display} (@${handle})` : handle || "Guest";
  $("user-label").textContent = label;
  $("user-avatar").textContent = (display || handle || "G").slice(0, 1).toUpperCase();
  $("user-sub").textContent = verified
    ? "WhatsApp checked · Encrypted profile"
    : handle
      ? "Encrypted profile"
      : "Guest session";
  $("open-signin-btn").textContent = handle ? "Account" : "Sign in";
}

function showAuthError(msg) {
  const el = $("auth-error");
  el.textContent = msg;
  el.hidden = false;
}

// Navigation buttons inside onboarding
$("ob-to-auth").onclick = () => showObStep("auth");
$("ob-guest").onclick = () => { closeOnboarding(); toast("Guest session ready"); };
$("ob-skip-auth").onclick = () => closeOnboarding();
$("ob-auth-back").onclick = () => showObStep("intro");
$("ob-to-otp").onclick = () => showObStep("otp");
$("ob-otp-back").onclick = () => showObStep("auth");
$("ob-otp-skip").onclick = () => closeOnboarding();
$("tab-signin").onclick = () => setAuthMode("signin");
$("tab-signup").onclick = () => setAuthMode("signup");

$("auth-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  $("auth-error").hidden = true;
  const handle = $("auth-handle").value.trim().toLowerCase();
  const password = $("auth-password").value;
  if (!handle || handle.length < 3) {
    showAuthError("Handle must be at least 3 characters.");
    return;
  }
  if (!password || password.length < 8) {
    showAuthError("Password must be at least 8 characters.");
    return;
  }

  const submitBtn = $("auth-submit");
  const prevLabel = submitBtn.textContent;
  submitBtn.disabled = true;
  submitBtn.textContent = authMode === "signin" ? "Signing in…" : "Creating…";

  try {
    if (authMode === "signup") {
      const confirm = $("auth-confirm").value;
      if (password !== confirm) {
        showAuthError("Passwords do not match.");
        return;
      }
      if (!$("auth-norecovery").checked) {
        showAuthError("Please acknowledge that there is no password recovery.");
        return;
      }
      // Public identity placeholder until the peer keypair is attached.
      const pubkey = localStorage.getItem(KEY_STORAGE) ? "local-key" : "ephemeral";
      const reg = await profileClient.register(handle, password, pubkey);
      // Create initial encrypted profile blob (v1) right at signup.
      try {
        const saved = await profileClient.saveProfile(syncedProfilePayload(), 0);
        profileVersion = saved.version;
      } catch { /* non-fatal; user can sync later */ }
      updateIdentityUI(reg.handle);
      toast(`Account created for @${reg.handle}`, "ok");
      showObStep("otp");
    } else {
      const cached = localStorage.getItem(SALT_CACHE_PREFIX + handle) || undefined;
      const data = await profileClient.login(handle, password, cached);
      if (data.kdf_salt) localStorage.setItem(SALT_CACHE_PREFIX + data.handle, data.kdf_salt);
      updateIdentityUI(data.handle);
      // Restore encrypted profile automatically on login.
      try {
        const row = await profileClient.getProfile();
        if (row) {
          applyRestoredProfile(row);
          toast(`Welcome back — settings restored (v${row.version})`, "ok");
        } else {
          toast(`Welcome back, @${data.handle}`, "ok");
        }
      } catch {
        toast(`Welcome back, @${data.handle}`, "ok");
      }
      closeOnboarding();
    }
  } catch (err) {
    showAuthError(friendlyError(err.message || err));
  } finally {
    submitBtn.disabled = false;
    submitBtn.textContent = prevLabel;
  }
});

// ---- Reverse OTP verification flow ---------------------------------------
const otpFlow = new VerificationFlow({
  onStart: (s) => renderOtpStart(s),
  onError: (msg) => setOtpStatus(String(msg), "err"),
}).onComplete((status) => {
  if (status === "verified") {
    setOtpStatus("Verified — continuing…", "ok");
    updateIdentityUI(profileClient.handle || "Guest", true);
    toast("WhatsApp verification complete", "ok");
    setTimeout(() => closeOnboarding(), 1100);
  } else if (status === "expired") {
    setOtpStatus("This link expired. Start over.", "err");
    $("otp-retry").hidden = false;
  }
});

function setOtpStatus(text, kind = "") {
  const el = $("otp-status");
  el.textContent = text;
  el.className = "otp-status" + (kind ? ` ${kind}` : "");
}

function renderOtpStart(s) {
  $("otp-idle").hidden = true;
  $("otp-active").hidden = false;
  $("otp-retry").hidden = true;
  setOtpStatus("Waiting for your WhatsApp message…");

  $("otp-mobile-link").href = s.waLink;
  $("otp-web-link").href = whatsappWebLink(s.waLink);

  if (isMobile()) {
    $("otp-qr-box").hidden = true;
    try { location.href = s.waLink; } catch { /* user can tap button */ }
  } else {
    $("otp-qr-box").hidden = false;
    renderQrInto($("otp-qr-box"), s.waLink, 190);
  }

  if (otpCountdown) clearInterval(otpCountdown);
  const end = Date.now() + s.ttlSeconds * 1000;
  const tick = () => {
    const left = Math.max(0, Math.round((end - Date.now()) / 1000));
    const m = Math.floor(left / 60);
    const sec = left % 60;
    $("otp-countdown").textContent = `${m}:${String(sec).padStart(2, "0")}`;
    if (left <= 0) clearInterval(otpCountdown);
  };
  tick();
  otpCountdown = setInterval(tick, 1000);
}

async function renderQrInto(container, text, size = 220) {
  container.innerHTML = '<span class="spinner"></span>';
  try {
    const QR = (await import("https://esm.sh/qrcode@1.5.4")).default;
    const canvas = document.createElement("canvas");
    await QR.toCanvas(canvas, text, { width: size, margin: 1 });
    container.innerHTML = "";
    container.appendChild(canvas);
  } catch {
    container.textContent = "QR unavailable — use the link below.";
  }
}

$("otp-start").onclick = async () => {
  const btn = $("otp-start");
  const errEl = $("otp-idle-error");
  errEl.hidden = true;
  btn.disabled = true;
  try {
    await otpFlow.start();
  } catch (e) {
    const msg = friendlyError(e.message || e);
    errEl.textContent = msg;
    errEl.hidden = false;
    setOtpStatus(msg, "err");
  } finally {
    btn.disabled = false;
  }
};
$("otp-retry").onclick = async () => {
  const btn = $("otp-retry");
  btn.disabled = true;
  try {
    await otpFlow.start();
  } catch (e) {
    setOtpStatus(friendlyError(e.message || e), "err");
  } finally {
    btn.disabled = false;
  }
};

// Sidebar shortcuts back into auth / verify / settings
$("open-signin-btn").onclick = () => {
  closeDrawer();
  openOnboarding("auth");
  setAuthMode("signin");
};
$("open-verify-btn").onclick = () => {
  closeDrawer();
  openOnboarding("otp");
};

// ---- settings modal -------------------------------------------------------
const SETTINGS_TITLES = {
  general: "General",
  account: "Account & Security",
  network: "Network",
  data: "Data & About",
};

function showSettingsTab(tab) {
  document.querySelectorAll(".snav-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === tab);
  });
  for (const key of Object.keys(SETTINGS_TITLES)) {
    const panel = $(`spanel-${key}`);
    if (panel) panel.hidden = key !== tab;
  }
  $("settings-title").textContent = SETTINGS_TITLES[tab] || "Settings";
}

function populateSettingsUI() {
  $("set-display-name").value = settings.displayName || "";
  $("set-enter-send").checked = settings.enterToSend !== false;
  $("set-autoplay-voice").checked = Boolean(settings.autoplayVoice);
  $("set-notifications").checked = settings.notifications !== false;
  $("set-derp-url").value = settings.derpMapUrl || "";

  const signedIn = Boolean(profileClient.token);
  $("set-account-name").textContent = signedIn ? profileClient.handle : "Guest session";
  $("set-account-desc").textContent = signedIn
    ? "Signed in · client-side AES-256-GCM encryption active."
    : "Sign in to sync encrypted settings across devices.";
  $("set-signin-btn").textContent = signedIn ? "Switch" : "Sign in";
  $("set-sync-btn").disabled = !signedIn;
  $("set-signout-row").hidden = !signedIn;
}

function readSettingsUI() {
  settings = {
    displayName: $("set-display-name").value.trim(),
    enterToSend: $("set-enter-send").checked,
    autoplayVoice: $("set-autoplay-voice").checked,
    notifications: $("set-notifications").checked,
    derpMapUrl: $("set-derp-url").value.trim(),
  };
  saveSettingsLocal(settings);
  $("msg").placeholder = settings.enterToSend
    ? "Message — Enter to send, Shift+Enter for newline"
    : "Message — Shift+Enter or Ctrl+Enter to send";
  $("set-saved-hint").textContent = "Saved locally";
}

function openSettingsModal(tab = "general") {
  closeDrawer();
  populateSettingsUI();
  showSettingsTab(tab);
  $("settings-modal").classList.remove("hidden");
}

function closeSettingsModal() {
  readSettingsUI();
  $("settings-modal").classList.add("hidden");
}

$("open-settings-btn").onclick = () => openSettingsModal("general");
$("settings-close").onclick = closeSettingsModal;
$("settings-save").onclick = () => {
  closeSettingsModal();
  toast("Settings saved", "ok");
};
$("settings-modal").addEventListener("click", (e) => {
  if (e.target === $("settings-modal")) closeSettingsModal();
});
document.querySelectorAll(".snav-btn").forEach((b) => {
  b.onclick = () => showSettingsTab(b.dataset.tab);
});

$("set-signin-btn").onclick = () => {
  $("settings-modal").classList.add("hidden");
  openOnboarding("auth");
  setAuthMode("signin");
};
$("set-verify-btn").onclick = () => {
  $("settings-modal").classList.add("hidden");
  openOnboarding("otp");
};
$("set-signout-btn").onclick = () => {
  profileClient.logout();
  profileVersion = 0;
  updateIdentityUI("");
  populateSettingsUI();
  toast("Signed out");
};
$("set-sync-btn").onclick = async () => {
  readSettingsUI();
  const btn = $("set-sync-btn");
  btn.disabled = true;
  btn.textContent = "Syncing…";
  try {
    const existing = await profileClient.getProfile();
    if (existing && existing.version > profileVersion) {
      applyRestoredProfile(existing);
      populateSettingsUI();
      $("set-saved-hint").textContent = `Loaded v${existing.version} from cloud`;
      toast(`Updated from newer cloud profile (v${existing.version})`, "ok");
      return;
    }
    const baseVersion = existing ? existing.version : 0;
    const saved = await profileClient.saveProfile(syncedProfilePayload(), baseVersion);
    profileVersion = saved.version;
    $("set-saved-hint").textContent = `Synced v${saved.version}`;
    toast(`Profile synced (v${saved.version})`, "ok");
  } catch (err) {
    toast(friendlyError(err.message || err), "err");
  } finally {
    btn.disabled = !profileClient.token;
    btn.textContent = "Sync now";
  }
};
$("set-clear-chat").onclick = () => {
  $("timeline").innerHTML = "";
  toast("Message history cleared");
};
$("set-reset-key").onclick = () => {
  localStorage.removeItem(KEY_STORAGE);
  toast("Device key reset — applies on next room", "ok");
};
$("set-reset-all").onclick = () => {
  settings = { ...DEFAULT_SETTINGS };
  saveSettingsLocal(settings);
  populateSettingsUI();
  toast("Settings reset to defaults", "ok");
};

// ---- mobile drawer --------------------------------------------------------
function openDrawer() {
  $("sidebar").classList.add("open");
  $("drawer-scrim").hidden = false;
  $("drawer-open").setAttribute("aria-expanded", "true");
}
function closeDrawer() {
  $("sidebar").classList.remove("open");
  $("drawer-scrim").hidden = true;
  $("drawer-open").setAttribute("aria-expanded", "false");
}
$("drawer-open").onclick = openDrawer;
$("drawer-close").onclick = closeDrawer;
$("drawer-scrim").onclick = closeDrawer;

// ---- QR modal & invite copy ----------------------------------------------
function currentInviteUrl() {
  if (!ourAddr) return "";
  return `${location.origin}${location.pathname}#invite=${encodeURIComponent(ourAddr)}`;
}

async function copyInvite() {
  const url = currentInviteUrl();
  if (!url) return;
  try {
    await navigator.clipboard.writeText(url);
    toast("Invite link copied", "ok");
  } catch {
    toast("Could not copy automatically", "err");
  }
}

$("qr-btn").onclick = () => {
  const url = currentInviteUrl();
  if (!url) return;
  $("qr-modal").classList.remove("hidden");
  renderQrInto($("qr-holder"), url, 220);
};
$("qr-close").onclick = () => $("qr-modal").classList.add("hidden");
$("qr-copy").onclick = copyInvite;
$("copy-invite-btn").onclick = copyInvite;
$("qr-modal").addEventListener("click", (e) => {
  if (e.target === $("qr-modal")) $("qr-modal").classList.add("hidden");
});

document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("settings-modal").classList.contains("hidden")) closeSettingsModal();
  if (!$("qr-modal").classList.contains("hidden")) $("qr-modal").classList.add("hidden");
  closeDrawer();
});

// ---- boot -----------------------------------------------------------------
const hasSaltCache = Object.keys(localStorage).some((k) => k.startsWith(SALT_CACHE_PREFIX));
setAuthMode(hasSaltCache ? "signin" : "signup");
const hasInviteHash = Boolean(inviteFromHash());
if (localStorage.getItem(ONBOARDED_KEY) === "1" || hasInviteHash) {
  $("onboarding").classList.add("hidden");
}

function tgListen(opts) {
  return globalThis.tgListen(opts);
}
function tgDial(opts) {
  return globalThis.tgDial(opts);
}

try {
  await init();
  P = ports();
  setComposerEnabled(Boolean(peerAddr));
  if (hasInviteHash) connectFromInvite();
} catch (err) {
  setPeer("Wasm init failed", "err");
  toast("Failed to initialize chat engine", "err");
  console.error(err);
}

// ---- scroll pill & auto-grow composer -------------------------------------
$("timeline").addEventListener("scroll", () => {
  if (isNearBottom($("timeline"))) $("new-msg-pill").hidden = true;
});
$("new-msg-pill").onclick = () => {
  $("timeline").scrollTo({ top: $("timeline").scrollHeight, behavior: "smooth" });
  $("new-msg-pill").hidden = true;
};
$("msg").addEventListener("input", () => {
  const el = $("msg");
  el.style.height = "auto";
  el.style.height = `${Math.min(el.scrollHeight, 140)}px`;
});

// ---- room -----------------------------------------------------------------
$("start-btn").onclick = startListener;
$("leave-room-btn").onclick = leaveRoom;

function leaveRoom() {
  if (listener && typeof listener.close === "function") {
    try { listener.close(); } catch { /* ignore */ }
  }
  listener = null;
  ourAddr = "";
  peerAddr = "";
  setComposerEnabled(false);
  $("start-btn").disabled = false;
  $("start-btn").textContent = "Start room";
  $("room-label").textContent = "Not listening";
  $("qr-btn").disabled = true;
  $("copy-invite-btn").hidden = true;
  $("invite-url-readonly").hidden = true;
  $("invite-url-readonly").value = "";
  $("leave-room-btn").hidden = true;
  $("header-title").textContent = "Direct chat";
  $("header-subtitle").textContent = "Start a room or paste an invite to connect";
  setPeer("Offline", "");
  toast("Left room");
}

async function startListener() {
  if (listener) return listener;
  $("start-btn").disabled = true;
  const privateKey = localStorage.getItem(KEY_STORAGE) || "";
  try {
    listener = await tgListen({
      derpMapURL: effectiveDerpMapUrl(),
      privateKey,
      onConnection: handleConnection,
    });
    localStorage.setItem(KEY_STORAGE, listener.privateKeyJSON);
    ourAddr = listener.addr;
    const url = currentInviteUrl();
    $("room-label").textContent = mask(listener.addr);
    $("qr-btn").disabled = false;
    $("copy-invite-btn").hidden = false;
    $("invite-url-readonly").value = url;
    $("invite-url-readonly").hidden = false;
    $("leave-room-btn").hidden = false;
    $("start-btn").textContent = "Room open";
    setPeer("Listening", "info");
    $("header-subtitle").textContent = "Share your invite link or QR code to connect";
    toast("Room is open", "ok");
    return listener;
  } catch (e) {
    $("start-btn").disabled = false;
    $("room-label").textContent = "Listen failed";
    toast(`Listen failed: ${e.message}`, "err");
    throw e;
  }
}

// ---- join -----------------------------------------------------------------
$("join-btn").onclick = () => {
  const raw = $("invite").value.trim();
  const addr = parseInvite(raw);
  if (!addr) {
    toast("Enter a valid tc… address or invite URL", "err");
    return;
  }
  closeDrawer();
  joinAddress(addr);
};

async function joinAddress(addr) {
  peerAddr = addr;
  setPeer("Connecting…", "info");
  await startListener();
  try {
    await sendEnvelope(addr, packHello(ourAddr), P.control);
    setComposerEnabled(true);
    setPeer("Connected", "ok");
    $("header-title").textContent = mask(addr);
    $("header-subtitle").textContent = "End-to-end encrypted peer session";
    system("Peer connected — end-to-end encrypted");
  } catch (e) {
    setComposerEnabled(false);
    setPeer("Handshake failed", "err");
    system("Handshake failed: " + e.message);
  }
}

// ---- incoming -------------------------------------------------------------
async function handleConnection(conn) {
  const port = conn.port;
  const bytes = await readAll(conn);
  if (port === P.control) {
    try {
      const len = new DataView(bytes.buffer).getUint32(4);
      const meta = JSON.parse(new TextDecoder().decode(bytes.subarray(8, 8 + len)));
      if (meta.type === "hello" && meta.replyTo) {
        if (peerAddr && peerAddr !== meta.replyTo) {
          const ok = window.confirm(`A new peer (${mask(meta.replyTo)}) wants to connect. Switch conversations?`);
          if (!ok) {
            system(`Ignored connection request from ${mask(meta.replyTo)}`);
            return;
          }
          system(`Switched to ${mask(meta.replyTo)}`);
        }
        peerAddr = meta.replyTo;
        setComposerEnabled(true);
        setPeer("Connected", "ok");
        $("header-title").textContent = mask(peerAddr);
        $("header-subtitle").textContent = "End-to-end encrypted peer session";
        system("Peer connected — end-to-end encrypted");
      }
    } catch (_) {}
    return;
  }
  try {
    const item = unpackEnvelope(bytes);
    if (item.type === "text") {
      addMessage("text", { text: new TextDecoder().decode(item.payload) }, false);
    } else if (item.type === "voice") {
      const blob = new Blob([item.payload], { type: item.mime });
      addMessage("voice", { blob, duration: item.duration }, false);
    } else if (item.type === "file") {
      const blob = new Blob([item.payload], { type: item.mime });
      addMessage("file", { blob, name: item.name }, false);
    }
  } catch (e) {
    system("Could not read message: " + e.message);
  }
}

async function readAll(conn) {
  const chunks = [];
  let n = 0;
  for (let c; (c = await conn.read()) !== null; ) {
    chunks.push(c); n += c.length;
  }
  conn.close();
  const all = new Uint8Array(n);
  let o = 0;
  for (const c of chunks) { all.set(c, o); o += c.length; }
  return all;
}

async function sendEnvelope(addr, wire, port) {
  const conn = await tgDial({ addr, derpMapURL: effectiveDerpMapUrl(), port });
  let off = 0;
  const CHUNK = 64 * 1024;
  while (off < wire.length) {
    const n = Math.min(CHUNK, wire.length - off);
    await conn.write(wire.subarray(off, off + n));
    off += n;
  }
  await conn.closeWrite();
  while ((await conn.read()) !== null) {}
  conn.close();
}

// ---- sending --------------------------------------------------------------
$("send").onclick = sendText;
$("msg").addEventListener("keydown", (e) => {
  if (settings.enterToSend) {
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); sendText(); }
  } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey || e.shiftKey)) {
    e.preventDefault();
    sendText();
  }
});

async function sendText() {
  const text = $("msg").value;
  if (!text.trim() || !peerAddr) return;
  $("msg").value = "";
  $("msg").style.height = "auto";
  const handle = addMessage("text", { text }, true, "sending");
  try {
    await sendEnvelope(peerAddr, packText(text), P.text);
    handle.setStatus("sent");
  } catch (e) {
    handle.setStatus("failed", e.message);
  }
}

$("file").onclick = () => {
  const input = document.createElement("input");
  input.type = "file";
  input.onchange = async () => {
    const f = input.files[0];
    if (!f || !peerAddr) return;
    const buf = new Uint8Array(await f.arrayBuffer());
    try {
      await sendEnvelope(peerAddr, packFile(f.name, f.type || "application/octet-stream", buf), P.file);
      addMessage("file", { blob: f, name: f.name }, true);
    } catch (e) { system("File send failed: " + e.message); }
  };
  input.click();
};

// ---- voice ----------------------------------------------------------------
let mediaRecorder = null;
let chunks = [];
let started = 0;
$("ptt").addEventListener("pointerdown", async (e) => {
  e.preventDefault();
  if (!peerAddr) return;
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    mediaRecorder = new MediaRecorder(stream, { mimeType: "audio/webm;codecs=opus" });
    chunks = [];
    mediaRecorder.ondataavailable = (ev) => { if (ev.data.size) chunks.push(ev.data); };
    mediaRecorder.onstop = async () => {
      stream.getTracks().forEach((t) => t.stop());
      const blob = new Blob(chunks, { type: mediaRecorder.mimeType });
      const duration = Math.max(1, Math.round((performance.now() - started) / 1000));
      const buf = new Uint8Array(await blob.arrayBuffer());
      try {
        await sendEnvelope(peerAddr, packVoice(blob.type, duration, buf), P.voice);
        addMessage("voice", { blob, duration }, true);
      } catch (err) { system("Voice send failed: " + err.message); }
    };
    started = performance.now();
    mediaRecorder.start();
    $("ptt").classList.add("recording");
  } catch (err) { system("Microphone unavailable: " + err.message); }
});
["pointerup", "pointerleave", "pointercancel"].forEach((n) =>
  $("ptt").addEventListener(n, (e) => {
    e.preventDefault();
    if (mediaRecorder && mediaRecorder.state === "recording") mediaRecorder.stop();
    $("ptt").classList.remove("recording");
  }),
);

function packVoice(mime, duration, data) {
  const json = new TextEncoder().encode(JSON.stringify({ type: "voice", mime, duration, v: 1 }));
  const out = new Uint8Array(8 + json.length + data.length);
  out.set(new Uint8Array([0x54, 0x43, 0x48, 0x31]), 0); // "TCH1"
  new DataView(out.buffer).setUint32(4, json.length);
  out.set(json, 8); out.set(data, 8 + json.length);
  return out;
}

// ---- rendering (XSS-safe) -------------------------------------------------
function addMessage(kind, data, mine, initialStatus = "sent") {
  $("empty")?.remove();
  const el = document.createElement("div");
  el.className = "msg " + (mine ? "mine" : "theirs");
  const meta = document.createElement("div");
  meta.className = "meta";
  const timeStr = () => new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const setStatus = (status, errMsg = "") => {
    el.classList.toggle("sending", status === "sending");
    el.classList.toggle("failed", status === "failed");
    if (!mine) {
      meta.textContent = `Peer · ${timeStr()}`;
    } else if (status === "sending") {
      meta.textContent = "You · Sending…";
    } else if (status === "failed") {
      meta.textContent = errMsg ? `You · Not sent (${errMsg})` : "You · Not sent";
    } else {
      meta.textContent = `You · ${timeStr()} · sent`;
    }
  };
  setStatus(initialStatus);

  if (kind === "text") {
    el.textContent = data.text;
  } else if (kind === "file") {
    const url = URL.createObjectURL(data.blob);
    if (data.blob.type.startsWith("image/")) {
      const img = document.createElement("img");
      img.className = "preview"; img.src = url; img.alt = String(data.name || "image");
      el.append(img);
    }
    const row = document.createElement("div");
    row.className = "file";
    const nameSpan = document.createElement("span");
    nameSpan.textContent = String(data.name || "file");
    const sep = document.createTextNode(" · ");
    const link = document.createElement("a");
    link.href = url;
    link.download = String(data.name || "file");
    link.textContent = "Download";
    row.append(nameSpan, sep, link);
    el.append(row);
  } else if (kind === "voice") {
    const audio = document.createElement("audio");
    audio.controls = true; audio.src = URL.createObjectURL(data.blob);
    if (!mine && settings.autoplayVoice) audio.autoplay = true;
    el.append(audio);
  }
  el.append(meta);
  const tl = $("timeline");
  const stick = mine || isNearBottom(tl);
  tl.append(el);
  if (stick) {
    el.scrollIntoView({ block: "end" });
    $("new-msg-pill").hidden = true;
  } else {
    $("new-msg-pill").hidden = false;
  }
  return { el, setStatus };
}

function system(text) {
  const el = document.createElement("div");
  el.className = "msg sys"; el.textContent = text;
  $("timeline").append(el);
  el.scrollIntoView({ block: "end" });
}

function setPeer(text, kind) {
  $("peer-status").textContent = text;
  $("dot").className = "dot " + (kind || "");
  $("header-status").textContent = text;
  $("header-dot").className = "dot " + (kind || "");
}

// ---- invite parsing (mirrors crates/chat-core/src/invite.rs) ---------------
function parseInvite(input) {
  if (!input) return "";
  if (input.startsWith("tc") && !input.includes("/") && !input.includes("#")) {
    return input.trim();
  }
  const hash = input.includes("#") ? input.split("#")[1] : "";
  if (hash) {
    const params = new URLSearchParams(hash);
    const inv = params.get("invite");
    if (inv && inv.startsWith("tc")) return inv;
    if (hash.startsWith("tc")) return decodeURIComponent(hash);
  }
  const q = input.includes("?") ? input.split("?")[1].split("#")[0] : "";
  if (q) {
    const inv = new URLSearchParams(q).get("invite");
    if (inv && inv.startsWith("tc")) return inv;
  }
  return "";
}

function inviteFromHash() {
  const raw = location.hash.slice(1);
  if (!raw) return "";
  try {
    const params = new URLSearchParams(raw);
    const a = params.get("invite") || (raw.startsWith("tc") ? decodeURIComponent(raw) : "");
    return a && a.startsWith("tc") ? a : "";
  } catch { return ""; }
}

async function connectFromInvite() {
  const addr = inviteFromHash();
  if (!addr) return;
  try {
    history.replaceState(null, "", location.pathname + location.search);
  } catch { /* ignore */ }
  await joinAddress(addr);
}
window.addEventListener("hashchange", connectFromInvite);

function mask(addr) {
  return addr ? addr.slice(0, 8) + "…" : "";
}
