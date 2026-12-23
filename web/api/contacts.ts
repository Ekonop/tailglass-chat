import { CONTACT_PAGE_SIZE, openContactStore, type ContactStore } from "./_lib/contact-store.ts";
import { getHeader, parseJsonBody, type Req, type Res } from "./_lib/http.ts";
import { extractBearerToken, verifyJwt } from "./_lib/jwt.ts";
import { normalizeHandle } from "./_lib/profiles.ts";
import { rateLimiterFromEnv, rateLimitKey, type RateLimiter } from "./_lib/rate-limit.ts";

const UUID = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i;

function uuid(value: unknown): string | null {
  return typeof value === "string" && UUID.test(value) ? value.toLowerCase() : null;
}

interface ContactsHandlerServices {
  openStore: (url: string) => Promise<Pick<ContactStore,
    "discoverability" | "setDiscoverability" | "lookup" | "list" | "request" | "respond"
  >>;
  rateLimiter: (env: NodeJS.ProcessEnv) => RateLimiter;
}

export function createContactsHandler(services: ContactsHandlerServices, env = process.env) {
  return async function handler(req: Req, res: Res) {
    res.setHeader("Cache-Control", "no-store");
    const method = (req.method ?? "GET").toUpperCase();
    if (method !== "GET" && method !== "POST" && method !== "PATCH") {
      res.setHeader("Allow", "GET, POST, PATCH").status(405).json({ error: "method_not_allowed" });
      return;
    }

    if (!env.JWT_SECRET || !env.DATABASE_URL) {
      res.status(503).json({ error: "contacts_unavailable" });
      return;
    }

    const token = extractBearerToken(getHeader(req, "authorization"));
    const actorId = uuid(verifyJwt(token ?? undefined, env.JWT_SECRET)?.sub);
    if (!actorId) {
      res.status(401).json({ error: "unauthorized" });
      return;
    }

    const searching = method === "GET" && req.query.username !== undefined;
    try {
      // Per-account buckets keep requests usable behind shared office/mobile addresses.
      const bucket = searching ? "lookup" : method.toLowerCase();
      const limit = searching ? 20 : method === "GET" ? 90 : 12;
      const rl = await services.rateLimiter(env).consume(rateLimitKey(`contacts-${bucket}`, actorId), limit, 60);
      if (!rl.allowed) {
        res.setHeader("Retry-After", String(rl.retryAfterSeconds)).status(429)
          .json({ error: "rate_limited", retryAfterSeconds: rl.retryAfterSeconds });
        return;
      }

      const store = await services.openStore(env.DATABASE_URL);
      const discoverable = await store.discoverability(actorId);
      if (discoverable === null) {
        res.status(401).json({ error: "unauthorized" });
        return;
      }

      if (searching) {
        const input = req.query.username;
        const username = typeof input === "string" ? normalizeHandle(input.trim().replace(/^@/, "")) : null;
        if (!username) {
          res.status(400).json({ error: "invalid_username" });
          return;
        }
        const user = await store.lookup(actorId, username);
        if (!user) {
          res.status(404).json({ error: "user_not_found" });
          return;
        }
        res.status(200).json(user);
        return;
      }

      if (method === "GET") {
        const after = uuid(req.query.after);
        if (req.query.after !== undefined && !after) {
          res.status(400).json({ error: "invalid_cursor" });
          return;
        }
        const page = await store.list(actorId, after);
        const contacts = page.slice(0, CONTACT_PAGE_SIZE);
        res.status(200).json({
          discoverable,
          contacts,
          nextCursor: page.length > CONTACT_PAGE_SIZE ? contacts.at(-1)?.id ?? null : null,
        });
        return;
      }

      const body = await parseJsonBody(req);
      if (!body) {
        res.status(400).json({ error: "invalid_json" });
        return;
      }

      if (method === "PATCH") {
        if (typeof body.discoverable !== "boolean") {
          res.status(400).json({ error: "invalid_discoverability" });
          return;
        }
        if (!await store.setDiscoverability(actorId, body.discoverable)) {
          res.status(401).json({ error: "unauthorized" });
          return;
        }
        res.status(200).json({ discoverable: body.discoverable });
        return;
      }

      if (body.action === "request") {
        const peerId = uuid(body.peerId);
        if (!peerId || actorId === peerId) {
          res.status(400).json({ error: "invalid_peer" });
          return;
        }
        const contact = await store.request(actorId, peerId);
        if (!contact) {
          res.status(404).json({ error: "request_unavailable" });
          return;
        }
        res.status(200).json(contact);
        return;
      }

      if (body.action === "accept" || body.action === "decline") {
        const contactId = uuid(body.contactId);
        if (!contactId) {
          res.status(400).json({ error: "invalid_contact" });
          return;
        }
        const contact = await store.respond(actorId, contactId, body.action === "accept" ? "accepted" : "declined");
        if (!contact) {
          res.status(404).json({ error: "request_unavailable" });
          return;
        }
        res.status(200).json(contact);
        return;
      }

      res.status(400).json({ error: "invalid_action" });
    } catch (error) {
      // Driver messages can include connection details. Keep them out of responses and logs.
      console.error("contacts handler failed", error instanceof Error ? error.name : "unknown");
      res.status(503).json({ error: "contacts_unavailable" });
    }
  };
}

export default createContactsHandler({ openStore: openContactStore, rateLimiter: rateLimiterFromEnv });
