// Tailglass Chat — browser client.
//
// The TCH1 envelope, port numbers, and invite parsing all come from the Rust
// core (compiled to wasm in pkg/tailglass_web.js). This file wires the DOM,
// animated onboarding/sign-in flow and responsive chat
// workspace to that engine.

import { ProfileClient } from "./profile.js";

const DERP_MAP_URL = new URL("./derpmap.json", location.href).toString();
const KEY_STORAGE = "tailglass-web-key";
const SALT_CACHE_PREFIX = "tailglass-salt:";
const SETTINGS_KEY = "tailglass-settings";
const PROVIDER_REDIRECT_KEY = "tailglass-provider-redirect";
const providerEnabled = Boolean(import.meta.env.VITE_FIREBASE_API_KEY && import.meta.env.VITE_FIREBASE_APP_ID && import.meta.env.VITE_FIREBASE_PROJECT_ID);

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
let sessionExpiry = null;
let sessionGeneration = 0;
let chatEngineReady = false;
let chatModule = null;
let chatEnginePromise = null;
let providerUser = null;
let presenceClient = null;
let presenceSubscription = null;
let presenceRefreshTimer = null;
let presenceRenewTimer = null;
let presenceExpiryTimer = null;
let presenceRows = [];
let contactSnapshot = [];
let presenceDeviceId = sessionStorage.getItem("tailglass-presence-device") || crypto.randomUUID();
sessionStorage.setItem("tailglass-presence-device", presenceDeviceId);
let providerRedirect = null;
try {
  const saved = sessionStorage.getItem(PROVIDER_REDIRECT_KEY);
  if (saved) providerRedirect = JSON.parse(saved);
  sessionStorage.removeItem(PROVIDER_REDIRECT_KEY);
} catch { /* browser storage may be unavailable */ }
const providerReturnParams = new URLSearchParams(location.search);
const hasProviderReturn = Boolean(providerRedirect) || ["code", "state", "eventId", "firebaseError"]
  .some((key) => providerReturnParams.has(key));
const desktopSignIn = readDesktopSignIn() ?? readDesktopSignIn(providerRedirect?.desktop);
if (!location.hash && providerRedirect?.invite?.startsWith("#invite=")) {
  history.replaceState(null, "", providerRedirect.invite);
}

function readDesktopSignIn(saved) {
  const hash = new URLSearchParams(location.hash.slice(1));
  const port = saved?.port || hash.get("desktop_port") || "";
  const state = saved?.state || hash.get("state") || "";
  if (!/^[1-9][0-9]{0,4}$/.test(port) || Number(port) > 65535 || !/^[A-Za-z0-9_-]{43}$/.test(state)) {
    return null;
  }
  history.replaceState(null, "", location.pathname + location.search);
  return { port, state };
}

function returnToDesktop(token) {
  const form = document.createElement("form");
  form.method = "post";
  form.action = `http://127.0.0.1:${desktopSignIn.port}/desktop-sign-in`;
  for (const [name, value] of Object.entries({ state: desktopSignIn.state, token })) {
    const input = document.createElement("input");
    input.type = "hidden";
    input.name = name;
    input.value = value;
    form.append(input);
  }
  document.body.append(form);
  form.submit();
}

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
  auth: $("ob-auth"),
  transition: $("ob-transition"),
};
let onboardingCloseTimer = null;

function showObStep(name) {
  for (const [k, el] of Object.entries(OB_STEPS)) {
    const active = k === name;
    el.hidden = !active;
    el.classList.remove("active");
    if (active) {
      // Restart the screen-enter animation when returning from another step.
      void el.offsetWidth;
      el.classList.add("active");
    }
  }
  $("onboarding").setAttribute("aria-busy", String(name === "transition"));
  if (name === "auth") $("auth-handle").focus();
}

function openOnboarding(step = "auth") {
  if (onboardingCloseTimer) {
    clearTimeout(onboardingCloseTimer);
    onboardingCloseTimer = null;
  }
  $("app-shell").inert = true;
  const ob = $("onboarding");
  ob.classList.remove("leaving", "hidden");
  ob.removeAttribute("aria-hidden");
  showObStep(step);
}

function closeOnboarding() {
  const ob = $("onboarding");
  const finish = () => {
    onboardingCloseTimer = null;
    ob.classList.add("hidden");
    ob.classList.remove("leaving");
    ob.removeAttribute("aria-hidden");
    ob.removeAttribute("aria-busy");
    $("app-shell").inert = false;
    $("start-btn").focus();
  };
  if (onboardingCloseTimer) {
    clearTimeout(onboardingCloseTimer);
    onboardingCloseTimer = null;
  }
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    finish();
    return;
  }
  ob.classList.add("leaving");
  ob.setAttribute("aria-hidden", "true");
  onboardingCloseTimer = setTimeout(finish, 260);
}

async function finishSignIn(data) {
  $("auth-form").reset();
  resetPasswordToggles();
  if (desktopSignIn) {
    returnToDesktop(profileClient.token);
    return;
  }
  const generation = sessionGeneration;
  updateIdentityUI(data.handle);
  clearTimeout(sessionExpiry);
  sessionExpiry = setTimeout(() => signOut("Your session expired. Sign in to continue."), data.expiresIn * 1000);
  showObStep("transition");
  $("transition-status").textContent = "Loading the encrypted workspace…";
  try {
    await ensureChatEngine();
    if (generation !== sessionGeneration) return;
    closeOnboarding();
    void loadContacts();
    void startPresence();
    void connectFromInvite();
  } catch (err) {
    if (generation !== sessionGeneration) return;
    console.error("Chat engine initialization failed", err);
    showObStep("auth");
    showAuthError("Could not open the chat workspace. Please try again.");
  }
}

function signOut(message) {
  ++sessionGeneration;
  clearTimeout(sessionExpiry);
  profileClient.logout();
  stopPresence();
  $("contact-list").replaceChildren();
  profileVersion = 0;
  leaveRoom(false);
  $("timeline").replaceChildren();
  $("new-msg-pill").hidden = true;
  $("msg").value = "";
  $("settings-modal").classList.add("hidden");
  $("qr-modal").classList.add("hidden");
  updateIdentityUI("");
  setAuthMode("signin");
  openOnboarding();
  if (message) showAuthError(message);
}

function authHeaders() {
  return { Authorization: `Bearer ${profileClient.token}`, "Content-Type": "application/json" };
}

async function contactsRequest(url, options = {}) {
  const response = await fetch(url, { ...options, headers: { ...authHeaders(), ...(options.headers || {}) } });
  const data = response.status === 204 ? null : await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data?.error || "contacts_unavailable");
  return data;
}

async function loadContacts() {
  if (!profileClient.token) return;
  try {
    const page = await contactsRequest("/api/contacts");
    contactSnapshot = page.contacts || [];
    renderContacts(contactSnapshot);
  } catch { $("contact-list").textContent = "Contacts could not load. Retry by reopening the app."; }
}

function renderContacts(contacts) {
  const list = $("contact-list");
  list.replaceChildren();
  if (!contacts.length) {
    list.textContent = "No chats yet. Find someone by username to connect.";
    return;
  }
  for (const contact of contacts) {
    const row = document.createElement("div");
    row.className = "contact-row";
    const name = document.createElement("span");
    name.textContent = `@${contact.peer.username}`;
    const state = document.createElement("span");
    state.className = "contact-state";
    const live = presenceRows.find((item) => item.contact_id === contact.id);
    const online = live?.last_seen_at && Date.now() - Date.parse(live.last_seen_at) < 90000;
    state.textContent = contact.state === "incoming" ? "Request" : contact.state === "outgoing" ? "Requested" : online ? "Online" : "Offline";
    row.append(name, state);
    if (contact.state === "incoming") {
      const accept = document.createElement("button");
      accept.className = "btn quiet";
      accept.type = "button";
      accept.textContent = "Accept";
      accept.onclick = async () => {
        try { await contactsRequest("/api/contacts", { method: "POST", body: JSON.stringify({ action: "accept", contactId: contact.id }) }); await loadContacts(); }
        catch { toast("Could not accept contact request", "err"); }
      };
      row.append(accept);
    }
    list.append(row);
  }
}

$("add-contact-btn").onclick = () => {
  $("contact-search-form").hidden = !$("contact-search-form").hidden;
  $("contact-error").hidden = true;
  if (!$("contact-search-form").hidden) $("contact-username").focus();
};

$("contact-search-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const username = $("contact-username").value.trim().replace(/^@/, "");
  const error = $("contact-error");
  error.hidden = true;
  try {
    const person = await contactsRequest(`/api/contacts?username=${encodeURIComponent(username)}`);
    await contactsRequest("/api/contacts", { method: "POST", body: JSON.stringify({ action: "request", peerId: person.id }) });
    $("contact-search-form").hidden = true;
    $("contact-username").value = "";
    await loadContacts();
    toast(`Contact request sent to @${person.username}`, "ok");
  } catch (err) {
    error.textContent = err.message === "user_not_found" ? "No discoverable account has that username." : "Could not send the request. Check the username and try again.";
    error.hidden = false;
  }
});

async function startPresence() {
  if (!profileClient.token) return;
  stopPresence();
  const heartbeat = async () => {
    try { await contactsRequest("/api/presence", { method: "POST", body: JSON.stringify({ deviceId: presenceDeviceId }) }); }
    catch { /* lease expires naturally when the client is offline */ }
  };
  await heartbeat();
  presenceRefreshTimer = setInterval(heartbeat, 30000);
  const realtimeUrl = import.meta.env.VITE_NEON_REALTIME_URL;
  if (!realtimeUrl) return;
  try {
    const sealed = await contactsRequest("/api/presence", { method: "GET" });
    const { createRealtimeClient } = await import("@neon/realtime/client");
    presenceClient = createRealtimeClient({ url: realtimeUrl });
    presenceSubscription = presenceClient.subscribe(sealed);
    presenceSubscription.onChange(({ data }) => {
      if (data) {
        presenceRows = data;
        renderContacts(contactSnapshot);
      }
    });
    presenceExpiryTimer = setInterval(() => renderContacts(contactSnapshot), 15000);
    presenceRenewTimer = setInterval(async () => {
      if (!presenceSubscription) return;
      try {
        const renewed = await contactsRequest("/api/presence", { method: "GET" });
        await presenceSubscription.renew(renewed);
      } catch { /* a later renewal can recover from a transient API error */ }
    }, 30 * 60 * 1000);
  } catch { /* contacts stay usable when live presence is unavailable */ }
}

function stopPresence() {
  if (presenceRefreshTimer) clearInterval(presenceRefreshTimer);
  if (presenceRenewTimer) clearInterval(presenceRenewTimer);
  if (presenceExpiryTimer) clearInterval(presenceExpiryTimer);
  presenceRefreshTimer = null;
  presenceRenewTimer = null;
  presenceExpiryTimer = null;
  presenceRows = [];
  presenceSubscription?.unsubscribe();
  presenceSubscription = null;
  presenceClient?.close();
  presenceClient = null;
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

function updatePasswordToggle(button) {
  const input = $(button.dataset.passwordToggle);
  if (!input) return;
  const visible = input.type === "text";
  button.textContent = visible ? "Hide" : "Show";
  button.setAttribute("aria-label", `${visible ? "Hide" : "Show"} ${button.dataset.passwordLabel}`);
  button.setAttribute("aria-pressed", String(visible));
}

function resetPasswordToggles() {
  document.querySelectorAll("[data-password-toggle]").forEach((button) => {
    const input = $(button.dataset.passwordToggle);
    if (input) input.type = "password";
    updatePasswordToggle(button);
  });
}

function setupPasswordToggles() {
  document.querySelectorAll("[data-password-toggle]").forEach((button) => {
    const input = $(button.dataset.passwordToggle);
    button.addEventListener("click", () => {
      input.type = input.type === "password" ? "text" : "password";
      updatePasswordToggle(button);
      input.focus();
    });
    updatePasswordToggle(button);
  });
}

function setupAuthValidation() {
  ["auth-handle", "auth-password", "auth-confirm", "auth-norecovery"].forEach((id) => {
    const field = $(id);
    const clear = () => field.removeAttribute("aria-invalid");
    field.addEventListener("input", clear);
    field.addEventListener("change", clear);
  });
}

function clearAuthValidation() {
  ["auth-handle", "auth-password", "auth-confirm", "auth-norecovery"].forEach((id) => $(id)?.removeAttribute("aria-invalid"));
  $("auth-error").hidden = true;
}

function invalidateAuthField(id) {
  const field = $(id);
  field?.setAttribute("aria-invalid", "true");
  field?.focus();
}

function setAuthMode(mode) {
  authMode = mode;
  const isSignIn = mode === "signin";
  $("tab-signin").classList.toggle("active", isSignIn);
  $("tab-signin").setAttribute("aria-selected", String(isSignIn));
  $("tab-signup").classList.toggle("active", !isSignIn);
  $("tab-signup").setAttribute("aria-selected", String(!isSignIn));
  $("auth-heading").textContent = isSignIn ? "Sign in" : "Create account";
  $("auth-description").textContent = desktopSignIn
    ? (isSignIn ? "Sign in to continue in the Tailglass desktop app." : "Create an account to continue in the Tailglass desktop app.")
    : (isSignIn ? "Sign in to open Tailglass Chat." : "Create an encrypted profile to start chatting.");
  $("auth-submit").textContent = isSignIn ? "Sign in" : "Create encrypted profile";
  $("auth-password").autocomplete = isSignIn ? "current-password" : "new-password";
  $("auth-confirm-field").hidden = isSignIn;
  $("auth-norecovery-row").hidden = isSignIn;
  resetPasswordToggles();
  clearAuthValidation();
}

function updateIdentityUI(handle) {
  const display = (settings.displayName || "").trim();
  const label = display && handle ? `${display} (@${handle})` : handle || "Signed out";
  $("user-label").textContent = label;
  $("user-avatar").textContent = (display || handle || "T").slice(0, 1).toUpperCase();
  $("user-sub").textContent = handle
    ? (profileClient.profileKey ? "Encrypted profile" : "Signed in")
    : "Signed out";
  $("open-signin-btn").textContent = handle ? "Account" : "Sign in";
}

function showAuthError(msg) {
  const el = $("auth-error");
  el.textContent = msg;
  el.hidden = false;
}

function showProviderHandle(show) {
  $("provider-options").hidden = show || !providerEnabled;
  $("password-tabs").hidden = show;
  $("auth-form").hidden = show;
  $("provider-handle-form").hidden = !show;
  if (show) {
    showObStep("auth");
    $("auth-heading").textContent = "Choose your username";
    $("provider-handle").focus();
  } else {
    setAuthMode(authMode);
  }
}

async function startProviderSignIn(provider) {
  clearAuthValidation();
  const providerName = provider === "github" ? "GitHub" : "Google";
  showObStep("transition");
  $("transition-status").textContent = `Opening ${providerName} sign-in…`;
  $("google-signin").disabled = true;
  $("github-signin").disabled = true;
  try {
    sessionStorage.setItem(PROVIDER_REDIRECT_KEY, JSON.stringify({
      desktop: desktopSignIn, invite: location.hash,
    }));
    const { beginSignIn } = await import("./firebase-auth.js");
    await beginSignIn(provider);
  } catch (err) {
    console.error("Provider sign-in failed", err);
    sessionStorage.removeItem(PROVIDER_REDIRECT_KEY);
    showObStep("auth");
    const code = String(err?.code || "");
    showAuthError(code === "auth/unauthorized-domain"
      ? "This sign-in domain is not authorized. Please use the deployed Tailglass address."
      : code === "auth/operation-not-allowed"
        ? "Google sign-in is not enabled for this app."
        : "Could not open provider sign-in. Please try again.");
  } finally {
    $("google-signin").disabled = false;
    $("github-signin").disabled = false;
  }
}

async function completeProviderSignIn(handle) {
  showObStep("transition");
  $("transition-status").textContent = "Completing secure sign-in…";
  try {
    const data = await profileClient.signInWithProvider(await providerUser.getIdToken(), handle);
    providerUser = null;
    const { endProviderSession } = await import("./firebase-auth.js");
    await endProviderSession().catch(() => {});
    showProviderHandle(false);
    await finishSignIn(data);
  } catch (err) {
    showObStep("auth");
    if (err.message === "username_required") {
      showProviderHandle(true);
      return;
    }
    showAuthError(err.message === "oauth_failed" || err.name === "TimeoutError"
      ? "Could not complete sign-in. Please try again."
      : friendlyError(err.message));
  }
}

$("google-signin").onclick = () => startProviderSignIn("google");
$("github-signin").onclick = () => startProviderSignIn("github");
$("provider-handle-form").onsubmit = async (event) => {
  event.preventDefault();
  const button = $("provider-handle-submit");
  button.disabled = true;
  clearAuthValidation();
  try {
    if (providerUser) await completeProviderSignIn($("provider-handle").value);
  } finally {
    button.disabled = false;
  }
};
$("provider-cancel").onclick = async () => {
  providerUser = null;
  const { endProviderSession } = await import("./firebase-auth.js");
  await endProviderSession().catch(() => {});
  showProviderHandle(false);
};

// Navigation buttons inside onboarding
$("tab-signin").onclick = () => setAuthMode("signin");
$("tab-signup").onclick = () => setAuthMode("signup");

$("auth-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  clearAuthValidation();
  const handle = $("auth-handle").value.trim().toLowerCase();
  const password = $("auth-password").value;
  if (!/^[a-z0-9._-]{3,32}$/.test(handle)) {
    invalidateAuthField("auth-handle");
    showAuthError("Use 3–32 lowercase letters, numbers, dots, underscores or hyphens.");
    return;
  }
  if (!password || password.length < 8) {
    invalidateAuthField("auth-password");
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
        invalidateAuthField("auth-confirm");
        showAuthError("Passwords do not match.");
        return;
      }
      if (!$("auth-norecovery").checked) {
        $("auth-norecovery").setAttribute("aria-invalid", "true");
        $("auth-norecovery").focus();
        showAuthError("Please acknowledge that there is no password recovery.");
        return;
      }
      // Public identity placeholder until the peer keypair is attached.
      const pubkey = localStorage.getItem(KEY_STORAGE) ? "local-key" : "ephemeral";
      const reg = await profileClient.register(handle, password, pubkey);
      if (desktopSignIn) {
        await finishSignIn(reg);
        return;
      }
      // Create initial encrypted profile blob (v1) right at signup.
      try {
        const saved = await profileClient.saveProfile(syncedProfilePayload(), 0);
        profileVersion = saved.version;
      } catch { /* non-fatal; user can sync later */ }
      await finishSignIn(reg);
    } else {
      const cached = localStorage.getItem(SALT_CACHE_PREFIX + handle) || undefined;
      const data = await profileClient.login(handle, password, cached);
      if (data.kdf_salt) localStorage.setItem(SALT_CACHE_PREFIX + data.handle, data.kdf_salt);
      if (desktopSignIn) {
        await finishSignIn(data);
        return;
      }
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
      await finishSignIn(data);
    }
  } catch (err) {
    showAuthError(friendlyError(err.message || err));
  } finally {
    submitBtn.disabled = false;
    submitBtn.textContent = prevLabel;
  }
});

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

// Sidebar shortcuts back into auth / settings
$("open-signin-btn").onclick = () => {
  closeDrawer();
  openSettingsModal("account");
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
  $("set-discoverable-row").hidden = !signedIn;
  $("set-account-name").textContent = signedIn ? profileClient.handle : "Signed out";
  $("set-account-desc").textContent = signedIn
    ? (profileClient.profileKey ? "Signed in with a password." : "Signed in with a provider. Settings are saved on this device.")
    : "Sign in to sync encrypted settings across devices.";
  $("set-sync-btn").disabled = !profileClient.profileKey;
  $("set-signout-row").hidden = !signedIn;
  if (signedIn) void contactsRequest("/api/contacts").then((page) => { $("set-discoverable").checked = Boolean(page.discoverable); }).catch(() => {});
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

$("set-signout-btn").onclick = () => signOut();
$("set-discoverable").onchange = async (event) => {
  const checkbox = event.currentTarget;
  checkbox.disabled = true;
  try {
    const result = await contactsRequest("/api/contacts", { method: "PATCH", body: JSON.stringify({ discoverable: checkbox.checked }) });
    checkbox.checked = result.discoverable;
  } catch {
    checkbox.checked = !checkbox.checked;
    toast("Could not update username discovery", "err");
  } finally { checkbox.disabled = false; }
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

async function ensureChatEngine() {
  if (chatEngineReady) return chatModule;
  if (!chatEnginePromise) {
    chatEnginePromise = import("../pkg/tailglass_web.js").then(async (module) => {
      await module.default();
      const nextPorts = module.ports();
      chatModule = module;
      P = nextPorts;
      chatEngineReady = true;
      setComposerEnabled(Boolean(peerAddr));
      $("start-btn").disabled = false;
      $("join-btn").disabled = false;
      return module;
    }).catch((err) => {
      chatEnginePromise = null;
      throw err;
    });
  }
  return chatEnginePromise;
}

// ---- boot -----------------------------------------------------------------
setupPasswordToggles();
setupAuthValidation();
setAuthMode("signin");
openOnboarding();
$("provider-options").hidden = !providerEnabled;
$("github-signin").hidden = import.meta.env.VITE_FIREBASE_GITHUB_ENABLED !== "true";
if (providerEnabled && hasProviderReturn) {
  showObStep("transition");
  $("transition-status").textContent = "Completing secure sign-in…";
  void import("./firebase-auth.js").then(async ({ resumeSignIn }) => {
    providerUser = await resumeSignIn();
    if (providerUser) await completeProviderSignIn();
    else showObStep("auth");
  }).catch((err) => {
    console.error("Provider sign-in completion failed", err);
    showObStep("auth");
    showAuthError("Provider sign-in could not be completed. Please try again.");
  });
}
$("start-btn").disabled = true;
$("join-btn").disabled = true;

function tgListen(opts) {
  return globalThis.tgListen(opts);
}
function tgDial(opts) {
  return globalThis.tgDial(opts);
}

// The WASM engine is loaded by ensureChatEngine() after sign-in.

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
$("start-btn").onclick = () => { void startListener().catch(() => {}); };
$("leave-room-btn").onclick = () => leaveRoom();

function leaveRoom(showToast = true) {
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
  if (showToast) toast("Left room");
}

async function startListener() {
  if (!chatEngineReady) return null;
  if (listener) return listener;
  const generation = sessionGeneration;
  $("start-btn").disabled = true;
  const privateKey = localStorage.getItem(KEY_STORAGE) || "";
  try {
    const opened = await tgListen({
      derpMapURL: effectiveDerpMapUrl(),
      privateKey,
      onConnection: (conn) => handleConnection(conn, generation),
    });
    if (generation !== sessionGeneration) {
      opened.close();
      return null;
    }
    listener = opened;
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
  if (!chatEngineReady) return;
  const generation = sessionGeneration;
  setPeer("Connecting…", "info");
  try {
    if (!await startListener() || generation !== sessionGeneration) return;
    peerAddr = addr;
    await sendEnvelope(addr, chatModule.packHello(ourAddr), P.control);
    if (generation !== sessionGeneration) return;
    setComposerEnabled(true);
    setPeer("Connected", "ok");
    $("header-title").textContent = mask(addr);
    $("header-subtitle").textContent = "End-to-end encrypted peer session";
    system("Peer connected — end-to-end encrypted");
  } catch (e) {
    if (generation !== sessionGeneration) return;
    setComposerEnabled(false);
    setPeer("Handshake failed", "err");
    system("Handshake failed: " + e.message);
  }
}

// ---- incoming -------------------------------------------------------------
async function handleConnection(conn, generation) {
  if (generation !== sessionGeneration) {
    conn.close();
    return;
  }
  const port = conn.port;
  const bytes = await readAll(conn);
  if (generation !== sessionGeneration) return;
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
    const item = chatModule.unpackEnvelope(bytes);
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
  const generation = sessionGeneration;
  const conn = await tgDial({ addr, derpMapURL: effectiveDerpMapUrl(), port });
  let off = 0;
  const CHUNK = 64 * 1024;
  while (off < wire.length) {
    if (generation !== sessionGeneration) {
      conn.close();
      throw new Error("Session ended.");
    }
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
    await sendEnvelope(peerAddr, chatModule.packText(text), P.text);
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
      await sendEnvelope(peerAddr, chatModule.packFile(f.name, f.type || "application/octet-stream", buf), P.file);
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

// ---- motion helpers: FLIP layout animation (skipped under reduced motion) --
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

function flipSnapshot() {
  if (reducedMotion.matches) return null;
  const positions = new Map();
  for (const el of document.querySelectorAll("#timeline .msg")) {
    positions.set(el, el.getBoundingClientRect().top);
  }
  return positions;
}

function flipPlay(positions) {
  if (!positions) return;
  for (const [el, top] of positions) {
    if (!el.isConnected) continue;
    const delta = top - el.getBoundingClientRect().top;
    if (Math.abs(delta) < 1) continue;
    el.animate(
      [{ transform: `translateY(${delta}px)` }, { transform: "none" }],
      { duration: 240, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
  }
}

// ---- rendering (XSS-safe) -------------------------------------------------
function addMessage(kind, data, mine, initialStatus = "sent") {
  $("empty")?.remove();
  const el = document.createElement("div");
  el.className = "msg " + (mine ? "mine" : "theirs");

  const meta = document.createElement("div");
  meta.className = "meta";
  const metaText = document.createElement("span");
  metaText.className = "meta-text";
  meta.append(metaText);
  let metaIcon = null;
  if (mine) {
    metaIcon = document.createElement("span");
    metaIcon.className = "meta-icon";
    meta.append(metaIcon);
  }

  const timeStr = () => new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const renderTick = (status) => {
    if (!metaIcon) return;
    if (status === "sending") {
      const spinner = document.createElement("span");
      spinner.className = "mini-spinner";
      metaIcon.replaceChildren(spinner);
    } else if (status === "failed") {
      metaIcon.innerHTML = '<svg class="tick tick-error" viewBox="0 0 14 14" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><circle cx="7" cy="7" r="5.4"/><path d="M7 4.2v3.4M7 9.6v.01"/></svg>';
    } else {
      metaIcon.innerHTML = '<svg class="tick" viewBox="0 0 14 14" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path class="tick-path" d="M2.5 7.6l3 3 6-7.2"/></svg>';
    }
  };
  let lastStatus = null;
  const setStatus = (status, errMsg = "") => {
    el.classList.toggle("sending", status === "sending");
    el.classList.toggle("failed", status === "failed");
    if (!mine) {
      metaText.textContent = `Peer · ${timeStr()}`;
    } else if (status === "sending") {
      metaText.textContent = "You · Sending…";
    } else if (status === "failed") {
      metaText.textContent = errMsg ? `You · Not sent (${errMsg})` : "You · Not sent";
    } else {
      metaText.textContent = `You · ${timeStr()}`;
    }
    // Only re-render the icon when the status actually changes.
    if (mine && status !== lastStatus) {
      lastStatus = status;
      renderTick(status);
    }
  };
  setStatus(initialStatus);

  if (kind === "text") {
    const bubble = document.createElement("span");
    bubble.className = "bubble-text";
    bubble.textContent = data.text;
    el.append(bubble);
    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "copy-btn";
    copyBtn.setAttribute("aria-label", "Copy message");
    copyBtn.title = "Copy";
    copyBtn.innerHTML = '<svg viewBox="0 0 20 20" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="7" y="7" width="9" height="9" rx="1.8"/><path d="M13 7V5a1.8 1.8 0 0 0-1.8-1.8H5A1.8 1.8 0 0 0 3.2 5v6.2A1.8 1.8 0 0 0 5 13h2"/></svg>';
    copyBtn.onclick = async () => {
      try {
        await navigator.clipboard.writeText(data.text);
        toast("Copied", "ok");
      } catch {
        toast("Could not copy automatically", "err");
      }
    };
    el.append(copyBtn);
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
  const positions = flipSnapshot();
  tl.append(el);
  if (stick) {
    // Instant stick-to-bottom; FLIP (measured after the scroll) provides the glide.
    el.scrollIntoView({ block: "end", behavior: "auto" });
    $("new-msg-pill").hidden = true;
  } else {
    $("new-msg-pill").hidden = false;
  }
  flipPlay(positions);
  return { el, setStatus };
}

function system(text) {
  const el = document.createElement("div");
  el.className = "msg sys"; el.textContent = text;
  const tl = $("timeline");
  const positions = flipSnapshot();
  tl.append(el);
  el.scrollIntoView({ block: "end", behavior: "auto" });
  flipPlay(positions);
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
  if (!chatEngineReady) return;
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
