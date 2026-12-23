// Persistence for verification sessions.
//
// Sessions are short-lived (default 5 minutes) and store only the HMAC hash of
// the token plus the WhatsApp sending number. Two backends:
//   - MemoryStore: dev + tests (per-process, no setup).
//   - NeonStore:   production, uses @neondatabase/serverless lazily so tests and
//                  local dev never require the dependency to be installed.
//
// To make this work on Vercel's serverless runtime across instances, point the
// store at a shared table (see docs/phone-verification.md for the DDL). The
// in-memory store is single-instance only.

export type VerifyStatus = "pending" | "verified" | "expired";

export interface VerifySession {
  sessionId: string;
  tokenHash: string;
  status: VerifyStatus;
  createdAt: number; // epoch ms
  expiresAt: number; // epoch ms
  /** E.164 digits of the sender once verified. */
  phone?: string;
}

export interface VerifyStore {
  /** Inserts a new pending session. */
  create(session: VerifySession): Promise<void>;
  /** Returns the session by id, or null. Does not check expiry. */
  get(sessionId: string): Promise<VerifySession | null>;
  /** Returns verified sessions whose token hash + phone match (webhook lookup). */
  findByTokenHash(tokenHash: string): Promise<VerifySession | null>;
  /** Marks a session verified by id (idempotent). */
  markVerified(sessionId: string, phone: string): Promise<void>;
  /** Marks a session expired (idempotent). */
  markExpired(sessionId: string): Promise<void>;
}

/** Per-process in-memory store. Fine for dev and single-instance deploys. */
export class MemoryStore implements VerifyStore {
  private readonly sessions = new Map<string, VerifySession>();
  private readonly byHash = new Map<string, string>(); // tokenHash -> sessionId

  async create(s: VerifySession): Promise<void> {
    this.sessions.set(s.sessionId, { ...s });
    this.byHash.set(s.tokenHash, s.sessionId);
  }
  async get(sessionId: string): Promise<VerifySession | null> {
    const s = this.sessions.get(sessionId);
    return s ? { ...s } : null;
  }
  async findByTokenHash(tokenHash: string): Promise<VerifySession | null> {
    const id = this.byHash.get(tokenHash);
    if (!id) return null;
    const s = this.sessions.get(id);
    return s ? { ...s } : null;
  }
  async markVerified(sessionId: string, phone: string): Promise<void> {
    const s = this.sessions.get(sessionId);
    if (s) {
      s.status = "verified";
      s.phone = phone;
    }
  }
  async markExpired(sessionId: string): Promise<void> {
    const s = this.sessions.get(sessionId);
    if (s && s.status === "pending") s.status = "expired";
  }
}

/**
 * Neon-backed store. Lazily imports `@neondatabase/serverless` so the rest of
 * the code (and the test suite) never depends on it being installed.
 *
 * Expected table (see docs/phone-verification.md):
 *   create table verify_sessions (
 *     session_id  text primary key,
 *     token_hash  text not null,
 *     status      text not null default 'pending',
 *     created_at  timestamptz not null default now(),
 *     expires_at  timestamptz not null,
 *     phone       text
 *   );
 *   create index on verify_sessions (token_hash);
 */
export class NeonStore implements VerifyStore {
  private sqlPromise: Promise<(strings: TemplateStringsArray, ...v: unknown[]) => Promise<Record<string, unknown>[]>> | null = null;
  private readonly connectionString: string;

  constructor(connectionString: string) {
    this.connectionString = connectionString;
  }

  private sql() {
    if (!this.sqlPromise) {
      // Dynamic import keeps this optional at module-load time.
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

  async create(s: VerifySession): Promise<void> {
    const sql = await this.sql();
    await sql`insert into verify_sessions (session_id, token_hash, status, created_at, expires_at)
              values (${s.sessionId}, ${s.tokenHash}, ${s.status},
                      to_timestamp(${s.createdAt / 1000}), to_timestamp(${s.expiresAt / 1000}))`;
  }

  async get(sessionId: string): Promise<VerifySession | null> {
    const sql = await this.sql();
    const rows = await sql`select * from verify_sessions where session_id = ${sessionId} limit 1`;
    return rows[0] ? rowToSession(rows[0]) : null;
  }

  async findByTokenHash(tokenHash: string): Promise<VerifySession | null> {
    const sql = await this.sql();
    const rows = await sql`select * from verify_sessions
                           where token_hash = ${tokenHash} and status = 'pending'
                           order by created_at desc limit 1`;
    return rows[0] ? rowToSession(rows[0]) : null;
  }

  async markVerified(sessionId: string, phone: string): Promise<void> {
    const sql = await this.sql();
    await sql`update verify_sessions set status = 'verified', phone = ${phone}
              where session_id = ${sessionId} and status = 'pending'`;
  }

  async markExpired(sessionId: string): Promise<void> {
    const sql = await this.sql();
    await sql`update verify_sessions set status = 'expired'
              where session_id = ${sessionId} and status = 'pending'`;
  }
}

function rowToSession(row: Record<string, unknown>): VerifySession {
  return {
    sessionId: String(row.session_id),
    tokenHash: String(row.token_hash),
    status: String(row.status) as VerifyStatus,
    createdAt: new Date(row.created_at as string).getTime(),
    expiresAt: new Date(row.expires_at as string).getTime(),
    phone: row.phone == null ? undefined : String(row.phone),
  };
}

// A single in-memory store per process, so the dev/single-instance handlers
// share state across requests. (Neon is the shared source of truth in prod.)
let sharedMemory: MemoryStore | null = null;

/** Picks a store from the environment: Neon when DATABASE_URL is set, else memory. */
export function storeFromEnv(env: Record<string, string | undefined> = process.env): VerifyStore {
  const url = env.DATABASE_URL;
  if (url && url.length > 0) return new NeonStore(url);
  if (env.VERCEL_ENV === "production") {
    throw new Error("DATABASE_URL is required in production (serverless functions do not share memory)");
  }
  if (!sharedMemory) sharedMemory = new MemoryStore();
  return sharedMemory;
}
