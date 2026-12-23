import { createRealtime, rawSql } from "@neon/realtime/server";
import { getHeader, parseJsonBody, type Req, type Res } from "./_lib/http.ts";
import { extractBearerToken, verifyJwt } from "./_lib/jwt.ts";
import { rateLimiterFromEnv, rateLimitKey } from "./_lib/rate-limit.ts";

const UUID = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i;

export default async function handler(req: Req, res: Res) {
  res.setHeader("Cache-Control", "no-store");
  const method = (req.method ?? "GET").toUpperCase();
  if (method !== "GET" && method !== "POST") {
    res.setHeader("Allow", "GET, POST").status(405).json({ error: "method_not_allowed" });
    return;
  }
  const { JWT_SECRET, DATABASE_URL, NEON_REALTIME_SECRET } = process.env;
  if (!JWT_SECRET || !DATABASE_URL || (method === "GET" && !NEON_REALTIME_SECRET)) {
    res.status(503).json({ error: "presence_unavailable" });
    return;
  }
  const token = extractBearerToken(getHeader(req, "authorization"));
  const actorId = verifyJwt(token ?? undefined, JWT_SECRET)?.sub;
  if (!actorId || !UUID.test(actorId)) {
    res.status(401).json({ error: "unauthorized" });
    return;
  }

  try {
    if (method === "POST") {
      const limited = await rateLimiterFromEnv(process.env).consume(rateLimitKey("presence-heartbeat", actorId), 3, 60);
      if (!limited.allowed) {
        res.setHeader("Retry-After", String(limited.retryAfterSeconds)).status(429).json({ error: "rate_limited" });
        return;
      }
      const body = await parseJsonBody(req);
      const deviceId = typeof body?.deviceId === "string" && UUID.test(body.deviceId) ? body.deviceId : null;
      if (!deviceId) {
        res.status(400).json({ error: "invalid_device" });
        return;
      }
      const { neon } = await import("@neondatabase/serverless");
      const sql = neon(DATABASE_URL);
      await sql`insert into presence_leases (user_id, device_id, last_seen_at)
        values (${actorId}::uuid, ${deviceId}::uuid, now())
        on conflict (user_id, device_id) do update set last_seen_at = excluded.last_seen_at`;
      res.status(204).end();
      return;
    }

    const realtime = createRealtime({ secret: NEON_REALTIME_SECRET!, db: "neondb" });
    const query = rawSql<{ contact_id: string; peer_id: string; username: string; last_seen_at: string | null }>(
      `select c.id as contact_id, peer.id as peer_id, peer.handle as username,
        max(p.last_seen_at) as last_seen_at
       from direct_contacts c
       join users peer on peer.id = case when c.user_low = $1::uuid then c.user_high else c.user_low end
       left join presence_leases p on p.user_id = peer.id
       where $1::uuid in (c.user_low, c.user_high) and c.status = 'accepted'
       group by c.id, c.updated_at, peer.id, peer.handle
       order by c.updated_at desc limit 200`,
      [actorId],
    );
    res.status(200).json(await realtime.seal({ query }));
  } catch (error) {
    console.error("presence handler failed", error instanceof Error ? error.name : "unknown");
    res.status(503).json({ error: "presence_unavailable" });
  }
}
