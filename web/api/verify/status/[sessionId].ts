// GET /api/verify/status/:sessionId
// Lightweight polling fallback for clients (or environments) where SSE is
// unavailable. Returns only the status + expiry; never the phone number.
import { storeFromEnv } from "../../_lib/store.ts";
import type { VerifySession, VerifyStore } from "../../_lib/store.ts";
import type { Req, Res } from "../../_lib/http.ts";

export async function readStatus(store: VerifyStore, sessionId: string, now = Date.now()): Promise<
  { status: VerifySession["status"]; expiresAt: string } | null
> {
  const s = await store.get(sessionId);
  if (!s) return null;
  // Lazily expire on read so the client does not hang on a dead session.
  if (s.status === "pending" && s.expiresAt <= now) {
    await store.markExpired(sessionId);
    return { status: "expired", expiresAt: new Date(s.expiresAt).toISOString() };
  }
  return { status: s.status, expiresAt: new Date(s.expiresAt).toISOString() };
}

export default async function handler(req: Req, res: Res) {
  const sessionId = String(req.query.sessionId ?? "");
  if (!sessionId) {
    res.status(400).json({ error: "missing_session_id" });
    return;
  }
  const result = await readStatus(storeFromEnv(), sessionId);
  if (!result) {
    res.status(404).json({ error: "not_found" });
    return;
  }
  res.status(200).setHeader("cache-control", "no-store").json(result);
}
