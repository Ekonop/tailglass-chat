// POST /api/verify/start
// Creates a short-lived verification session and returns the wa.me deep link.
// Zero SMS cost: the user taps the link (or scans a QR of it) and sends the
// pre-filled VERIFY-<token> message from their own WhatsApp.
import { configFromEnv, startVerification } from "../_lib/core.ts";
import { storeFromEnv } from "../_lib/store.ts";
import { clientIp, envInt, rateLimiterFromEnv, rateLimitKey } from "../_lib/rate-limit.ts";
import type { Req, Res } from "../_lib/http.ts";

export default async function handler(req: Req, res: Res) {
  if ((req.method ?? "GET").toUpperCase() !== "POST") {
    res.status(405).json({ error: "method_not_allowed" });
    return;
  }

  const cfg = configFromEnv();
  if (!cfg.businessNumber || !cfg.tokenSecret) {
    res.status(500).json({ error: "not_configured", detail: "WHATSAPP_BUSINESS_NUMBER / WHATSAPP_APP_SECRET" });
    return;
  }

  try {
    const limiter = rateLimiterFromEnv();
    const limit = envInt(process.env, "VERIFY_RATE_LIMIT", 5, 100);
    const windowSec = envInt(process.env, "VERIFY_RATE_WINDOW_SECONDS", 60, 3600);
    const rl = await limiter.consume(rateLimitKey("verify-start", clientIp(req)), limit, windowSec);
    if (!rl.allowed) {
      res.setHeader("Retry-After", String(rl.retryAfterSeconds));
      res.status(429).json({ error: "rate_limited", retryAfterSeconds: rl.retryAfterSeconds });
      return;
    }

    const store = storeFromEnv();
    const result = await startVerification(store, cfg);
    res.status(200).json(result);
  } catch (e) {
    res.status(500).json({ error: "start_failed", detail: String((e as Error).message ?? e) });
  }
}
