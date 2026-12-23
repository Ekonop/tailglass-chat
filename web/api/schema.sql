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

-- 4. Username discovery and direct conversations
alter table users add column if not exists discoverable boolean not null default false;

create table if not exists direct_contacts (
  id           uuid primary key default gen_random_uuid(),
  user_low     uuid not null references users(id) on delete cascade,
  user_high    uuid not null references users(id) on delete cascade,
  requested_by uuid not null,
  status       text not null default 'pending',
  updated_at   timestamptz not null default now(),
  unique (user_low, user_high),
  check (user_low < user_high),
  check (requested_by in (user_low, user_high)),
  check (status in ('pending', 'accepted', 'declined'))
);

create index if not exists direct_contacts_low_page_idx
  on direct_contacts (user_low, id) where status <> 'declined';
create index if not exists direct_contacts_high_page_idx
  on direct_contacts (user_high, id) where status <> 'declined';

alter table direct_contacts enable row level security;

-- Short-lived device leases power online hints only. No message payloads live here.
create table if not exists presence_leases (
  user_id uuid not null references users(id) on delete cascade,
  device_id uuid not null,
  last_seen_at timestamptz not null default now(),
  primary key (user_id, device_id)
);
create index if not exists presence_leases_expiry_idx on presence_leases (last_seen_at);
alter table presence_leases enable row level security;

-- Firebase sign-in links a verified provider UID to a Tailglass user.
alter table users add column if not exists firebase_uid text;
create unique index if not exists users_firebase_uid_idx on users (firebase_uid);
