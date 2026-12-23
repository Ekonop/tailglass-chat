// Minimal HS256 JWT sign & verify using node:crypto (no external dependencies).
//
// Tokens are short-lived bearer credentials proving authentication to the
// profile API (they never carry decryption keys or plaintext profile data).
import { createHmac, timingSafeEqual } from "node:crypto";

export interface JwtClaims {
  sub: string; // user id (uuid)
  handle: string;
  iat: number; // epoch seconds
  exp: number; // epoch seconds
}

function b64urlEncode(input: Buffer | string): string {
  return Buffer.from(input).toString("base64url");
}

function b64urlDecode(input: string): Buffer {
  return Buffer.from(input, "base64url");
}

/** Signs claims as an HS256 JWT. */
export function signJwt(
  payload: { sub: string; handle: string },
  secret: string,
  ttlSeconds = 3600,
  nowMs: number = Date.now(),
): string {
  if (!secret) throw new Error("JWT_SECRET is not configured");
  const iat = Math.floor(nowMs / 1000);
  const claims: JwtClaims = {
    sub: payload.sub,
    handle: payload.handle,
    iat,
    exp: iat + ttlSeconds,
  };
  const header = b64urlEncode(JSON.stringify({ alg: "HS256", typ: "JWT" }));
  const body = b64urlEncode(JSON.stringify(claims));
  const data = `${header}.${body}`;
  const sig = createHmac("sha256", secret).update(data).digest("base64url");
  return `${data}.${sig}`;
}

/** Verifies an HS256 JWT in constant time and checks expiration. */
export function verifyJwt(
  token: string | undefined,
  secret: string,
  nowMs: number = Date.now(),
): JwtClaims | null {
  if (!token || !secret) return null;
  const parts = token.split(".");
  if (parts.length !== 3) return null;
  const [headerB64, bodyB64, sigB64] = parts;
  if (!headerB64 || !bodyB64 || !sigB64) return null;

  let header: { alg?: unknown; typ?: unknown };
  try {
    header = JSON.parse(b64urlDecode(headerB64).toString("utf8")) as { alg?: unknown; typ?: unknown };
  } catch {
    return null;
  }
  if (!header || header.alg !== "HS256") return null;

  const data = `${headerB64}.${bodyB64}`;
  const expected = createHmac("sha256", secret).update(data).digest();
  let provided: Buffer;
  try {
    provided = b64urlDecode(sigB64);
  } catch {
    return null;
  }
  if (provided.length !== expected.length) return null;
  if (!timingSafeEqual(provided, expected)) return null;

  let claims: Partial<JwtClaims>;
  try {
    claims = JSON.parse(b64urlDecode(bodyB64).toString("utf8")) as Partial<JwtClaims>;
  } catch {
    return null;
  }
  if (
    !claims ||
    typeof claims.sub !== "string" ||
    typeof claims.handle !== "string" ||
    typeof claims.iat !== "number" ||
    typeof claims.exp !== "number"
  ) {
    return null;
  }

  const nowSec = Math.floor(nowMs / 1000);
  if (claims.exp <= nowSec) return null;

  return claims as JwtClaims;
}

/** Extracts a bearer token from an Authorization header value. */
export function extractBearerToken(headerValue: string | undefined): string | null {
  if (!headerValue) return null;
  const m = /^Bearer\s+(\S+)$/i.exec(headerValue.trim());
  return m ? m[1] : null;
}
