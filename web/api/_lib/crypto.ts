// Cryptography helpers for Reverse OTP.
//
// - Tokens are 128 bits from a CSPRNG, encoded base32 (Crockford-ish, uppercase,
//   no padding-friendly chars) so they read cleanly inside a WhatsApp message.
// - We never store the token itself: only an HMAC-SHA256 hash keyed by a server
//   secret. A database leak therefore does not reveal any live token.
// - Meta signs each webhook with X-Hub-Signature-256 = "sha256=" + HMAC-SHA256(
//   app_secret, rawBody). We verify it in constant time.
import { createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";

// Crockford base32 alphabet: no I, L, O, U to avoid 0/O and 1/I confusion.
const ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** Generates a 128-bit random token as 26 base32 characters. */
export function generateToken(bytes = 16): string {
  const buf = randomBytes(bytes);
  let out = "";
  let bits = 0;
  let value = 0;
  for (const byte of buf) {
    value = (value << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      out += ALPHABET[(value >>> bits) & 31];
    }
  }
  if (bits > 0) out += ALPHABET[(value << (5 - bits)) & 31];
  return out;
}

/** HMAC-SHA256(token, secret) as lowercase hex. Only this is persisted. */
export function hashToken(token: string, secret: string): string {
  return createHmac("sha256", secret).update(`tg-verify:${token}`).digest("hex");
}

/** SHA-256 of a token, hex. Used only for fake/placeholder tokens. */
export function sha256Hex(input: string): string {
  return createHash("sha256").update(input).digest("hex");
}

/**
 * Verifies Meta's `X-Hub-Signature-256` header.
 * The header looks like `sha256=<hex>`. Returns false on any mismatch.
 */
export function verifyHubSignature(
  rawBody: string | Buffer,
  headerValue: string | undefined,
  appSecret: string,
): boolean {
  if (!headerValue || !appSecret) return false;
  const expectedPrefix = "sha256=";
  if (!headerValue.startsWith(expectedPrefix)) return false;
  const provided = Buffer.from(headerValue.slice(expectedPrefix.length), "hex");
  const expected = createHmac("sha256", appSecret)
    .update(typeof rawBody === "string" ? Buffer.from(rawBody, "utf8") : rawBody)
    .digest();
  if (provided.length !== expected.length) return false;
  return timingSafeEqual(provided, expected);
}

/** Builds the signature header value for a body (tests + local tooling). */
export function signHubPayload(rawBody: string | Buffer, appSecret: string): string {
  const digest = createHmac("sha256", appSecret)
    .update(typeof rawBody === "string" ? Buffer.from(rawBody, "utf8") : rawBody)
    .digest("hex");
  return `sha256=${digest}`;
}

/** Masks a phone number for logs: +15551234567 -> +1555***4567. */
export function maskPhone(phone: string): string {
  const digits = phone.replace(/[^\d+]/g, "");
  if (digits.length <= 6) return "***";
  const head = digits.slice(0, Math.min(5, digits.length - 4));
  const tail = digits.slice(-4);
  return `${head}***${tail}`;
}
