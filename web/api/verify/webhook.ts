// GET  /api/verify/webhook  -> Meta subscription challenge
// POST /api/verify/webhook  -> incoming WhatsApp message (signature-verified)
//
// The POST path verifies X-Hub-Signature-256 with WHATSAPP_APP_SECRET before it
// parses anything. On a matching VERIFY-<token> it marks the session verified.
import { buildChallenge, configFromEnv, processWebhook } from "../_lib/core.ts";
import { verifyHubSignature } from "../_lib/crypto.ts";
import { storeFromEnv } from "../_lib/store.ts";
import { getHeader, readRawBody } from "../_lib/http.ts";
import type { Req, Res } from "../_lib/http.ts";

export default async function handler(req: Req, res: Res) {
  const method = (req.method ?? "GET").toUpperCase();

  if (method === "GET") {
    const challenge = buildChallenge(req.query, process.env.WHATSAPP_WEBHOOK_VERIFY_TOKEN ?? "");
    if (challenge.ok) {
      res.status(200).setHeader("content-type", "text/plain").send(challenge.body);
    } else {
      res.status(403).json({ error: "challenge_failed", reason: challenge.reason });
    }
    return;
  }

  if (method === "POST") {
    const raw = await readRawBody(req as Req & { rawBody?: string });
    const signature = getHeader(req, "x-hub-signature-256");
    const appSecret = process.env.WHATSAPP_APP_SECRET ?? "";

    // Reject unsigned/incorrectly-signed deliveries early (before any parse).
    if (!verifyHubSignature(raw, signature, appSecret)) {
      res.status(401).json({ error: "bad_signature" });
      return;
    }

    const cfg = configFromEnv();
    try {
      const store = storeFromEnv();
      const outcome = await processWebhook(store, cfg, {
        rawBody: raw,
        signatureHeader: signature,
        appSecret,
      });
      // Meta expects 200 quickly; delivery is already handled.
      res.status(200).json({ ok: true, outcome: outcome.kind });
    } catch (e) {
      // Still 200 so Meta does not retry-storm on transient issues, but log.
      console.error("verify webhook error", (e as Error).message);
      res.status(200).json({ ok: false });
    }
    return;
  }

  res.status(405).json({ error: "method_not_allowed" });
}
