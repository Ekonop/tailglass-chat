// GET /api/profile  -> returns { ciphertext, nonce, version, updatedAt } | null
// PUT /api/profile  -> stores encrypted blob with optimistic concurrency (CAS)
//
// Authenticated via Authorization: Bearer <jwt>.
import { getHeader, parseJsonBody, type Req, type Res } from "./_lib/http.ts";
import { extractBearerToken, verifyJwt } from "./_lib/jwt.ts";
import { profileConfigFromEnv, saveProfile } from "./_lib/profiles.ts";
import { profileStoreFromEnv } from "./_lib/profile-store.ts";

export default async function handler(req: Req, res: Res) {
  const cfg = profileConfigFromEnv();
  if (!cfg.jwtSecret) {
    res.status(500).json({ error: "not_configured", detail: "JWT_SECRET" });
    return;
  }

  const token = extractBearerToken(getHeader(req, "authorization"));
  const claims = verifyJwt(token ?? undefined, cfg.jwtSecret);
  if (!claims) {
    res.status(401).json({ error: "unauthorized" });
    return;
  }

  const method = (req.method ?? "GET").toUpperCase();
  const store = profileStoreFromEnv();

  try {
    if (method === "GET") {
      const profile = await store.getProfile(claims.sub);
      if (!profile) {
        res.status(200).json(null);
        return;
      }
      res.status(200).json({
        ciphertext: profile.ciphertext,
        nonce: profile.nonce,
        version: profile.version,
        updatedAt: new Date(profile.updatedAt).toISOString(),
      });
      return;
    }

    if (method === "PUT") {
      const body = await parseJsonBody(req);
      if (!body) {
        res.status(400).json({ error: "invalid_json" });
        return;
      }
      const result = await saveProfile(store, claims.sub, body);
      if (!result.ok) {
        res.status(result.status).json({ error: result.error });
        return;
      }
      res.status(200).json(result.profile);
      return;
    }

    res.status(405).json({ error: "method_not_allowed" });
  } catch (e) {
    res.status(500).json({ error: "profile_failed", detail: String((e as Error).message ?? e) });
  }
}
