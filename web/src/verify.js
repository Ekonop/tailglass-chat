// Reusable Reverse OTP verification flow for the web client.
//
// Platform-aware handoff:
//   - Android/iOS  -> open the wa.me deep link directly.
//   - Desktop/web  -> show a QR of the wa.me link + "Open in WhatsApp Web"
//                     fallback, a countdown, and auto-complete when the
//                     backend reports the session verified.
//
// Real-time: polling is the reliable path (works within Vercel Hobby's short
// function limits). SSE is used opportunistically to reduce latency and is
// re-established after each short stream ends.

/** @typedef {{sessionId: string, waLink: string, expiresAt: string, ttlSeconds: number}} StartResult */

export function isMobile() {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent || "";
  return /Android|iPhone|iPad|iPod|Mobile/i.test(ua);
}

/** Builds a WhatsApp Web URL that opens the same pre-filled message. */
export function whatsappWebLink(waLink) {
  // wa.me/<num>?text=<...>  ->  https://web.whatsapp.com/send?phone=<num>&text=<...>
  try {
    const u = new URL(waLink);
    const num = u.pathname.replace(/^\//, "");
    const text = u.searchParams.get("text") || "";
    return `https://web.whatsapp.com/send?phone=${encodeURIComponent(num)}&text=${encodeURIComponent(text)}`;
  } catch {
    return waLink;
  }
}

export class VerificationFlow {
  /**
   * @param {object} opts
   * @param {string} [opts.base] API base (default same-origin)
   * @param {(s: StartResult) => void} opts.onStart
   * @param {(msg: string) => void} [opts.onError]
   */
  constructor(opts) {
    this.base = opts.base ?? "";
    this.onStart = opts.onStart;
    this.onError = opts.onError ?? (() => {});
    this.session = null;
    this.timer = null;
    this.sse = null;
    this.polling = null;
    this.done = false;
  }

  /** Begins a verification session. */
  async start() {
    this.stop();
    this.done = false;
    const res = await fetch(`${this.base}/api/verify/start`, { method: "POST" });
    if (!res.ok) {
      const j = await res.json().catch(() => ({}));
      throw new Error(j.detail || j.error || `start failed (${res.status})`);
    }
    this.session = await res.json();
    this.onStart(this.session);
    this.beginAwait();
    return this.session;
  }

  /** Waits for completion: SSE first, polling as the reliable backbone. */
  beginAwait() {
    if (!this.session) return;
    const id = this.session.sessionId;
    const expiresAt = new Date(this.session.expiresAt).getTime();

    // Countdown hook (the UI renders it; we just keep expiry in mind).
    this.polling = setInterval(async () => {
      if (this.done) return;
      if (Date.now() > expiresAt) {
        this.finish("expired");
        return;
      }
      try {
        const r = await fetch(`${this.base}/api/verify/status/${id}`, { cache: "no-store" });
        if (!r.ok) return;
        const s = await r.json();
        if (s.status && s.status !== "pending") this.finish(s.status);
      } catch {
        /* transient; keep polling */
      }
    }, 2000);

    this.openStream(id);
  }

  openStream(id) {
    try {
      const es = new EventSource(`${this.base}/api/verify/stream/${id}`);
      this.sse = es;
      es.addEventListener("status", (ev) => {
        try {
          const s = JSON.parse(ev.data);
          if (s.status && s.status !== "pending") this.finish(s.status);
        } catch { /* ignore */ }
      });
      es.addEventListener("timeout", () => {
        // Stream ended within the function limit; reopen after a beat so we
        // keep a near-real-time channel while polling carries the load.
        es.close();
        if (!this.done) setTimeout(() => !this.done && this.openStream(id), 500);
      });
      es.onerror = () => {
        es.close();
        if (!this.done) setTimeout(() => !this.done && this.openStream(id), 2000);
      };
    } catch {
      /* EventSource unsupported: polling alone is fine */
    }
  }

  finish(status) {
    if (this.done) return;
    this.done = true;
    this.stop();
    this.onDone?.(status);
  }

  /** Register the completion callback. */
  onComplete(cb) {
    this.onDone = cb;
    return this;
  }

  stop() {
    if (this.polling) clearInterval(this.polling);
    this.polling = null;
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    if (this.sse) {
      try { this.sse.close(); } catch { /* noop */ }
    }
    this.sse = null;
  }
}
