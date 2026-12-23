// Tailglass Chat — browser client.
//
// The TCH1 envelope, port numbers, and invite parsing all come from the Rust
// core (compiled to wasm in pkg/tailglass_web.js). This file only wires DOM to
// that engine, so the browser speaks the exact same protocol as the native app
// and tailscale/tailcatchat.

import init, {
  packText, packHello, packFile, unpackEnvelope, ports,
} from "../pkg/tailglass_web.js";

const DERP_MAP_URL = new URL("./derpmap.json", location.href).toString();
const KEY_STORAGE = "tailglass-web-key";
const APP_URL = "https://tailscale.github.io/tailcatchat/";

const $ = (id) => document.getElementById(id);
const P = ports(); // { legacy, control, text, file, voice }

let listener = null;   // { addr, privateKeyJSON, close }
let ourAddr = "";      // our listener address
let peerAddr = "";     // active peer address
let connected = false;

// ---- boot -----------------------------------------------------------------
await init();
$("send").disabled = false;

if (inviteFromHash()) {
  connectFromInvite();
}

// ---- room -----------------------------------------------------------------
$("start-btn").onclick = startListener;

async function startListener() {
  if (listener) return listener;
  $("start-btn").disabled = true;
  const privateKey = localStorage.getItem(KEY_STORAGE) || "";
  try {
    listener = await tgListen({
      derpMapURL: DERP_MAP_URL,
      privateKey,
      onConnection: handleConnection,
    });
    localStorage.setItem(KEY_STORAGE, listener.privateKeyJSON);
    ourAddr = listener.addr;
    $("room-label").textContent = "Room · " + mask(listener.addr);
    $("qr-btn").disabled = false;
    $("start-btn").textContent = "Room is open";
    setPeer("Listening", "info");
    return listener;
  } catch (e) {
    $("start-btn").disabled = false;
    $("room-label").textContent = "Listen failed: " + e.message;
    throw e;
  }
}

const tgListen = (opts) => globalThis.tgListen(opts);
const tgDial = (opts) => globalThis.tgDial(opts);

// ---- join -----------------------------------------------------------------
$("join-btn").onclick = () => {
  const raw = $("invite").value.trim();
  const addr = parseInvite(raw);
  if (!addr) { alert("That doesn't look like a tc… address or invite URL."); return; }
  joinAddress(addr);
};

async function joinAddress(addr) {
  peerAddr = addr;
  setPeer("Connecting…", "info");
  await startListener();
  // Bidirectional handshake: tell the host our own listener address.
  try {
    await sendEnvelope(addr, packHello(ourAddr), P.control);
    connected = true;
    setPeer("Peer connected", "ok");
    system("they're hear meow");
  } catch (e) {
    setPeer("Handshake failed", "err");
    system("handshake failed: " + e.message);
  }
}

// ---- incoming -------------------------------------------------------------
async function handleConnection(conn) {
  const port = conn.port;
  const bytes = await readAll(conn);
  if (port === P.control) {
    try {
      // `hello` carries replyTo in the JSON header; read it directly.
      const len = new DataView(bytes.buffer).getUint32(4);
      const meta = JSON.parse(new TextDecoder().decode(bytes.subarray(8, 8 + len)));
      if (meta.type === "hello" && meta.replyTo) {
        peerAddr = meta.replyTo;
        connected = true;
        setPeer("Peer connected", "ok");
        system("they're hear meow");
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
    system("could not read message: " + e.message);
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
  const conn = await tgDial({ addr, derpMapURL: DERP_MAP_URL, port });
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
  if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); sendText(); }
});

async function sendText() {
  const text = $("msg").value;
  if (!text.trim() || !peerAddr) return;
  try {
    await sendEnvelope(peerAddr, packText(text), P.text);
    addMessage("text", { text }, true);
    $("msg").value = "";
  } catch (e) { system("send failed: " + e.message); }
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
    } catch (e) { system("file send failed: " + e.message); }
  };
  input.click();
};

// ---- voice ----------------------------------------------------------------
let mediaRecorder = null;
let chunks = [];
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
      } catch (err) { system("voice send failed: " + err.message); }
    };
    var started = performance.now();
    mediaRecorder.start();
    $("ptt").classList.add("recording");
  } catch (err) { system("microphone unavailable: " + err.message); }
});
["pointerup", "pointerleave", "pointercancel"].forEach((n) =>
  $("ptt").addEventListener(n, (e) => {
    e.preventDefault();
    if (mediaRecorder && mediaRecorder.state === "recording") mediaRecorder.stop();
    $("ptt").classList.remove("recording");
  }),
);

// Voice envelope needs a dedicated packer; build it from packFile-like shape.
function packVoice(mime, duration, data) {
  const json = new TextEncoder().encode(JSON.stringify({ type: "voice", mime, duration, v: 1 }));
  const out = new Uint8Array(8 + json.length + data.length);
  out.set(new Uint8Array([0x54, 0x43, 0x48, 0x31]), 0); // "TCH1"
  new DataView(out.buffer).setUint32(4, json.length);
  out.set(json, 8); out.set(data, 8 + json.length);
  return out;
}

// ---- rendering ------------------------------------------------------------
function addMessage(kind, data, mine) {
  $("empty")?.remove();
  const el = document.createElement("div");
  el.className = "msg " + (mine ? "mine" : "theirs");
  const meta = document.createElement("div");
  meta.className = "meta";
  meta.textContent = `${mine ? "You" : "Peer"} · ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;

  if (kind === "text") {
    el.textContent = data.text;
  } else if (kind === "file") {
    const url = URL.createObjectURL(data.blob);
    if (data.blob.type.startsWith("image/")) {
      const img = document.createElement("img");
      img.className = "preview"; img.src = url; img.alt = data.name;
      el.append(img);
    }
    const row = document.createElement("div");
    row.className = "file";
    row.innerHTML = `📄 <span>${data.name}</span> · <a href="${url}" download="${data.name}">Download</a>`;
    el.append(row);
  } else if (kind === "voice") {
    const audio = document.createElement("audio");
    audio.controls = true; audio.src = URL.createObjectURL(data.blob);
    if (!mine) audio.autoplay = true;
    el.append(audio);
  }
  el.append(meta);
  $("timeline").append(el);
  el.scrollIntoView({ block: "end" });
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
  await joinAddress(addr);
}
window.addEventListener("hashchange", connectFromInvite);

function mask(addr) {
  return addr ? addr.slice(0, 8) + "…" : "";
}
