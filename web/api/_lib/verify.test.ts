// Unit + integration tests for Reverse OTP. Run with:  node --test
// No dependencies: uses Node's built-in test runner + TypeScript support.
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  generateToken,
  hashToken,
  maskPhone,
  signHubPayload,
  verifyHubSignature,
} from "./crypto.ts";
import { extractVerifyToken, parseInboundMessages } from "./payload.ts";
import { MemoryStore } from "./store.ts";
import type { VerifyConfig } from "./core.ts";
import {
  buildChallenge,
  buildWaLink,
  processWebhook,
  startVerification,
} from "./core.ts";

const CFG: VerifyConfig = {
  businessNumber: "15551234567",
  tokenSecret: "test-app-secret",
  ttlSeconds: 300,
};

const APP_SECRET = "test-app-secret";

function metaPayload(from: string, body: string): string {
  return JSON.stringify({
    object: "whatsapp_business_account",
    entry: [
      {
        id: "WABA",
        changes: [
          { value: { messages: [{ from, id: "wamid.1", timestamp: "1", type: "text", text: { body } }] } },
        ],
      },
    ],
  });
}

// ---- token generation -------------------------------------------------------

test("generateToken is uppercase base32 and unique", () => {
  const seen = new Set<string>();
  for (let i = 0; i < 500; i++) {
    const t = generateToken(16);
    assert.match(t, /^[0-9A-HJKMNP-TV-Z]{20,26}$/);
    assert.ok(!seen.has(t), "tokens must be unique");
    seen.add(t);
  }
});

test("hashToken is stable and secret-dependent", () => {
  const t = generateToken(16);
  assert.equal(hashToken(t, "a"), hashToken(t, "a"));
  assert.notEqual(hashToken(t, "a"), hashToken(t, "b"));
  assert.match(hashToken(t, "a"), /^[0-9a-f]{64}$/);
});

// ---- wa link ----------------------------------------------------------------

test("buildWaLink pre-fills VERIFY-<token>", () => {
  const link = buildWaLink("15551234567", "ABCD1234");
  assert.equal(link, "https://wa.me/15551234567?text=VERIFY-ABCD1234");
});

// ---- signature validation ---------------------------------------------------

test("verifyHubSignature accepts a valid signature", () => {
  const body = '{"hello":"world"}';
  const sig = signHubPayload(body, APP_SECRET);
  assert.equal(verifyHubSignature(body, sig, APP_SECRET), true);
});

test("verifyHubSignature rejects tampered body, wrong secret, and malformed header", () => {
  const body = '{"hello":"world"}';
  const sig = signHubPayload(body, APP_SECRET);
  assert.equal(verifyHubSignature(body + "x", sig, APP_SECRET), false, "tampered body");
  assert.equal(verifyHubSignature(body, sig, "other-secret"), false, "wrong secret");
  assert.equal(verifyHubSignature(body, "md5=abc", APP_SECRET), false, "wrong algo prefix");
  assert.equal(verifyHubSignature(body, undefined, APP_SECRET), false, "missing header");
  assert.equal(verifyHubSignature(body, "sha256=deadbeef", APP_SECRET), false, "bad length");
});

// ---- payload parsing --------------------------------------------------------

test("parseInboundMessages extracts from + text", () => {
  const msgs = parseInboundMessages(JSON.parse(metaPayload("15550001111", "VERIFY-ABCD")));
  assert.equal(msgs.length, 1);
  assert.equal(msgs[0].from, "15550001111");
  assert.equal(msgs[0].text, "VERIFY-ABCD");
});

test("extractVerifyToken matches only VERIFY-<token>", () => {
  assert.equal(extractVerifyToken("VERIFY-ABC123"), "ABC123");
  assert.equal(extractVerifyToken("verify-abc123"), "ABC123");
  assert.equal(extractVerifyToken("hello VERIFY-ABC123"), null);
  assert.equal(extractVerifyToken("VERIFY-"), null);
});

// ---- end-to-end: start -> webhook -> verified -------------------------------

test("full flow: start then matching webhook verifies the session", async () => {
  const store = new MemoryStore();
  const now = 1_000_000_000_000;
  const start = await startVerification(store, CFG, now);

  // Extract the token from the link (what the user would send).
  const token = decodeURIComponent(start.waLink).split("VERIFY-")[1];
  const body = metaPayload("15550001111", `VERIFY-${token}`);
  const sig = signHubPayload(body, APP_SECRET);

  const outcome = await processWebhook(
    store,
    CFG,
    { rawBody: body, signatureHeader: sig, appSecret: APP_SECRET },
    now + 1000,
  );
  assert.equal(outcome.kind, "verified");
  if (outcome.kind === "verified") {
    assert.equal(outcome.sessionId, start.sessionId);
    assert.equal(outcome.phone, "15550001111");
  }

  const s = await store.get(start.sessionId);
  assert.equal(s?.status, "verified");
  assert.equal(s?.phone, "15550001111");
});

test("webhook with bad signature is rejected and does not verify", async () => {
  const store = new MemoryStore();
  const start = await startVerification(store, CFG, 1_000_000_000_000);
  const token = decodeURIComponent(start.waLink).split("VERIFY-")[1];
  const body = metaPayload("15550001111", `VERIFY-${token}`);

  const outcome = await processWebhook(
    store,
    CFG,
    { rawBody: body, signatureHeader: "sha256=deadbeef", appSecret: APP_SECRET },
    1_000_000_001_000,
  );
  assert.equal(outcome.kind, "rejected");
  assert.equal((await store.get(start.sessionId))?.status, "pending");
});

test("expired session is not verified and is marked expired", async () => {
  const store = new MemoryStore();
  const now = 1_000_000_000_000;
  const start = await startVerification(store, CFG, now); // ttl 300s
  const token = decodeURIComponent(start.waLink).split("VERIFY-")[1];
  const body = metaPayload("15550001111", `VERIFY-${token}`);
  const sig = signHubPayload(body, APP_SECRET);

  // Arrive 10 minutes later.
  const outcome = await processWebhook(
    store,
    CFG,
    { rawBody: body, signatureHeader: sig, appSecret: APP_SECRET },
    now + 10 * 60 * 1000,
  );
  assert.equal(outcome.kind, "ignored");
  assert.equal((await store.get(start.sessionId))?.status, "expired");
});

test("unknown token is ignored", async () => {
  const store = new MemoryStore();
  const body = metaPayload("15550001111", "VERIFY-ZZZZZZZZZZZZ");
  const sig = signHubPayload(body, APP_SECRET);
  const outcome = await processWebhook(
    store,
    CFG,
    { rawBody: body, signatureHeader: sig, appSecret: APP_SECRET },
  );
  assert.equal(outcome.kind, "ignored");
});

test("a token is single-use (second delivery is ignored)", async () => {
  const store = new MemoryStore();
  const now = 1_000_000_000_000;
  const start = await startVerification(store, CFG, now);
  const token = decodeURIComponent(start.waLink).split("VERIFY-")[1];
  const body = metaPayload("15550001111", `VERIFY-${token}`);
  const sig = signHubPayload(body, APP_SECRET);

  const first = await processWebhook(store, CFG, { rawBody: body, signatureHeader: sig, appSecret: APP_SECRET }, now + 1000);
  const second = await processWebhook(store, CFG, { rawBody: body, signatureHeader: sig, appSecret: APP_SECRET }, now + 2000);
  assert.equal(first.kind, "verified");
  assert.equal(second.kind, "ignored");
});

// ---- challenge --------------------------------------------------------------

test("buildChallenge echoes the challenge when the verify token matches", () => {
  const ok = buildChallenge(
    { "hub.mode": "subscribe", "hub.verify_token": "vt", "hub.challenge": "12345" },
    "vt",
  );
  assert.deepEqual(ok, { ok: true, body: "12345" });
});

test("buildChallenge rejects wrong verify token / mode", () => {
  assert.equal(
    buildChallenge({ "hub.mode": "subscribe", "hub.verify_token": "nope", "hub.challenge": "1" }, "vt").ok,
    false,
  );
  assert.equal(
    buildChallenge({ "hub.mode": "unsubscribe", "hub.verify_token": "vt", "hub.challenge": "1" }, "vt").ok,
    false,
  );
});

// ---- privacy ----------------------------------------------------------------

test("maskPhone hides the middle digits", () => {
  const m = maskPhone("+15551234567");
  assert.ok(m.includes("***"));
  assert.ok(m.endsWith("4567"));
  assert.ok(!m.includes("123"));
});
