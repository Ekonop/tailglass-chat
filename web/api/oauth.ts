import { randomBytes } from "node:crypto";
import { createRemoteJWKSet, jwtVerify } from "jose";
import { neon } from "@neondatabase/serverless";
import { extractBearerToken, signJwt } from "./_lib/jwt.ts";
import { getHeader, parseJsonBody, type Req, type Res } from "./_lib/http.ts";
import { normalizeHandle, profileConfigFromEnv } from "./_lib/profiles.ts";
import { clientIp, rateLimitKey, rateLimiterFromEnv } from "./_lib/rate-limit.ts";

type Account = { id: string; handle: string };
const providers = new Set(["google.com", "github.com"]);
const signingKeys = createRemoteJWKSet(new URL(
  "https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com",
));

export default async function handler(req: Req, res: Res) {
  res.setHeader("Cache-Control", "no-store");
  if (req.method !== "POST") {
    res.status(405).json({ error: "method_not_allowed" });
    return;
  }

  const projectId = process.env.FIREBASE_PROJECT_ID;
  const database = process.env.DATABASE_URL;
  const cfg = profileConfigFromEnv();
  if (!projectId || !database || !cfg.jwtSecret || process.env.FIREBASE_AUTH_EMULATOR_HOST) {
    res.status(503).json({ error: "not_configured" });
    return;
  }
  const idToken = extractBearerToken(getHeader(req, "authorization"));
  if (!idToken || idToken.length > 8192) {
    res.status(401).json({ error: "unauthorized" });
    return;
  }

  try {
    const limit = await rateLimiterFromEnv().consume(rateLimitKey("oauth", clientIp(req)), 20, 60);
    if (!limit.allowed) {
      res.setHeader("Retry-After", String(limit.retryAfterSeconds));
      res.status(429).json({ error: "rate_limited" });
      return;
    }

    const result = await jwtVerify(idToken, signingKeys, {
      issuer: `https://securetoken.google.com/${projectId}`,
      audience: projectId,
      algorithms: ["RS256"],
      requiredClaims: ["sub", "iat", "exp", "auth_time", "firebase"],
    }).catch(() => null);
    const identity = result?.payload;
    const provider = (identity?.firebase as { sign_in_provider?: string } | undefined)?.sign_in_provider;
    const uid = identity?.sub;
    const now = Math.floor(Date.now() / 1000);
    if (!result?.protectedHeader.kid || !provider || !providers.has(provider)
      || !uid || uid.length > 128
      || typeof identity.iat !== "number" || identity.iat > now
      || typeof identity.auth_time !== "number" || identity.auth_time > now) {
      res.status(401).json({ error: "unauthorized" });
      return;
    }

    const body = await parseJsonBody(req);
    if (!body) {
      res.status(400).json({ error: "invalid_json" });
      return;
    }

    const sql = neon(database);
    const [existing] = (await sql`
      select id, handle from users where firebase_uid = ${uid}
    `) as Account[];
    let account = existing;
    if (!account) {
      if (!Object.hasOwn(body, "handle")) {
        res.status(409).json({ error: "username_required" });
        return;
      }
      const handle = normalizeHandle(body.handle);
      if (!handle) {
        res.status(400).json({ error: "invalid_handle" });
        return;
      }
      // OAuth accounts do not have a password verifier or a password-derived profile key.
      const salt = randomBytes(16).toString("base64");
      try {
        [account] = (await sql`
          insert into users (handle, auth_hash, pubkey, kdf_salt, firebase_uid)
          values (${handle}, '!oauth', 'ephemeral', ${salt}, ${uid})
          on conflict (firebase_uid) do update set firebase_uid = excluded.firebase_uid
          returning id, handle
        `) as Account[];
      } catch (err) {
        if ((err as { code?: string }).code !== "23505") throw err;
        res.status(409).json({ error: "handle_taken" });
        return;
      }
    }

    res.status(200).json({
      handle: account.handle,
      userId: account.id,
      token: signJwt({ sub: account.id, handle: account.handle }, cfg.jwtSecret, cfg.jwtTtlSeconds),
      expiresIn: cfg.jwtTtlSeconds,
    });
  } catch (err) {
    console.error("Tailglass OAuth request failed", (err as { code?: string }).code ?? "unknown");
    res.status(500).json({ error: "oauth_failed" });
  }
}
