import test from "node:test";
import assert from "node:assert/strict";
import { createContactsHandler } from "../contacts.ts";
import { CONTACT_PAGE_SIZE, type DirectContact } from "./contact-store.ts";
import type { Req, Res } from "./http.ts";
import { signJwt } from "./jwt.ts";
import { MemoryRateLimiter } from "./rate-limit.ts";

const alice = "00000000-0000-4000-8000-000000000001";
const bob = "00000000-0000-4000-8000-000000000002";
const contact = "00000000-0000-4000-8000-000000000003";
const env = { DATABASE_URL: "test-database", JWT_SECRET: "contacts-test-secret" };

function fixture() {
  let discoverable = false;
  let opens = 0;
  const limiter = new MemoryRateLimiter();
  const outgoing = {
    id: contact,
    peer: { id: bob, username: "bob" },
    state: "outgoing",
    updatedAt: "2026-12-24T00:00:00.000Z",
  } satisfies DirectContact;
  const handler = createContactsHandler({
    openStore: async () => {
      opens++;
      return {
        discoverability: async (id) => id === alice ? discoverable : null,
        setDiscoverability: async (_id, value) => { discoverable = value; return true; },
        lookup: async (_id, name) => name === "bob" ? outgoing.peer : null,
        list: async (_id, after) => after ? [] : Array.from(
          { length: CONTACT_PAGE_SIZE + 1 },
          (_, i) => ({ ...outgoing, id: `00000000-0000-4000-8000-${String(i + 10).padStart(12, "0")}` }),
        ),
        request: async (_id, peerId) => peerId === bob ? outgoing : null,
        respond: async () => null,
      };
    },
    rateLimiter: () => limiter,
  }, env);

  async function call(method = "GET", query: Req["query"] = {}, body = "", actor: string | null = alice) {
    const headers = actor
      ? { authorization: `Bearer ${signJwt({ sub: actor, handle: "alice" }, env.JWT_SECRET)}` }
      : {};
    let status = 0;
    let payload: unknown;
    const responseHeaders: Record<string, string | string[]> = {};
    const res: Res = {
      status(code) { status = code; return this; },
      setHeader(name, value) { responseHeaders[name.toLowerCase()] = value; return this; },
      json(value) { payload = value; },
      send() {},
      end() {},
    };
    await handler({ method, query, headers, body }, res);
    return { status, body: payload, headers: responseHeaders };
  }

  return { call, opens: () => opens };
}

test("contacts requires auth and returns only public directory fields", async () => {
  const { call, opens } = fixture();
  assert.equal((await call("GET", { username: "bob" }, "", null)).status, 401);
  assert.equal(opens(), 0);
  assert.equal((await call("GET", { username: "bob" }, "", bob)).status, 401);

  const found = await call("GET", { username: " @BOB " });
  assert.equal(found.status, 200);
  assert.equal(found.headers["cache-control"], "no-store");
  assert.deepEqual(found.body, { id: bob, username: "bob" });
  assert.equal((await call("GET", { username: "other" })).status, 404);
  assert.equal((await call("GET", { username: ["bob", "other"] })).status, 400);
});

test("contacts validates writes and lists by cursor", async () => {
  const { call } = fixture();
  const enabled = await call("PATCH", {}, '{"discoverable":true}');
  assert.deepEqual(enabled.body, { discoverable: true });
  assert.equal((await call("PATCH", {}, '{"discoverable":"true"}')).status, 400);

  assert.equal((await call("POST", {}, JSON.stringify({ action: "request", peerId: alice }))).status, 400);
  const request = await call("POST", {}, JSON.stringify({ action: "request", peerId: bob }));
  assert.equal(request.status, 200);
  assert.equal((request.body as DirectContact).id, contact);
  assert.equal((await call("POST", {}, JSON.stringify({ action: "accept", contactId: contact }))).status, 404);

  const response = await call();
  const page = response.body as { discoverable: boolean; contacts: DirectContact[]; nextCursor: string };
  assert.equal(page.discoverable, true);
  assert.equal(page.contacts.length, CONTACT_PAGE_SIZE);
  assert.equal(page.nextCursor, page.contacts.at(-1)?.id);
  assert.deepEqual((await call("GET", { after: page.nextCursor })).body, {
    discoverable: true, contacts: [], nextCursor: null,
  });
  assert.equal((await call("GET", { after: "invalid" })).status, 400);
});

test("contacts rate limits exact username lookup with a retry header", async () => {
  const { call, opens } = fixture();
  for (let attempt = 0; attempt < 20; attempt++) {
    assert.equal((await call("GET", { username: "bob" })).status, 200);
  }
  const limited = await call("GET", { username: "bob" });
  assert.equal(limited.status, 429);
  assert.ok(Number(limited.headers["retry-after"]) > 0);
  assert.equal(opens(), 20);
});
