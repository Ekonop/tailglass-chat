// Pure, framework-agnostic logic for optional encrypted profiles + login.
// The Vercel handlers are thin wrappers around these functions.
import { createHmac } from "node:crypto";
import { hashVerifier, verifyVerifier } from "./auth.ts";
import { signJwt } from "./jwt.ts";
import type { ProfileRecord, ProfileStore } from "./profile-store.ts";

const HANDLE_RE = /^[a-z0-9][a-z0-9._-]{1,30}[a-z0-9]$/;
const MAX_CIPHERTEXT_LEN = 64 * 1024; // 64 KB encoded (typical profile < 32 KB)
const MAX_NONCE_LEN = 64;
const MAX_KEY_LEN = 256;
const MIN_AUTH_LEN = 16;
const MAX_AUTH_LEN = 512;

export interface ProfileConfig {
  jwtSecret: string;
  jwtTtlSeconds: number;
}

export function profileConfigFromEnv(env: Record<string, string | undefined> = process.env): ProfileConfig {
  const ttl = Number(env.JWT_TTL_SECONDS ?? "3600");
  return {
    jwtSecret: env.JWT_SECRET ?? "",
    jwtTtlSeconds: Number.isFinite(ttl) && ttl > 0 ? Math.min(Math.floor(ttl), 86400) : 3600,
  };
}

export function normalizeHandle(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const h = raw.trim().toLowerCase();
  return HANDLE_RE.test(h) ? h : null;
}

/** Deterministic 16-byte fake salt for unknown handles (prevents enumeration). */
export function fakeSaltForHandle(handle: string, secret: string): string {
  return createHmac("sha256", secret).update(`tg-fake-salt:${handle}`).digest().subarray(0, 16).toString("base64");
}

export type SaltResult =
  | { ok: true; handle: string; kdf_salt: string }
  | { ok: false; status: 400; error: string };

export async function getSaltForHandle(
  store: ProfileStore,
  cfg: ProfileConfig,
  rawHandle: unknown,
): Promise<SaltResult> {
  const handle = normalizeHandle(rawHandle);
  if (!handle) return { ok: false, status: 400, error: "invalid_handle" };
  const user = await store.findUserByHandle(handle);
  return {
    ok: true,
    handle,
    kdf_salt: user ? user.kdfSalt : fakeSaltForHandle(handle, cfg.jwtSecret),
  };
}

export type RegisterResult =
  | { ok: true; userId: string; handle: string; token: string; expiresIn: number }
  | { ok: false; status: 400 | 409; error: string };

export async function registerUser(
  store: ProfileStore,
  cfg: ProfileConfig,
  body: Record<string, unknown>,
  nowMs: number = Date.now(),
): Promise<RegisterResult> {
  const handle = normalizeHandle(body.handle);
  if (!handle) return { ok: false, status: 400, error: "invalid_handle" };

  const authHashInput = body.auth_hash;
  if (typeof authHashInput !== "string" || authHashInput.length < MIN_AUTH_LEN || authHashInput.length > MAX_AUTH_LEN) {
    return { ok: false, status: 400, error: "invalid_auth_hash" };
  }

  const pubkey = body.pubkey;
  if (typeof pubkey !== "string" || pubkey.length === 0 || pubkey.length > MAX_KEY_LEN) {
    return { ok: false, status: 400, error: "invalid_pubkey" };
  }

  const kdfSalt = body.kdf_salt;
  if (typeof kdfSalt !== "string" || kdfSalt.length === 0 || kdfSalt.length > MAX_KEY_LEN) {
    return { ok: false, status: 400, error: "invalid_kdf_salt" };
  }

  const authHash = await hashVerifier(authHashInput);
  const created = await store.createUser({ handle, authHash, pubkey, kdfSalt });
  if (!created) return { ok: false, status: 409, error: "handle_taken" };

  const token = signJwt({ sub: created.id, handle: created.handle }, cfg.jwtSecret, cfg.jwtTtlSeconds, nowMs);
  return { ok: true, userId: created.id, handle: created.handle, token, expiresIn: cfg.jwtTtlSeconds };
}

export type LoginResult =
  | {
      ok: true;
      userId: string;
      handle: string;
      kdf_salt: string;
      pubkey: string;
      token: string;
      expiresIn: number;
    }
  | { ok: false; status: 400 | 401; error: string };

export async function loginUser(
  store: ProfileStore,
  cfg: ProfileConfig,
  body: Record<string, unknown>,
  nowMs: number = Date.now(),
): Promise<LoginResult> {
  const handle = normalizeHandle(body.handle);
  if (!handle) return { ok: false, status: 400, error: "invalid_handle" };

  const authHashInput = body.auth_hash;
  if (typeof authHashInput !== "string" || authHashInput.length < MIN_AUTH_LEN || authHashInput.length > MAX_AUTH_LEN) {
    return { ok: false, status: 400, error: "invalid_auth_hash" };
  }

  const user = await store.findUserByHandle(handle);
  if (!user) return { ok: false, status: 401, error: "invalid_credentials" };

  const ok = await verifyVerifier(authHashInput, user.authHash);
  if (!ok) return { ok: false, status: 401, error: "invalid_credentials" };

  const token = signJwt({ sub: user.id, handle: user.handle }, cfg.jwtSecret, cfg.jwtTtlSeconds, nowMs);
  return {
    ok: true,
    userId: user.id,
    handle: user.handle,
    kdf_salt: user.kdfSalt,
    pubkey: user.pubkey,
    token,
    expiresIn: cfg.jwtTtlSeconds,
  };
}

export type PutProfileResult =
  | { ok: true; profile: { ciphertext: string; nonce: string; version: number; updatedAt: string } }
  | { ok: false; status: 400 | 409; error: string };

export async function saveProfile(
  store: ProfileStore,
  userId: string,
  body: Record<string, unknown>,
): Promise<PutProfileResult> {
  const ciphertext = body.ciphertext;
  if (typeof ciphertext !== "string" || ciphertext.length === 0 || ciphertext.length > MAX_CIPHERTEXT_LEN) {
    return { ok: false, status: 400, error: "invalid_ciphertext" };
  }

  const nonce = body.nonce;
  if (typeof nonce !== "string" || nonce.length === 0 || nonce.length > MAX_NONCE_LEN) {
    return { ok: false, status: 400, error: "invalid_nonce" };
  }

  const version = body.version ?? 0;
  if (typeof version !== "number" || !Number.isInteger(version) || version < 0) {
    return { ok: false, status: 400, error: "invalid_version" };
  }

  const saved: ProfileRecord | null = await store.putProfile(userId, ciphertext, nonce, version);
  if (!saved) return { ok: false, status: 409, error: "conflict" };

  return {
    ok: true,
    profile: {
      ciphertext: saved.ciphertext,
      nonce: saved.nonce,
      version: saved.version,
      updatedAt: new Date(saved.updatedAt).toISOString(),
    },
  };
}
