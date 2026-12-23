// Unit & integration tests for rate limiting, JWT, scrypt auth, and encrypted profiles.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

import { MemoryRateLimiter, rateLimitKey } from "./rate-limit.ts";
import { extractBearerToken, signJwt, verifyJwt } from "./jwt.ts";
import { hashVerifier, verifyVerifier } from "./auth.ts";
import { MemoryProfileStore } from "./profile-store.ts";
import { fakeSaltForHandle, getSaltForHandle, loginUser, normalizeHandle, registerUser, saveProfile } from "./profiles.ts";
import registerHandler from "../register.ts";
import loginHandler from "../login.ts";
import profileHandler from "../profile.ts";
import saltHandler from "../salt.ts";
import startHandler from "../verify/start.ts";
import type { Req, Res } from "./http.ts";

const JWT_SECRET = "test-jwt-secret-value";
process.env.JWT_SECRET = JWT_SECRET;
process.env.WHATSAPP_BUSINESS_NUMBER = "15551234567";
process.env.WHATSAPP_APP_SECRET = "it-app-secret";
delete process.env.DATABASE_URL;

type Handler = (req: Req, res: Res) => Promise<void> | void;

function listen(handler: Handler): Promise<{ url: string; close: () => void }> {
  const server = createServer(async (nodeReq, nodeRes) => {
    const chunks: Buffer[] = [];
    for await (const c of nodeReq) chunks.push(c as Buffer);
    const body = Buffer.concat(chunks).toString("utf8");
    const url = new URL(nodeReq.url ?? "/", "http://localhost");
    const query: Record<string, string> = {};
    url.searchParams.forEach((v, k) => (query[k] = v));

    const res: Res = {
      status(code) {
        nodeRes.statusCode = code;
        return res;
      },
      setHeader(n, v) {
        nodeRes.setHeader(n, v as string);
        return res;
      },
      json(obj) {
        nodeRes.setHeader("content-type", "application/json");
        nodeRes.end(JSON.stringify(obj));
      },
      send(b) {
        nodeRes.end(b);
      },
      end() {
        nodeRes.end();
      },
    };

    const req: Req = {
      method: nodeReq.method,
      query,
      headers: nodeReq.headers as Record<string, string | string[] | undefined>,
      body,
      url: nodeReq.url,
    };
    await handler(req, res);
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as AddressInfo;
      resolve({ url: `http://127.0.0.1:${port}`, close: () => server.close() });
    });
  });
}

test("rate-limit: allows up to limit then blocks until window resets", async () => {
  const limiter = new MemoryRateLimiter();
  const key = rateLimitKey("verify-start", "203.0.113.10");
  const t0 = 1_000_000;

  assert.equal((await limiter.consume(key, 2, 60, t0)).allowed, true);
  assert.equal((await limiter.consume(key, 2, 60, t0 + 1000)).allowed, true);
  const blocked = await limiter.consume(key, 2, 60, t0 + 2000);
  assert.equal(blocked.allowed, false);
  assert.equal(blocked.remaining, 0);
  assert.ok(blocked.retryAfterSeconds >= 58);

  // Window reset
  const after = await limiter.consume(key, 2, 60, t0 + 60_000);
  assert.equal(after.allowed, true);
  assert.equal(after.remaining, 1);
});

test("jwt: sign, verify, reject tampered and expired", () => {
  const now = 1_700_000_000_000;
  const tok = signJwt({ sub: "u1", handle: "alice" }, JWT_SECRET, 60, now);
  const claims = verifyJwt(tok, JWT_SECRET, now + 10_000);
  assert.equal(claims?.sub, "u1");
  assert.equal(claims?.handle, "alice");

  assert.equal(verifyJwt(tok, "wrong-secret", now), null);
  assert.equal(verifyJwt(tok, JWT_SECRET, now + 61_000), null);
  assert.equal(verifyJwt(`${tok}x`, JWT_SECRET, now), null);
  assert.equal(extractBearerToken(`Bearer ${tok}`), tok);
  assert.equal(extractBearerToken("Basic abc"), null);
});

test("auth: scrypt verifier hashing round-trip and rejection", async () => {
  const stored = await hashVerifier("client-derived-verifier-123456");
  assert.ok(stored.startsWith("scrypt$"));
  assert.equal(await verifyVerifier("client-derived-verifier-123456", stored), true);
  assert.equal(await verifyVerifier("wrong-verifier-1234567890", stored), false);
});

test("profiles: pure register -> login -> saveProfile with CAS", async () => {
  assert.equal(normalizeHandle("  Alice_1 "), "alice_1");
  assert.equal(normalizeHandle("a"), null);
  assert.equal(normalizeHandle("bad handle!"), null);

  const store = new MemoryProfileStore();
  const cfg = { jwtSecret: JWT_SECRET, jwtTtlSeconds: 3600 };

  const reg = await registerUser(store, cfg, {
    handle: "Alice",
    auth_hash: "0123456789abcdef0123456789abcdef",
    pubkey: "pk_base64_example",
    kdf_salt: "salt_base64_example",
  });
  assert.equal(reg.ok, true);
  if (!reg.ok) return;

  // Duplicate handle -> 409
  const dup = await registerUser(store, cfg, {
    handle: "alice",
    auth_hash: "0123456789abcdef0123456789abcdef",
    pubkey: "pk_2",
    kdf_salt: "salt_2",
  });
  assert.equal(dup.ok, false);
  if (!dup.ok) assert.equal(dup.status, 409);

  // Wrong verifier -> 401
  const badLogin = await loginUser(store, cfg, {
    handle: "alice",
    auth_hash: "wrong_verifier_0123456789abcdef",
  });
  assert.equal(badLogin.ok, false);
  if (!badLogin.ok) assert.equal(badLogin.status, 401);

  // Good login returns salt + pubkey + jwt
  const goodLogin = await loginUser(store, cfg, {
    handle: "alice",
    auth_hash: "0123456789abcdef0123456789abcdef",
  });
  assert.equal(goodLogin.ok, true);
  if (!goodLogin.ok) return;
  assert.equal(goodLogin.kdf_salt, "salt_base64_example");
  assert.equal(goodLogin.pubkey, "pk_base64_example");

  // Save v1 (expectedVersion 0)
  const v1 = await saveProfile(store, reg.userId, { ciphertext: "ct-1", nonce: "nonce-1", version: 0 });
  assert.equal(v1.ok, true);
  if (!v1.ok) return;
  assert.equal(v1.profile.version, 1);

  // Stale CAS (version 0 when v1 exists) -> 409
  const conflict = await saveProfile(store, reg.userId, { ciphertext: "ct-bad", nonce: "nonce-2", version: 0 });
  assert.equal(conflict.ok, false);
  if (!conflict.ok) assert.equal(conflict.status, 409);

  // Update v1 -> v2
  const v2 = await saveProfile(store, reg.userId, { ciphertext: "ct-2", nonce: "nonce-2", version: 1 });
  assert.equal(v2.ok, true);
  if (!v2.ok) return;
  assert.equal(v2.profile.version, 2);

  // Salt lookup returns real salt for existing handle and deterministic fake salt otherwise
  const realSalt = await getSaltForHandle(store, cfg, "Alice");
  assert.deepEqual(realSalt, { ok: true, handle: "alice", kdf_salt: "salt_base64_example" });
  const fake1 = await getSaltForHandle(store, cfg, "ghost_user");
  const fake2 = await getSaltForHandle(store, cfg, "ghost_user");
  assert.equal(fake1.ok, true);
  assert.deepEqual(fake1, fake2);
  if (fake1.ok) {
    assert.equal(fake1.kdf_salt, fakeSaltForHandle("ghost_user", cfg.jwtSecret));
    assert.equal(Buffer.from(fake1.kdf_salt, "base64").length, 16);
  }
});

test("handlers: GET /api/salt returns deterministic 16-byte salt", async () => {
  const srv = await listen(saltHandler);
  try {
    const r = await fetch(`${srv.url}/api/salt?handle=nobody_here`, {
      headers: { "x-forwarded-for": "198.51.100.88" },
    });
    assert.equal(r.status, 200);
    const data = (await r.json()) as { handle: string; kdf_salt: string };
    assert.equal(data.handle, "nobody_here");
    assert.equal(Buffer.from(data.kdf_salt, "base64").length, 16);

    const bad = await fetch(`${srv.url}/api/salt?handle=a`, {
      headers: { "x-forwarded-for": "198.51.100.88" },
    });
    assert.equal(bad.status, 400);
  } finally {
    srv.close();
  }
});

test("handlers: register -> login -> profile GET/PUT and verify rate limit", async () => {
  const regSrv = await listen(registerHandler);
  const loginSrv = await listen(loginHandler);
  const profSrv = await listen(profileHandler);
  const startSrv = await listen(startHandler);
  try {
    // 1. Register
    const r1 = await fetch(`${regSrv.url}/api/register`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-forwarded-for": "198.51.100.1" },
      body: JSON.stringify({
        handle: "bob_tailglass",
        auth_hash: "verifier-for-bob-0123456789abcdef",
        pubkey: "bob_pk",
        kdf_salt: "bob_salt",
      }),
    });
    assert.equal(r1.status, 201);

    // 2. Login
    const r2 = await fetch(`${loginSrv.url}/api/login`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-forwarded-for": "198.51.100.1" },
      body: JSON.stringify({
        handle: "bob_tailglass",
        auth_hash: "verifier-for-bob-0123456789abcdef",
      }),
    });
    assert.equal(r2.status, 200);
    const loginData = (await r2.json()) as { token: string; kdf_salt: string };
    assert.equal(loginData.kdf_salt, "bob_salt");

    // 3. Unauthenticated profile GET -> 401
    const unauth = await fetch(`${profSrv.url}/api/profile`);
    assert.equal(unauth.status, 401);

    // 4. GET empty profile -> null
    const g1 = await fetch(`${profSrv.url}/api/profile`, {
      headers: { authorization: `Bearer ${loginData.token}` },
    });
    assert.equal(g1.status, 200);
    assert.equal(await g1.json(), null);

    // 5. PUT v1
    const p1 = await fetch(`${profSrv.url}/api/profile`, {
      method: "PUT",
      headers: { authorization: `Bearer ${loginData.token}`, "content-type": "application/json" },
      body: JSON.stringify({ ciphertext: "cipher-v1", nonce: "nonce-v1", version: 0 }),
    });
    assert.equal(p1.status, 200);
    const saved1 = (await p1.json()) as { version: number; ciphertext: string };
    assert.equal(saved1.version, 1);
    assert.equal(saved1.ciphertext, "cipher-v1");

    // 6. Verify /api/verify/start rate limit triggers 429 on 6th request from same IP
    const ip = "198.51.100.77";
    for (let i = 0; i < 5; i++) {
      const ok = await fetch(`${startSrv.url}/api/verify/start`, {
        method: "POST",
        headers: { "x-forwarded-for": ip },
      });
      assert.equal(ok.status, 200);
    }
    const limited = await fetch(`${startSrv.url}/api/verify/start`, {
      method: "POST",
      headers: { "x-forwarded-for": ip },
    });
    assert.equal(limited.status, 429);
    assert.ok(limited.headers.get("retry-after"));
  } finally {
    regSrv.close();
    loginSrv.close();
    profSrv.close();
    startSrv.close();
  }
});
