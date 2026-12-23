-- Reverse OTP sessions. Run once in Neon (or any Postgres).
-- See docs/phone-verification.md for the full explanation.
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
