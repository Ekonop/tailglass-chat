# HANDOVER — Tailglass Chat

You are picking up an active project. Read this fully before changing anything,
then read the files listed under "Read first". Do not re-derive decisions that
are already recorded here or in the docs.

## What this project is

**Tailglass Chat** — an encrypted, serverless, peer-to-peer chat app.
- **Native desktop client** in Rust over a shared `chat-core` crate:
  - `crates/chat-ui-eframe` (`tailglass-chat-egui`, **the only native client**, cross-platform on `eframe`/`egui 0.37` with `wgpu`). The former `crates/chat-ui` (`tailglass-chat`, rust-glass) client has been removed.
- **Web client** (`web/`, vanilla JS + Vite, live at **https://tailglass-chat.vercel.app**) reusing the same wire codec compiled to WebAssembly.
- **Wire-compatible with [`tailscale/tailcatchat`](https://github.com/tailscale/tailcatchat)**
  (the `TCH1` envelope; ports 1/100/101/102/103).
- Transport is [`spullara/tailcat-rs`](https://github.com/spullara/tailcat-rs) (`tailcat` crate).

Repo: **https://github.com/Ekonop/tailglass-chat** (default branch `main`, HEAD at **`7654e73`**).
Owner: `Ekonop` (git over SSH configured; see "Git & CI gotchas" below).

The working tree has many local in-progress changes. The latest production web
release was built from an isolated staging directory so unrelated native/auth
changes were not included. Do not reset or clean the checkout to match production.

## Read first (in order)

1. `README.md` — overview, invite-URL explainer, architecture, roadmap.
2. `docs/architecture.md` — the pre-flight findings, wire protocol, `tailcat-rs`
   vs `libtailcat` decision, the historical `rust-glass` capability audit (the
   rust-glass client has since been removed), and an appendix on
   **eframe/egui** desktop shell.
3. `docs/deployment.md` — Vercel static hosting + Neon account, contacts, and presence APIs.
4. `docs/privacy-and-scale.md` — account/contact metadata, E2E message boundary,
   presence lease model, scaling notes, and Mermaid diagrams.
5. `docs/phone-verification.md` — the Reverse OTP feature.
6. `docs/tts-voice-cloning.md` — design for TTS / voice cloning (Chotu-TTS).
7. `AGENTS.md` — repo-specific agent rules (build, install, launcher, UI, verify).
8. `web/api/_lib/*` + `web/api/verify/*` — the verification backend.
9. `web/src/verify.js`, `web/verify-demo.html` — the verification client.

## Repo layout

```
crates/chat-core/       UI-agnostic: wire codec, invite, identity, transport, session, media
crates/chat-ui-eframe/  cross-platform desktop binary with its own theme and controls (the only native client)
crates/web-tc/          wasm wrapper: exposes TCH1 pack/unpack + tailcat-web transport
third_party/
  tailcat-web/          vendored browser DERP transport (wasm) — patched (see below)
  boringtun/            vendored WireGuard fork required by tailcat-web
web/                    Vite client + Vercel functions (prebuilt wasm tracked in web/pkg/)
  src/app.js            chat client
  src/profile.js        WebCrypto PBKDF2+HKDF+AES-256-GCM encrypted profile client
  src/verify.js         Reverse OTP client flow (reusable)
  api/_lib/*            verification, JWT, scrypt auth, rate-limit, profile-store, http
  api/verify/*          start / webhook / status / stream handlers
  api/register.ts       POST /api/register
  api/login.ts          POST /api/login
  api/salt.ts           GET /api/salt (deterministic anti-enumeration fake salt)
  api/profile.ts        GET/PUT /api/profile (CAS versioned encrypted blob)
  api/contacts.ts       authenticated username lookup, discoverability, contact requests
  api/presence.ts       authenticated device leases + sealed Neon Realtime query
  api/migrations/       additive Firebase and contacts/presence schema migrations
  api/schema.sql        full Neon DDL, including direct_contacts and presence_leases
  tsconfig.json         rewriteRelativeImportExtensions: true for Vercel TS runtime
  verify-demo.html      verification component demo
docs/                   architecture, deployment, phone-verification, tts
scripts/install.sh      user-level desktop installer
```

## Current status (baseline `7654e73` with local follow-up changes)

- **Native apps:**
  - `crates/chat-ui-eframe` (`tailglass-chat-egui`, `eframe`/`egui 0.37` with `wgpu`):
    cross-platform desktop (Linux/macOS/Windows) with non-overlapping bubbles,
    window focus (`set_focused`), unread title (`Tailglass Chat (N)`), inline delivery
    errors, right-click `Copy message`, QR modal, drag-and-drop files, inline image
    thumbnails, tabbed settings, OS notifications, persistent `0600` identity,
    fingerprint & rotate key. Also adds per-item spring enter, FLIP layout
    glide, smooth lerped scroll, an animated status dot and painted delivery
    ticks, a typing indicator, native voice-note recording/playback, Retry on
    failed sends, Leave/New room controls, peer-switch confirmation, and a
    contacts list with 30-second presence lease renewal.
    **Installed locally at `~/.local/bin/tailglass-chat-egui` via
    `scripts/install.sh`.**
- The desktop client displays message times in the system time zone.
- The eframe app uses [upstream `egui_glass`](https://github.com/heonny/egui-glass)
  0.2 for primary actions, settings tabs, the invite dialog, and toasts. General
  settings include a Reduce motion preference. Save applies changes, and Escape
  discards edits. Keep the glass pipeline sample count aligned
  with eframe's render pass. The desktop theme and settings controls live in
  the app crate. The eframe build requires Rust 1.95 or later.
- **`crates/chat-core`:**
  - Fixed `Session::set_waker` breaking shared `Arc<Inner>` (`Waker::set_callback`).
  - Non-blocking spawned sends (`Command::SendDone`), clearing stale banners & promoting
    `Bootstrapping` → `Relayed` on `Ok(())`.
  - `Transport::forget(&self, addr)` implemented in `tailcat_transport.rs`; called on
    dial error/timeout so stale cached clients are dropped (`7654e73`).
  - Raised timeouts: **dial 25s**, **write+shutdown 15s**, **EOF drain 2s**.
  - Receiving `Inbound::Text` clears stale error banners and restores `Relayed`.
  - `state_from_path(PathKind::None)` no longer downgrades live/pinged peers to
    `Bootstrapping` (`066bdb4`).
  - `DEFAULT_APP_URL` in `crates/chat-core/src/invite.rs` points to
    `https://tailglass-chat.vercel.app/` (`066bdb4`).
  - Persistent `0600` identity & `XXXX-XXXX` SHA-256 fingerprint (`identity.rs`).
  - Adds `Meta::Typing` (control port 100) with 4-second expiry and
    `Snapshot::peer_typing`; `Session::retry`, `leave_room`/`new_room`, and
    `accept_peer`/`decline_peer` with `Snapshot::pending_peer` for confirmed
    peer switches.
- **Web client (`https://tailglass-chat.vercel.app`, live on Vercel + Neon):**
  - Dark-minimal UI, animated SVG logo intro, sign-in/signup flow, Reverse OTP sheet,
    tabbed settings, optimistic send, leave room, composer gating, auto-growing textarea,
    scroll pinning + `"New message ↓"` pill, peer-switch confirm, real profile restore &
    non-destructive CAS sync, WCAG AA contrast, reduced-motion fix, 44px mobile targets,
    safe areas, XSS-safe file rendering.
  - Fixed iPhone invite auto-join TDZ crash (`Listen failed: Cannot access 'At' before
    initialization`) by hoisting `function tgListen` / `tgDial` above boot (`612592d`),
    and wrapped multi-line mobile toasts cleanly.
  - Contacts section supports exact username lookup, contact requests, incoming-request
    acceptance, and persistent contact listing. Username discovery is an explicit
    account setting and defaults off.
  - Web presence renews a per-device lease every 30 seconds. Accepted-contact presence
    is delivered through Neon Realtime; leases older than 90 seconds render offline.
    Presence is a hint and does not establish that a peer listener is reachable.
- **Backend (Vercel + Neon):**
  - **Reverse OTP phone verification: shipped** (`start`/`webhook`/`status`/`stream`,
    per-IP rate limiting `5/60s`, fails closed on Vercel prod without `DATABASE_URL`).
    *Note:* `/api/verify/*` returns `500 not_configured` until `WHATSAPP_BUSINESS_NUMBER`,
    `WHATSAPP_APP_SECRET`, and `WHATSAPP_WEBHOOK_VERIFY_TOKEN` are set in Vercel.
    Chat, guest mode, and encrypted profiles all work without WhatsApp env vars.
  - **Encrypted Neon profiles + login backend: shipped & live** (`register`, `login`,
    `salt` with deterministic HMAC fake salt & `20/60s` rate limit, `profile` CAS
    versioned blob, `schema.sql` applied on Neon).
  - **Contacts + presence: shipped for web** (`GET/POST/PATCH /api/contacts`,
    `POST /api/presence` lease renewal and authenticated `GET /api/presence` sealed
    query). The API signing secret stays server-side; the browser only receives a
    short-lived capability for the signed-in user's accepted contacts.
  - Neon production moved to project `tailglass-chat-pg18`
    (`hidden-glade-50125309`, Postgres 18.7). The prior Postgres 17 project remains
    preserved with writes fenced. Do not point production back at it without a
    deliberate rollback and reconciliation.
- **Verified real E2E (partial):** iPhone (`https://tailglass-chat.vercel.app`) →
  Linux desktop (`tailglass-chat-egui`) messaging confirmed working (`"Hi"`, `"Wassup"`).
  Desktop → iPhone previously hit `dial timed out` (10s); fix landed in `7654e73` and
  awaits user re-test after restarting the app.
- **TTS / voice cloning:** designed (`docs/tts-voice-cloning.md`), not implemented.
- **Tests:** `chat-core` **45/45 unit + `two_peers` integration** (`--features
  voice`); `chat-auth` unit tests; web **28/28**.

## Deployment & external service state (NO secrets here)

- **Vercel:** project `vansh-s-projects-a4a1ad71/web`, root `web/`, permanent domain
  **`https://tailglass-chat.vercel.app`**.
  - Build command: `npm run build:web` (uses tracked prebuilt `web/pkg/*` wasm because
    Vercel lacks `clang` to build `ring`).
  - `api/*.ts` `maxDuration: 10`; `web/tsconfig.json` sets
    `rewriteRelativeImportExtensions: true` (prevents `ERR_MODULE_NOT_FOUND` on Vercel).
  - Secret env vars `DATABASE_URL` and `JWT_SECRET` are set in Production & Preview.
  - Production deployment `dpl_J3vieB1hPNFx5Uutgr6CGQcTe68A` includes web contacts
    and presence. Production has `NEON_REALTIME_SECRET` (secret) and
    `VITE_NEON_REALTIME_URL` (public WebSocket endpoint) configured. Existing Preview
    deployments and preview DB configuration have not been migrated to Postgres 18.
  - **Smoke-tested live:** `GET /api/salt?handle=smoke_probe` → `200 OK`.
  - *Check if needed:* Vercel Deployment Protection was previously enabled (302 redirect
    on unauthenticated requests). Confirm whether it is still on if share links fail.
- **Neon Postgres production:** project `tailglass-chat-pg18`
  (`hidden-glade-50125309`, PG 18.7, `aws-ap-southeast-1`, org
  `org-dawn-dream-89059632`). Realtime is enabled and its allowed browser origin is
  `https://tailglass-chat.vercel.app`. Tables include `direct_contacts` and
  `presence_leases`; RLS is enabled on account/profile/device/contact/presence tables.
- **Neon legacy:** project `tailglass-chat` (`lucky-pond-78978942`, PG 17) is retained
  as a write-fenced rollback source. It is not the production database.
- **Figma MCP:** account is on Starter **View** seat (`create_new_file` returns
  `Invalid planKey`). Ask the user for an existing editable `/design/...` URL before
  attempting to push frames/tokens to Figma.

## Hard rules (do not violate)

- **UI shell:** the only native client is `crates/chat-ui-eframe`, built on
  `eframe`/`egui`. (`rust-glass` is NOT an `egui` plugin and is mutually exclusive
  with `eframe`; the rust-glass `crates/chat-ui` client was removed.) The desktop
  client renders `chat-core` snapshots. Keep `chat-core` free of UI code.
- **Wire compatibility:** any change to the `TCH1` codec must stay byte-compatible
  with `tailcatchat`; update golden fixtures in `crates/chat-core/src/wire.rs`.
- **Secrets:** `tc…` addresses are bearer capabilities — mask in logs
  (`chat_core::mask_addr` / `maskPhone`), never log full tokens or numbers.
- **Phone verification:** prefer Reverse OTP (WhatsApp) over paid SMS. Always
  verify `X-Hub-Signature-256` (constant-time, before parsing). Never store
  plaintext tokens (store HMAC hash + TTL + single-use). Proves WhatsApp-account
  control, NOT SIM ownership — not for KYC/payments.
- **Vercel is FREE (Hobby) tier.** Respect: ~10 s function cap (SSE self-limits
  to ~8 s then hands off to polling), **no cron** (expire lazily on read),
  functions **don't share memory** (set `DATABASE_URL`/Neon in prod; in-memory is
  dev/`vercel dev` only).

## Dev setup

Rust:
```sh
cargo build --release --bin tailglass-chat-egui
cargo test -p chat-core --features voice
cargo clippy --all-targets -p chat-core -- -D warnings
cargo fmt -p chat-core -p chat-ui-eframe -p tailglass-web   # NOT --all (vendored third_party)
```
Note: `.cargo/config.toml` intentionally does **not** force mold/sccache (CI lacks
them). Locally, `RUSTC_WRAPPER=sccache` is set in `~/.zshenv`; mold is opt-in via
env (see the file's comments).

Web:
```sh
cd web
npm install
npm test            # node --test api/  (28 tests, no deps)
npm run build:web   # vite build only (uses tracked prebuilt web/pkg/* wasm)
npm run build       # wasm + vite -> dist/ (run after changing crates/web-tc)
```
wasm needs: `rustup target add wasm32-unknown-unknown` and
`cargo install wasm-bindgen-cli --version 0.2.130` (must match `Cargo.lock`).

## Git & CI gotchas (important)

- The `gh` OAuth token lacks the **`workflow`** scope, so you **cannot push
  `.github/workflows/*.yml` over HTTPS**. Use **SSH** for pushes:
  `git remote` is `git@github.com:Ekonop/tailglass-chat.git` and SSH auth works.
  (If you must use the token: `gh auth refresh -s workflow` first.)
- `cargo fmt --all` fails on vendored code; scope it to our crates (above).
- Node runs TypeScript directly (`node --test`, strip-only mode): **no**
  parameter properties (`constructor(private x)`), and **no** TS type annotations
  in `.js` files (Vite/Rollup won't strip them). `verify.js` is plain JS for this
  reason.

## Vendored `tailcat-web` patches (see the files)

We vendored the browser transport and applied small additive patches:
- `third_party/tailcat-web/src/lib.rs`: added `listen_promise`/`dial_promise`,
  and **disabled** its `#[wasm_bindgen(start)]` (our `tailglass-web` crate owns
  `start`, to avoid duplicate-symbol errors).
- Copied `protocol.rs` alongside it; `include` path fixed to `protocol.rs`.
- `crate-type = ["cdylib", "rlib"]` (so our wrapper can link it).
- `third_party/boringtun/Cargo.toml`: removed the `[[bench]]` entry (its bench
  file wasn't vendored).
Preserve these if you re-vendor.

## Known minor warnings & quirks

(None recorded for the native client since the rust-glass `crates/chat-ui` was removed.)

## Suggested next work (pick one, keep PRs small)

1. **Verify bidirectional iPhone ↔ desktop chat** after `7654e73` (restart
   **Tailglass Chat (egui)** and reply to iPhone to confirm `dial timed out` is gone).
2. **Username-to-chat identity binding:** resolve accepted contacts to verified
   account device keys and Tailcat addresses, add key-change verification, then let a
   contact launch a chat without a shared invite link. Do not claim username messaging
   until this is implemented. Keep message payloads peer-to-peer.
3. **Native account/contact/presence integration:** done for the session token,
   contact list, and 30-second lease renewal. Still open: accepting/declining
   contact requests natively and reading presence (web uses a sealed Neon
   Realtime query).
4. **`chat-ui-eframe` parity:** done — native voice-note recording/playback,
   Retry on failed bubbles, Leave/New room buttons, and peer-switch confirmation.
   The diagnostics latency badge from the removed client is still not shown.
5. **Live WhatsApp Reverse OTP** (when ready): set `WHATSAPP_BUSINESS_NUMBER`,
   `WHATSAPP_APP_SECRET`, and `WHATSAPP_WEBHOOK_VERIFY_TOKEN` in Vercel env.
6. **Preview database migration:** choose a safe Postgres 18 preview branch and update
   Preview env/redeploy; do not reuse production data in previews by default.
7. **Deferred / optional:** TTS (`docs/tts-voice-cloning.md`), bundle `qrcode`
   locally instead of `esm.sh`, retire/clean up `verify-demo.html`, automated
   interop test with real `tailcatchat`, screenshots into `docs/screenshots/`.

## Definition of done for any change

- `cargo test -p chat-core`, `cargo clippy … -D warnings`, `cargo fmt -p …` pass.
- `cd web && npm test && npm run build` pass.
- CI green on the pushed SHA (Rust + web jobs).
- Docs updated (`docs/`, `AGENTS.md`) if behavior/conventions change.

## Where to look when stuck

- Wire format mismatch → `crates/chat-core/src/wire.rs` + `docs/architecture.md`
  (protocol section).
- Transport issues → `crates/chat-core/src/transport.rs` (the `Transport` trait)
  and `tailcat_transport.rs`.
- Web/wasm build → `crates/web-tc/src/lib.rs`, `web/package.json` scripts,
  `third_party/tailcat-web` patches.
- Verification → `web/api/_lib/core.ts` (pure logic, unit-tested) and
  `docs/phone-verification.md`.

Start by skimming the "Read first" list, then check `git log --oneline -10` to
see the latest state. Ask before large refactors or anything that changes the
wire format, licensing, or the deploy model.
