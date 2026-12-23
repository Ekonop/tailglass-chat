// Client-side encrypted profile helper (WebCrypto, zero dependencies).
//
// Key hierarchy (everything happens locally in the browser):
//   password + kdf_salt ──PBKDF2-SHA256──► master_key (256 bits)
//   master_key ──HKDF("tailglass-auth-v1")────► auth_hash   (sent to server)
//   master_key ──HKDF("tailglass-profile-v1")─► profile_key (AES-256-GCM, NEVER leaves device)
//
// The server stores only a scrypt hash of `auth_hash`, the public key,
// `kdf_salt`, and the AES-256-GCM ciphertext + 12-byte nonce.

const PBKDF2_ITERATIONS = 100_000;
const ENC = new TextEncoder();
const DEC = new TextDecoder();

function bytesToB64(bytes) {
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

function b64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function subtle() {
  if (!globalThis.crypto || !globalThis.crypto.subtle) {
    throw new Error("WebCrypto subtle API is unavailable in this context");
  }
  return globalThis.crypto.subtle;
}

/** Generates a random 16-byte KDF salt (base64). */
export function generateSalt() {
  const salt = new Uint8Array(16);
  globalThis.crypto.getRandomValues(salt);
  return bytesToB64(salt);
}

/**
 * Derives separate `authHash` (safe to send to server) and `profileKey`
 * (AES-256-GCM CryptoKey that never leaves the device).
 *
 * @param {string} password
 * @param {string} saltB64
 * @returns {Promise<{ authHash: string, profileKey: CryptoKey }>}
 */
export async function deriveKeys(password, saltB64) {
  const cryptoSubtle = subtle();
  const baseKey = await cryptoSubtle.importKey(
    "raw",
    ENC.encode(password),
    "PBKDF2",
    false,
    ["deriveBits"],
  );
  const masterBits = await cryptoSubtle.deriveBits(
    {
      name: "PBKDF2",
      salt: b64ToBytes(saltB64),
      iterations: PBKDF2_ITERATIONS,
      hash: "SHA-256",
    },
    baseKey,
    256,
  );
  const hkdfKey = await cryptoSubtle.importKey("raw", masterBits, "HKDF", false, [
    "deriveBits",
    "deriveKey",
  ]);
  const zeroSalt = new Uint8Array(32);

  const authBits = await cryptoSubtle.deriveBits(
    {
      name: "HKDF",
      hash: "SHA-256",
      salt: zeroSalt,
      info: ENC.encode("tailglass-auth-v1"),
    },
    hkdfKey,
    256,
  );
  const profileKey = await cryptoSubtle.deriveKey(
    {
      name: "HKDF",
      hash: "SHA-256",
      salt: zeroSalt,
      info: ENC.encode("tailglass-profile-v1"),
    },
    hkdfKey,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );

  return {
    authHash: bytesToB64(new Uint8Array(authBits)),
    profileKey,
  };
}

/**
 * Encrypts a JSON-serializable profile object with AES-256-GCM.
 *
 * @param {unknown} data
 * @param {CryptoKey} profileKey
 * @returns {Promise<{ ciphertext: string, nonce: string }>}
 */
export async function encryptProfile(data, profileKey) {
  const nonce = new Uint8Array(12);
  globalThis.crypto.getRandomValues(nonce);
  const plaintext = ENC.encode(JSON.stringify(data));
  const ct = await subtle().encrypt({ name: "AES-GCM", iv: nonce }, profileKey, plaintext);
  return {
    ciphertext: bytesToB64(new Uint8Array(ct)),
    nonce: bytesToB64(nonce),
  };
}

/**
 * Decrypts a profile blob returned by `GET /api/profile`.
 *
 * @param {string} ciphertextB64
 * @param {string} nonceB64
 * @param {CryptoKey} profileKey
 * @returns {Promise<any>}
 */
export async function decryptProfile(ciphertextB64, nonceB64, profileKey) {
  const pt = await subtle().decrypt(
    { name: "AES-GCM", iv: b64ToBytes(nonceB64) },
    profileKey,
    b64ToBytes(ciphertextB64),
  );
  return JSON.parse(DEC.decode(pt));
}

/**
 * Thin API client for `/api/register`, `/api/login`, and `/api/profile`.
 */
export class ProfileClient {
  /** @param {string} [base] */
  constructor(base = "") {
    this.base = base;
    this.token = null;
    this.profileKey = null;
    this.handle = null;
    this.userId = null;
  }

  /**
   * Registers a new account and holds the derived profile key in memory.
   * @param {string} handle
   * @param {string} password
   * @param {string} pubkey
   */
  async register(handle, password, pubkey) {
    const kdf_salt = generateSalt();
    const { authHash, profileKey } = await deriveKeys(password, kdf_salt);
    const res = await fetch(`${this.base}/api/register`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ handle, auth_hash: authHash, pubkey, kdf_salt }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `register failed (${res.status})`);
    this.token = data.token;
    this.userId = data.userId;
    this.handle = data.handle;
    this.profileKey = profileKey;
    return data;
  }

  /**
   * Fetches the user's KDF salt from `/api/salt?handle=...` so sign-in works
   * on a brand-new device with just handle + password.
   *
   * @param {string} handle
   * @returns {Promise<string>}
   */
  async fetchSalt(handle) {
    const res = await fetch(`${this.base}/api/salt?handle=${encodeURIComponent(handle)}`, {
      cache: "no-store",
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || !data.kdf_salt) {
      throw new Error(data.error || `salt lookup failed (${res.status})`);
    }
    return data.kdf_salt;
  }

  /**
   * Logs in using handle + password. If `kdfSalt` is omitted, fetches it from
   * `/api/salt` automatically (server returns a fake deterministic salt for
   * unknown handles to prevent enumeration).
   *
   * @param {string} handle
   * @param {string} password
   * @param {string} [kdfSalt]
   */
  async login(handle, password, kdfSalt) {
    const salt = kdfSalt || (await this.fetchSalt(handle));
    const { authHash, profileKey } = await deriveKeys(password, salt);
    const res = await fetch(`${this.base}/api/login`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ handle, auth_hash: authHash }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `login failed (${res.status})`);
    this.token = data.token;
    this.userId = data.userId;
    this.handle = data.handle;
    this.profileKey = profileKey;
    return data;
  }

  async signInWithProvider(idToken, handle) {
    const res = await fetch(`${this.base}/api/oauth`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${idToken}`,
      },
      body: JSON.stringify({ handle }),
      signal: AbortSignal.timeout(15000),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || "oauth_failed");
    this.token = data.token;
    this.userId = data.userId;
    this.handle = data.handle;
    this.profileKey = null;
    return data;
  }

  /** Loads and decrypts the current user's profile (or null if none yet). */
  async getProfile() {
    if (!this.token || !this.profileKey) throw new Error("not logged in");
    const res = await fetch(`${this.base}/api/profile`, {
      headers: { authorization: `Bearer ${this.token}` },
      cache: "no-store",
    });
    if (!res.ok) {
      const err = await res.json().catch(() => ({}));
      throw new Error(err.error || `getProfile failed (${res.status})`);
    }
    const row = await res.json();
    if (!row) return null;
    const data = await decryptProfile(row.ciphertext, row.nonce, this.profileKey);
    return { data, version: row.version, updatedAt: row.updatedAt };
  }

  /**
   * Encrypts and uploads the profile using optimistic concurrency (CAS).
   * Pass `version = 0` when creating the first profile version.
   *
   * @param {unknown} data
   * @param {number} version
   */
  async saveProfile(data, version = 0) {
    if (!this.token || !this.profileKey) throw new Error("not logged in");
    const { ciphertext, nonce } = await encryptProfile(data, this.profileKey);
    const res = await fetch(`${this.base}/api/profile`, {
      method: "PUT",
      headers: {
        authorization: `Bearer ${this.token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ ciphertext, nonce, version }),
    });
    const out = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(out.error || `saveProfile failed (${res.status})`);
    return out;
  }

  logout() {
    this.token = null;
    this.profileKey = null;
    this.handle = null;
    this.userId = null;
  }
}
