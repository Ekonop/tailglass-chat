// Tests for the browser WebCrypto profile helper (web/src/profile.js).
import { test } from "node:test";
import assert from "node:assert/strict";
import { decryptProfile, deriveKeys, encryptProfile, generateSalt } from "../../src/profile.js";

test("profile client: generateSalt produces unique 16-byte base64 salts", () => {
  const s1 = generateSalt();
  const s2 = generateSalt();
  assert.notEqual(s1, s2);
  assert.equal(Buffer.from(s1, "base64").length, 16);
});

test("profile client: deriveKeys is deterministic and separates auth/profile keys", async () => {
  const salt = generateSalt();
  const a = await deriveKeys("correct horse battery staple", salt);
  const b = await deriveKeys("correct horse battery staple", salt);
  const c = await deriveKeys("different password", salt);

  assert.equal(a.authHash, b.authHash);
  assert.notEqual(a.authHash, c.authHash);
  assert.ok(a.authHash.length >= 32);
});

test("profile client: AES-256-GCM encrypt/decrypt round-trip and wrong-key reject", async () => {
  const salt = generateSalt();
  const { profileKey } = await deriveKeys("my-strong-password", salt);
  const { profileKey: wrongKey } = await deriveKeys("wrong-password", salt);

  const payload = { displayName: "Alice", contacts: ["tc_demo_1"], settings: { dark: true } };
  const { ciphertext, nonce } = await encryptProfile(payload, profileKey);

  assert.equal(Buffer.from(nonce, "base64").length, 12);
  assert.ok(!ciphertext.includes("Alice"));

  const decoded = await decryptProfile(ciphertext, nonce, profileKey);
  assert.deepEqual(decoded, payload);

  await assert.rejects(() => decryptProfile(ciphertext, nonce, wrongKey));
});
