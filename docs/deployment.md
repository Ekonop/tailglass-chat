# Deployment & optional encrypted profiles

Two independent concerns:

1. **Hosting the web client** — static files on Vercel. No backend, no secrets.
2. **Optional encrypted profiles (opt-in)** — a small serverless API + Neon
   Postgres for cross-device identity, contacts, and settings *without* ever
   storing plaintext or message content.

The chat itself works fully without #2. Profiles are an additive convenience.

---

## 1. Deploy the web client to Vercel (static)

The browser build produces a self-contained `web/dist/`: `index.html`, a hashed
JS bundle, the gzipped wasm, `derpmap.json`, and the icon. It talks to Tailcat
DERP relays directly over WebSocket — Vercel only serves bytes.

### One-time

```bash
# from the repo root
npm i -g vercel            # or: ~/.local/bin already has it
cd web
vercel login               # opens the browser once
vercel link                # create/attach a Vercel project (accept defaults)
```

`web/vercel.json` already pins the build:

```jsonc
{
  "buildCommand": "npm run build",   // wasm + wasm-bindgen + vite
  "outputDirectory": "dist",
  "headers": [ /* content-type for .wasm, COOP/COEP for threads */ ]
}
```

> **Build environment:** Vercel's build image needs the Rust wasm toolchain. Set
> them in the project (Settings → General → Build & Development Settings) or as
> env vars, and add a tiny `vercel-build` step:

```bash
# Vercel runs this instead of the default install for this project:
#   Install Command:  npm install && rustup target add wasm32-unknown-unknown \
#                       && cargo install wasm-bindgen-cli --version 0.2.130
#   Build Command:    npm run build
```

Simpler and faster: build locally and deploy only the static output:

```bash
cd web
npm run build
vercel deploy --prebuilt --prod   # uploads dist/ directly, no Rust on Vercel
```

### Deploy

```bash
vercel            # preview deploy, prints a *.vercel.app URL
vercel --prod     # production
```

### Custom domain

```bash
vercel domains add chat.example.com
# then add the DNS record Vercel shows; TLS is automatic.
```

### Verifying a preview

Preview deployments may be protected. To let automation (or curl) reach them,
create **Settings → Deployment Protection → Protection Bypass for Automation**
and pass the secret:

```bash
curl -H "x-vercel-protection-bypass: $SECRET" https://<preview>.vercel.app
```

Or set Vercel Authentication to **Only Production Deployments**.

### What Vercel sees

Only `GET /index.html`, `/assets/*.js|css|wasm`, `/derpmap.json`. Room addresses
live in the URL **fragment** (`#invite=…`), which browsers never send to the
server. Message content is end-to-end encrypted by WireGuard inside Tailcat and
never touches Vercel.

---

## 2. Optional encrypted profiles with Neon

**Goal:** let a user recover their *identity keys* and *settings/contacts* on a
new device — without the server ever being able to read them.

### Threat model / principles

- The server stores **ciphertext only**. It never sees the room `tc…` address,
  message content, or plaintext profile.
- Authentication proves *who you are to the server*, not decrypts your data.
  Encryption keys are derived **client-side** from the user's password.
- Neon row-level security + per-user keys so even a DB dump reveals nothing usable.

### Schema (Postgres / Neon)

```sql
-- One row per user. `pubkey` is the X25519 public identity used to verify
-- signed writes. `kdf_salt` seeds the client-side key derivation.
create table users (
  id           uuid primary key default gen_random_uuid(),
  handle       text unique not null,              -- chosen username
  auth_hash    text not null,                     -- argon2id(password) for login
  pubkey       bytea not null,                    -- identity public key (verify sigs)
  kdf_salt     bytea not null,                    -- for client-side key derivation
  created_at   timestamptz not null default now()
);

-- Encrypted blobs. `ciphertext` is AES-256-GCM of a JSON profile
-- {display_name, contacts[], settings, ...} encrypted client-side.
create table profiles (
  user_id      uuid primary key references users(id) on delete cascade,
  ciphertext   bytea not null,
  nonce        bytea not null,                    -- 12-byte GCM nonce
  version      int   not null default 1,          -- optimistic concurrency
  updated_at   timestamptz not null default now()
);

-- Optional: device list so a user can revoke a device.
create table devices (
  id           uuid primary key default gen_random_uuid(),
  user_id      uuid not null references users(id) on delete cascade,
  label        text,
  last_seen_at timestamptz not null default now()
);

alter table users    enable row level security;
alter table profiles enable row level security;
alter table devices  enable row level security;
```

### Key hierarchy (client-side, as shipped)

```
password + kdf_salt ──PBKDF2-SHA256 (100k)──► master_key (never leaves device)
master_key ──HKDF("tailglass-auth-v1")────► auth_hash   (sent to server, scrypt-hashed)
master_key ──HKDF("tailglass-profile-v1")─► profile_key (AES-256-GCM, never leaves device)
```

The server stores the handle (plaintext), `kdf_salt`, `scrypt` hash of `auth_hash`,
`pubkey`, and the encrypted profile blob (`ciphertext`, `nonce`, `version`,
`updated_at`). It cannot derive `profile_key` without the password and never sees
message content.

### API (serverless functions on Vercel)

Implemented under `web/api/` (Vercel Node functions using `@neondatabase/serverless`
when `DATABASE_URL` is set; fails closed in Vercel production without `DATABASE_URL`,
in-memory fallback for local dev/tests):

| Route | Method | Purpose |
| --- | --- | --- |
| `/api/salt?handle=…` | GET | return `kdf_salt` (deterministic HMAC fake salt for unknown handles; rate-limited) |
| `/api/register` | POST | create user: `handle`, `auth_hash`, `pubkey`, `kdf_salt` (`scrypt`-hashed; rate-limited) |
| `/api/login` | POST | verify client verifier with `scrypt`, return short-lived HS256 JWT + `kdf_salt` + `pubkey` (rate-limited) |
| `/api/profile` | GET | return `{ ciphertext, nonce, version, updatedAt }` (or `null`) for the caller |
| `/api/profile` | PUT | store a new ciphertext if `version` matches (CAS; `version: 0` creates v1) |

Schema lives in [`web/api/schema.sql`](../web/api/schema.sql). Tests live in
`web/api/_lib/profiles.test.ts` and `web/api/_lib/profile-client.test.ts`
(`cd web && npm test`).

Example handler skeleton:

```ts
// web/api/profile.ts
import { neon } from "@neondatabase/serverless";
const sql = neon(process.env.DATABASE_URL!);

export default async function handler(req, res) {
  const userId = verifyJwt(req);              // from Authorization header
  if (req.method === "GET") {
    const [row] = await sql`select ciphertext, nonce, version
                            from profiles where user_id = ${userId}`;
    return res.json(row ?? null);
  }
  if (req.method === "PUT") {
    const { ciphertext, nonce, version } = req.body;
    const r = await sql`update profiles set ciphertext=${ciphertext},
        nonce=${nonce}, version=version+1, updated_at=now()
        where user_id=${userId} and version=${version} returning version`;
    if (r.length === 0) return res.status(409).json({ error: "conflict" });
    return res.json({ version: r[0].version });
  }
}
```

### Setup with Neon + Vercel

```bash
# 1. Create a Neon project and database (dashboard or CLI):
neon projects create --name tailglass
# copy the pooled connection string

# 2. Add it to the Vercel project:
cd web
vercel env add DATABASE_URL production
vercel env add JWT_SECRET production

# 3. Apply the schema:
psql "$DATABASE_URL" -f supabase-less/schema.sql   # or paste in Neon SQL editor

# 4. Deploy functions with the site:
vercel --prod
```

> Free Neon databases scale to zero; serverless functions cold-start against the
> pooled endpoint. Add an index on `profiles(user_id)` (it's the PK) and keep
> payloads small (the encrypted profile is typically < 32 KB).

### Client integration (native + web)

- **Native:** store the encrypted blob in `$XDG_CONFIG_HOME/tailglass-chat/profile.enc`
  when offline; sync opportunistically. Identity is derived from the same
  `profile_key`, so a fresh device that logs in + decrypts is fully restored.
- **Web:** `localStorage` for the ciphertext cache; the password never persists.
- Both reuse the exact invite/`tc…` handling; profiles only add *who you are on
  this device*, never a server-side message store.

### What this deliberately does NOT do

- No plaintext profile, contacts, or messages on the server.
- No password recovery that lets the operator decrypt data (losing the password
  loses the profile key — that is the point).
- No central message history. Tailcat is still peer-to-peer; profiles are just
  an encrypted side-channel for identity and settings.


---

## Phone verification (Reverse OTP)

Phone verification here is **not** SMS-based. It uses the zero-cost Reverse OTP
pattern over the WhatsApp Cloud API (user sends us `VERIFY-<token>`; a signed
Meta webhook confirms it). Backend lives under `web/api/verify/*`; client flow is
`web/src/verify.js`; full design, security model, and Neon DDL are in
[`phone-verification.md`](./phone-verification.md).

Vercel **Hobby** notes for this feature: functions are capped near 10 s (the SSE
stream self-limits to ~8 s and hands off to polling), there is **no cron** (we
expire sessions lazily on read), and serverless functions **do not share memory**
— set `DATABASE_URL` (Neon free tier) so sessions are visible across instances.
