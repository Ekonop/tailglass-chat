// Fixed-window rate limiter for Vercel Node functions.
//
// Two backends:
//   - MemoryRateLimiter: dev + tests (per-process, zero setup).
//   - NeonRateLimiter:   production, atomic upsert in Postgres/Neon so limits
//                        hold across serverless instances. Lazily imports
//                        `@neondatabase/serverless` to match store.ts.
import { createHash } from "node:crypto";
import { getHeader, type Req } from "./http.ts";

export interface RateLimitResult {
  allowed: boolean;
  remaining: number;
  resetAt: number; // epoch ms
  retryAfterSeconds: number;
}

export interface RateLimiter {
  consume(key: string, limit: number, windowSeconds: number, now?: number): Promise<RateLimitResult>;
}

/** Extracts a normalized client IP for rate-limit bucketing. */
export function clientIp(req: Req): string {
  const fwd = getHeader(req, "x-forwarded-for");
  if (fwd) {
    const first = fwd.split(",")[0]?.trim();
    if (first) return first;
  }
  const real = getHeader(req, "x-real-ip")?.trim();
  if (real) return real;
  return "unknown";
}

/** Hashes a subject and route so raw IPs and account IDs are not stored as bucket keys. */
export function rateLimitKey(route: string, subject: string): string {
  const digest = createHash("sha256").update(`${route}:${subject}`).digest("hex").slice(0, 32);
  return `${route}:${digest}`;
}

interface Bucket {
  count: number;
  resetAt: number;
}

/** Per-process fixed-window rate limiter for dev/tests. */
export class MemoryRateLimiter implements RateLimiter {
  private readonly buckets = new Map<string, Bucket>();

  async consume(
    key: string,
    limit: number,
    windowSeconds: number,
    now: number = Date.now(),
  ): Promise<RateLimitResult> {
    if (this.buckets.size > 1000) {
      for (const [k, b] of this.buckets) {
        if (b.resetAt <= now) this.buckets.delete(k);
      }
    }

    const existing = this.buckets.get(key);
    let bucket: Bucket;
    if (!existing || existing.resetAt <= now) {
      bucket = { count: 1, resetAt: now + windowSeconds * 1000 };
      this.buckets.set(key, bucket);
    } else {
      existing.count += 1;
      bucket = existing;
    }

    const allowed = bucket.count <= limit;
    const remaining = Math.max(0, limit - bucket.count);
    const retryAfterSeconds = allowed ? 0 : Math.max(1, Math.ceil((bucket.resetAt - now) / 1000));
    return { allowed, remaining, resetAt: bucket.resetAt, retryAfterSeconds };
  }
}

/**
 * Neon-backed fixed-window rate limiter.
 * Expected table: `rate_limits (bucket_key text pk, count int, reset_at timestamptz)`.
 */
export class NeonRateLimiter implements RateLimiter {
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

  async consume(
    key: string,
    limit: number,
    windowSeconds: number,
    now: number = Date.now(),
  ): Promise<RateLimitResult> {
    const sql = await this.sql();
    const nowSec = now / 1000;
    const nextResetSec = nowSec + windowSeconds;

    const rows = await sql`
      insert into rate_limits (bucket_key, count, reset_at)
      values (${key}, 1, to_timestamp(${nextResetSec}))
      on conflict (bucket_key) do update set
        count = case
          when rate_limits.reset_at <= to_timestamp(${nowSec}) then 1
          else rate_limits.count + 1
        end,
        reset_at = case
          when rate_limits.reset_at <= to_timestamp(${nowSec}) then to_timestamp(${nextResetSec})
          else rate_limits.reset_at
        end
      returning count, reset_at
    `;

    const row = rows[0];
    const count = Number(row?.count ?? 1);
    const resetAt = row?.reset_at ? new Date(row.reset_at as string).getTime() : nextResetSec * 1000;
    const allowed = count <= limit;
    const remaining = Math.max(0, limit - count);
    const retryAfterSeconds = allowed ? 0 : Math.max(1, Math.ceil((resetAt - now) / 1000));
    return { allowed, remaining, resetAt, retryAfterSeconds };
  }
}

let sharedLimiter: MemoryRateLimiter | null = null;

/** Picks a rate limiter from the environment: Neon when DATABASE_URL is set, else memory. */
export function rateLimiterFromEnv(env: Record<string, string | undefined> = process.env): RateLimiter {
  const url = env.DATABASE_URL;
  if (url && url.length > 0) return new NeonRateLimiter(url);
  if (env.VERCEL_ENV === "production") {
    throw new Error("DATABASE_URL is required in production (serverless functions do not share memory)");
  }
  if (!sharedLimiter) sharedLimiter = new MemoryRateLimiter();
  return sharedLimiter;
}

/** Reads a positive integer env var with a fallback. */
export function envInt(
  env: Record<string, string | undefined>,
  name: string,
  fallback: number,
  max: number,
): number {
  const raw = env[name];
  if (!raw) return fallback;
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return fallback;
  return Math.min(Math.floor(n), max);
}
