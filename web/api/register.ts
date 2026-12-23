// POST /api/register
// Creates an account storing only a scrypt hash of the client auth verifier,
// the identity public key, and the client KDF salt. Never sees plaintext data.
import { parseJsonBody, type Req, type Res } from "./_lib/http.ts";
import { profileConfigFromEnv, registerUser } from "./_lib/profiles.ts";
import { profileStoreFromEnv } from "./_lib/profile-store.ts";
import { clientIp, envInt, rateLimiterFromEnv, rateLimitKey } from "./_lib/rate-limit.ts";

export default async function handler(req: Req, res: Res) {
  if ((req.method ?? "GET").toUpperCase() !== "POST") {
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
    const limit = envInt(process.env, "AUTH_RATE_LIMIT", 10, 100);
    const windowSec = envInt(process.env, "AUTH_RATE_WINDOW_SECONDS", 60, 3600);
    const rl = await limiter.consume(rateLimitKey("register", clientIp(req)), limit, windowSec);
    if (!rl.allowed) {
      res.setHeader("Retry-After", String(rl.retryAfterSeconds));
      res.status(429).json({ error: "rate_limited", retryAfterSeconds: rl.retryAfterSeconds });
      return;
    }

    const body = await parseJsonBody(req);
    if (!body) {
      res.status(400).json({ error: "invalid_json" });
      return;
    }

    const store = profileStoreFromEnv();
    const result = await registerUser(store, cfg, body);
    if (!result.ok) {
      res.status(result.status).json({ error: result.error });
      return;
    }

    res.status(201).json({
      userId: result.userId,
      handle: result.handle,
      token: result.token,
      expiresIn: result.expiresIn,
    });
  } catch (e) {
    res.status(500).json({ error: "register_failed", detail: String((e as Error).message ?? e) });
  }
}
