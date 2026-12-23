// Persistence for optional encrypted user profiles.
//
// Two backends matching store.ts:
//   - MemoryProfileStore: dev + tests (per-process, zero setup).
//   - NeonProfileStore:   production, uses @neondatabase/serverless lazily so
//                         tests never require the dependency to be installed.
//
// The server stores CIPHERTEXT ONLY. It never sees plaintext profile data,
// contacts, room addresses, or the user's decryption key.
import { randomUUID } from "node:crypto";

export interface UserRecord {
  id: string;
  handle: string;
  authHash: string;
  pubkey: string;
  kdfSalt: string;
  createdAt: number; // epoch ms
}

export interface ProfileRecord {
  userId: string;
  ciphertext: string;
  nonce: string;
  version: number;
  updatedAt: number; // epoch ms
}

export interface ProfileStore {
  createUser(input: Omit<UserRecord, "id" | "createdAt">): Promise<UserRecord | null>;
  findUserByHandle(handle: string): Promise<UserRecord | null>;
  getProfile(userId: string): Promise<ProfileRecord | null>;
  /**
   * Stores a profile blob using optimistic concurrency (CAS).
   * - If `expectedVersion === 0`, inserts version 1 (returns null if one already exists).
   * - If `expectedVersion > 0`, updates only if current version === expectedVersion.
   */
  putProfile(
    userId: string,
    ciphertext: string,
    nonce: string,
    expectedVersion: number,
  ): Promise<ProfileRecord | null>;
}

/** Per-process in-memory store for dev and tests. */
export class MemoryProfileStore implements ProfileStore {
  private readonly usersById = new Map<string, UserRecord>();
  private readonly userIdByHandle = new Map<string, string>();
  private readonly profiles = new Map<string, ProfileRecord>();

  async createUser(input: Omit<UserRecord, "id" | "createdAt">): Promise<UserRecord | null> {
    if (this.userIdByHandle.has(input.handle)) return null;
    const user: UserRecord = {
      id: randomUUID(),
      handle: input.handle,
      authHash: input.authHash,
      pubkey: input.pubkey,
      kdfSalt: input.kdfSalt,
      createdAt: Date.now(),
    };
    this.usersById.set(user.id, user);
    this.userIdByHandle.set(user.handle, user.id);
    return { ...user };
  }

  async findUserByHandle(handle: string): Promise<UserRecord | null> {
    const id = this.userIdByHandle.get(handle);
    if (!id) return null;
    const u = this.usersById.get(id);
    return u ? { ...u } : null;
  }

  async getProfile(userId: string): Promise<ProfileRecord | null> {
    const p = this.profiles.get(userId);
    return p ? { ...p } : null;
  }

  async putProfile(
    userId: string,
    ciphertext: string,
    nonce: string,
    expectedVersion: number,
  ): Promise<ProfileRecord | null> {
    const existing = this.profiles.get(userId);
    if (expectedVersion === 0) {
      if (existing) return null;
      const rec: ProfileRecord = { userId, ciphertext, nonce, version: 1, updatedAt: Date.now() };
      this.profiles.set(userId, rec);
      return { ...rec };
    }
    if (!existing || existing.version !== expectedVersion) return null;
    const updated: ProfileRecord = {
      userId,
      ciphertext,
      nonce,
      version: existing.version + 1,
      updatedAt: Date.now(),
    };
    this.profiles.set(userId, updated);
    return { ...updated };
  }
}

/**
 * Neon-backed profile store. Lazily imports `@neondatabase/serverless`.
 * See web/api/schema.sql for the table DDL.
 */
export class NeonProfileStore implements ProfileStore {
  private sqlPromise: Promise<(strings: TemplateStringsArray, ...v: unknown[]) => Promise<Record<string, unknown>[]>> | null = null;
  private readonly connectionString: string;

  constructor(connectionString: string) {
    this.connectionString = connectionString;
  }

  private sql() {
    if (!this.sqlPromise) {
      this.sqlPromise = import("@neondatabase/serverless").then((m) => {
        const neon = (m as unknown as { neon: (cs: string) => unknown }).neon;
        return neon(this.connectionString) as unknown as (
          strings: TemplateStringsArray,
          ...v: unknown[]
        ) => Promise<Record<string, unknown>[]>;
      });
    }
    return this.sqlPromise;
  }

  async createUser(input: Omit<UserRecord, "id" | "createdAt">): Promise<UserRecord | null> {
    const sql = await this.sql();
    const rows = await sql`
      insert into users (handle, auth_hash, pubkey, kdf_salt)
      values (${input.handle}, ${input.authHash}, ${input.pubkey}, ${input.kdfSalt})
      on conflict (handle) do nothing
      returning id, handle, auth_hash, pubkey, kdf_salt, created_at
    `;
    return rows[0] ? rowToUser(rows[0]) : null;
  }

  async findUserByHandle(handle: string): Promise<UserRecord | null> {
    const sql = await this.sql();
    const rows = await sql`
      select id, handle, auth_hash, pubkey, kdf_salt, created_at
      from users where handle = ${handle} limit 1
    `;
    return rows[0] ? rowToUser(rows[0]) : null;
  }

  async getProfile(userId: string): Promise<ProfileRecord | null> {
    const sql = await this.sql();
    const rows = await sql`
      select user_id, ciphertext, nonce, version, updated_at
      from profiles where user_id = ${userId} limit 1
    `;
    return rows[0] ? rowToProfile(rows[0]) : null;
  }

  async putProfile(
    userId: string,
    ciphertext: string,
    nonce: string,
    expectedVersion: number,
  ): Promise<ProfileRecord | null> {
    const sql = await this.sql();
    if (expectedVersion === 0) {
      const rows = await sql`
        insert into profiles (user_id, ciphertext, nonce, version, updated_at)
        values (${userId}, ${ciphertext}, ${nonce}, 1, now())
        on conflict (user_id) do nothing
        returning user_id, ciphertext, nonce, version, updated_at
      `;
      return rows[0] ? rowToProfile(rows[0]) : null;
    }

    const rows = await sql`
      update profiles
      set ciphertext = ${ciphertext},
          nonce = ${nonce},
          version = version + 1,
          updated_at = now()
      where user_id = ${userId} and version = ${expectedVersion}
      returning user_id, ciphertext, nonce, version, updated_at
    `;
    return rows[0] ? rowToProfile(rows[0]) : null;
  }
}

function rowToUser(row: Record<string, unknown>): UserRecord {
  return {
    id: String(row.id),
    handle: String(row.handle),
    authHash: String(row.auth_hash),
    pubkey: String(row.pubkey),
    kdfSalt: String(row.kdf_salt),
    createdAt: new Date(row.created_at as string).getTime(),
  };
}

function rowToProfile(row: Record<string, unknown>): ProfileRecord {
  return {
    userId: String(row.user_id),
    ciphertext: String(row.ciphertext),
    nonce: String(row.nonce),
    version: Number(row.version),
    updatedAt: new Date(row.updated_at as string).getTime(),
  };
}

let sharedProfileMemory: MemoryProfileStore | null = null;

/** Picks a profile store from the environment: Neon when DATABASE_URL is set, else memory. */
export function profileStoreFromEnv(env: Record<string, string | undefined> = process.env): ProfileStore {
  const url = env.DATABASE_URL;
  if (url && url.length > 0) return new NeonProfileStore(url);
  if (env.VERCEL_ENV === "production") {
    throw new Error("DATABASE_URL is required in production (serverless functions do not share memory)");
  }
  if (!sharedProfileMemory) sharedProfileMemory = new MemoryProfileStore();
  return sharedProfileMemory;
}
