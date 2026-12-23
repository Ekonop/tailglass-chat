// GET /api/verify/stream/:sessionId  (Server-Sent Events)
//
// Pushes `{status}` to the client as soon as the session is verified, with a
// heartbeat so proxies keep the connection open. Vercel functions are capped in
// duration, so we also send the `expiresAt` and end when the session expires;
// the client falls back to /api/verify/status polling if the stream drops.
//
// For a zero-setup deployment this polls the store internally every second; on
// Neon it is still a shared source of truth, so multiple instances agree.
import { storeFromEnv } from "../../_lib/store.ts";
import { readStatus } from "../status/[sessionId].ts";
import type { Req, Res } from "../../_lib/http.ts";

const POLL_MS = 1000;

export default async function handler(req: Req, res: Res) {
  const sessionId = String(req.query.sessionId ?? "");
  if (!sessionId) {
    res.status(400).json({ error: "missing_session_id" });
    return;
  }
  if (!res.write || !res.flushHeaders) {
    // Adapter without streaming: tell the client to poll instead.
    res.status(501).json({ error: "streaming_unsupported", use: `/api/verify/status/${sessionId}` });
    return;
  }

  res.status(200);
  res.setHeader("content-type", "text/event-stream");
  res.setHeader("cache-control", "no-store, no-transform");
  res.setHeader("connection", "keep-alive");
  res.setHeader("x-accel-buffering", "no");
  res.flushHeaders();

  const store = storeFromEnv();
  const send = (event: string, data: unknown) => {
    res.write?.(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
  };

  let closed = false;
  // Let the platform know to abort this when the client disconnects.
  const reqAny = req as unknown as { on?: (e: string, cb: () => void) => void };
  reqAny.on?.("close", () => {
    closed = true;
  });

  // Initial state.
  const initial = await readStatus(store, sessionId);
  if (!initial) {
    send("error", { error: "not_found" });
    res.end();
    return;
  }
  send("status", initial);

  const started = Date.now();
  // Vercel Hobby caps a function at ~10s. Keep the stream short and hand the
  // client off to polling well before the limit, so this works on the free tier.
  const maxMs = 8_000;
  const expiresAt = new Date(initial.expiresAt).getTime();

  while (!closed) {
    if (initial.status !== "pending") break;
    if (Date.now() > expiresAt) {
      send("status", { status: "expired", expiresAt: initial.expiresAt });
      break;
    }
    if (Date.now() - started > maxMs) {
      // Hand off to polling; do not claim expiry.
      send("timeout", { use: `/api/verify/status/${sessionId}` });
      break;
    }
    await sleep(POLL_MS);
    const next = await readStatus(store, sessionId);
    if (next && next.status !== "pending") {
      send("status", next);
      break;
    }
    // Heartbeat comment keeps the connection warm.
    res.write?.(": keep-alive\n\n");
  }
  res.end();
}

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}
