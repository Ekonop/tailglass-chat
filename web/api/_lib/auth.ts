// Server-side verifier hashing using Node's built-in scrypt (zero deps).
//
// The client derives its encryption key locally (Argon2id/PBKDF2 + kdf_salt)
// and sends a separate auth verifier. We never store the verifier in plaintext;
// we store `scrypt$<N>$<r>$<p>$<salt_b64url>$<derived_b64url>` and compare in
// constant time.
import { randomBytes, scrypt as scryptCb, timingSafeEqual } from "node:crypto";

const SCRYPT_N = 16384; // 2^14, fast enough for Vercel Hobby (<100ms), memory-hard
const SCRYPT_R = 8;
const SCRYPT_P = 1;
const KEY_LEN = 32;

function scryptAsync(
  password: string,
  salt: Buffer,
  keyLen: number,
  options: { N: number; r: number; p: number },
): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    scryptCb(password, salt, keyLen, options, (err, derived) => {
      if (err) reject(err);
      else resolve(derived);
    });
  });
}

/** Hashes a client auth verifier into a portable scrypt string. */
export async function hashVerifier(verifier: string): Promise<string> {
  const salt = randomBytes(16);
  const derived = await scryptAsync(verifier, salt, KEY_LEN, {
    N: SCRYPT_N,
    r: SCRYPT_R,
    p: SCRYPT_P,
  });
  return `scrypt$${SCRYPT_N}$${SCRYPT_R}$${SCRYPT_P}$${salt.toString("base64url")}$${derived.toString("base64url")}`;
}

/** Verifies a client auth verifier against a stored scrypt string (constant-time). */
export async function verifyVerifier(verifier: string, stored: string): Promise<boolean> {
  const parts = stored.split("$");
  if (parts.length !== 6 || parts[0] !== "scrypt") return false;
  const N = Number(parts[1]);
  const r = Number(parts[2]);
  const p = Number(parts[3]);
  if (!Number.isInteger(N) || !Number.isInteger(r) || !Number.isInteger(p)) return false;
  if (N < 1024 || N > 1 << 20 || r < 1 || r > 64 || p < 1 || p > 16) return false;

  const salt = Buffer.from(parts[4], "base64url");
  const expected = Buffer.from(parts[5], "base64url");
  if (salt.length === 0 || expected.length === 0) return false;

  let derived: Buffer;
  try {
    derived = await scryptAsync(verifier, salt, expected.length, { N, r, p });
  } catch {
    return false;
  }
  if (derived.length !== expected.length) return false;
  return timingSafeEqual(derived, expected);
}
