// GET /api/salt?handle=<handle>
// Returns the client KDF salt so a user can sign in on a brand-new device
// without caching anything beforehand. For unknown handles, returns a
// deterministic HMAC-derived fake 16-byte salt to prevent handle enumeration.
import type { Req, Res } from "./_lib/http.ts";
import { getSaltForHandle, profileConfigFromEnv } from "./_lib/profiles.ts";
import { profileStoreFromEnv } from "./_lib/profile-store.ts";
import { clientIp, envInt, rateLimiterFromEnv, rateLimitKey } from "./_lib/rate-limit.ts";

export default async function handler(req: Req, res: Res) {
  if ((req.method ?? "GET").toUpperCase() !== "GET") {
    res.status(405).json({ error: "method_not_allowed" });
    return;
  }

  const cfg = profileConfigFromEnv();
  if (!cfg.jwtSecret) {
    res.status(500).json({ error: "not_configured", detail: "JWT_SECRET" });
    return;
  }

  try {
    const limiter = rateLimiterFromEnv();
    const limit = envInt(process.env, "SALT_RATE_LIMIT", 20, 200);
    const windowSec = envInt(process.env, "SALT_RATE_WINDOW_SECONDS", 60, 3600);
    const rl = await limiter.consume(rateLimitKey("salt", clientIp(req)), limit, windowSec);
    if (!rl.allowed) {
      res.setHeader("Retry-After", String(rl.retryAfterSeconds));
      res.status(429).json({ error: "rate_limited", retryAfterSeconds: rl.retryAfterSeconds });
      return;
    }

    const rawHandle = Array.isArray(req.query.handle) ? req.query.handle[0] : req.query.handle;
    const store = profileStoreFromEnv();
    const result = await getSaltForHandle(store, cfg, rawHandle);
    if (!result.ok) {
      res.status(result.status).json({ error: result.error });
      return;
    }

    res.setHeader("cache-control", "no-store");
    res.status(200).json({ handle: result.handle, kdf_salt: result.kdf_salt });
  } catch (e) {
    res.status(500).json({ error: "salt_failed", detail: String((e as Error).message ?? e) });
  }
}
