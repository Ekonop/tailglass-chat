-- Reverse OTP sessions, rate limits, and optional encrypted profiles.
-- Run once in Neon (or any Postgres).
-- See docs/phone-verification.md and docs/deployment.md for full details.

-- 1. Reverse OTP sessions
create table if not exists verify_sessions (
  session_id  text primary key,
  token_hash  text not null,
  status      text not null default 'pending',   -- pending | verified | expired
  created_at  timestamptz not null default now(),
  expires_at  timestamptz not null,
  phone       text
);
create index if not exists verify_sessions_token_hash_idx
  on verify_sessions (token_hash);

-- 2. Fixed-window rate limits (shared across serverless instances)
create table if not exists rate_limits (
  bucket_key  text primary key,
  count       int not null default 0,
  reset_at    timestamptz not null
);
create index if not exists rate_limits_reset_at_idx
  on rate_limits (reset_at);

-- 3. Optional encrypted profiles (ciphertext only; server never sees plaintext)
create table if not exists users (
  id           uuid primary key default gen_random_uuid(),
  handle       text unique not null,              -- chosen username (lowercased)
  auth_hash    text not null,                     -- server-side scrypt hash of client verifier
  pubkey       text not null,                     -- base64/hex identity public key
  kdf_salt     text not null,                     -- base64/hex salt for client-side KDF
  created_at   timestamptz not null default now()
);

create table if not exists profiles (
  user_id      uuid primary key references users(id) on delete cascade,
  ciphertext   text not null,                     -- base64 AES-256-GCM ciphertext
  nonce        text not null,                     -- base64 12-byte GCM nonce
  version      int  not null default 1,           -- optimistic concurrency (CAS)
  updated_at   timestamptz not null default now()
);

create table if not exists devices (
  id           uuid primary key default gen_random_uuid(),
  user_id      uuid not null references users(id) on delete cascade,
  label        text,
  last_seen_at timestamptz not null default now()
);

alter table users    enable row level security;
alter table profiles enable row level security;
alter table devices  enable row level security;
