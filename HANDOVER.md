# HANDOVER — Tailglass Chat

You are picking up an active project. Read this fully before changing anything,
then read the files listed under "Read first". Do not re-derive decisions that
are already recorded here or in the docs.

## What this project is

**Tailglass Chat** — an encrypted, serverless, peer-to-peer chat app.
- **Native Linux client** in Rust, UI on [`rust-glass`](https://github.com/MasterKPG/rust-glass).
- **Web client** (vanilla JS + Vite) that reuses the same wire codec compiled to WebAssembly.
- **Wire-compatible with [`tailscale/tailcatchat`](https://github.com/tailscale/tailcatchat)**
  (the `TCH1` envelope; ports 1/100/101/102/103).
- Transport is [`spullara/tailcat-rs`](https://github.com/spullara/tailcat-rs) (`tailcat` crate).

Repo: **https://github.com/Ekonop/tailglass-chat** (default branch `main`).
Owner: `Ekonop` (git over SSH configured; see "Git & CI gotchas" below).

## Read first (in order)

1. `README.md` — overview, invite-URL explainer, architecture, roadmap.
2. `docs/architecture.md` — the pre-flight findings, wire protocol, `tailcat-rs`
   vs `libtailcat` decision, `rust-glass` capability audit, and an appendix on
   **eframe/egui** (why we do NOT use it — see the rule below).
3. `docs/deployment.md` — Vercel static hosting + optional Neon encrypted profiles.
4. `docs/phone-verification.md` — the Reverse OTP feature (just shipped).
5. `docs/tts-voice-cloning.md` — design for TTS / voice cloning (Chotu-TTS).
6. `AGENTS.md` — repo-specific agent rules (build, install, launcher, UI, verify).
7. `web/api/_lib/*` + `web/api/verify/*` — the verification backend.
8. `web/src/verify.js`, `web/verify-demo.html` — the verification client.

## Repo layout

```
crates/chat-core/     UI-agnostic: wire codec, invite, transport, session, media
crates/chat-ui/       rust-glass desktop binary (thin; renders chat-core snapshots)
crates/web-tc/        wasm wrapper: exposes TCH1 pack/unpack + tailcat-web transport
third_party/
  tailcat-web/        vendored browser DERP transport (wasm) — patched (see below)
  boringtun/          vendored WireGuard fork required by tailcat-web
web/                  Vite client + Vercel functions
  src/app.js          chat client
  src/verify.js       Reverse OTP client flow (reusable)
  api/_lib/*          verification core (crypto, payload, store, core, http)
  api/verify/*        start / webhook / status / stream handlers
  api/schema.sql      Neon DDL for verify_sessions
  verify-demo.html    verification component demo
docs/                 architecture, deployment, phone-verification, tts
scripts/install.sh    user-level desktop installer
```

## Current status

- Native apps:
  - `crates/chat-ui` (`tailglass-chat`, `rust-glass`): text, files, push-to-talk
    voice notes, QR invites, diagnostics badge, structured settings, persistent
    `0600` identity (`chat_core::identity`).
  - `crates/chat-ui-eframe` (`tailglass-chat-egui`, `eframe`/`egui` + `egui-glass`):
    cross-platform desktop (Linux/macOS/Windows) with non-overlapping bubbles,
    window focus (`set_focused`), unread title, inline delivery errors, copy menu,
    QR modal, tabbed settings, persistent `0600` identity, fingerprint & rotate key.
- `crates/egui-glass`: Tier 1 translucent dark theme & animated widgets (default) +
  Tier 2 opt-in `--features blur` WGSL frosted-glass shader (`egui_wgpu::CallbackTrait`).
- `crates/chat-core`: fixed `Waker::set_callback` bug, non-blocking spawned sends
  with timeouts (10s dial / 10s write / 2s drain), state promotion, persistent
  `0600` identity & `XXXX-XXXX` SHA-256 fingerprint (`identity.rs`).
- Web client (`https://web-vansh-s-projects-a4a1ad71.vercel.app`, live on Vercel +
  Neon): dark-minimal UI, animated intro/sign-in, Reverse OTP sheet, tabbed
  settings, optimistic send, leave room, composer gating, scroll pinning + new-msg
  pill, peer-switch confirm, real profile restore & non-destructive CAS sync,
  WCAG AA contrast, reduced-motion fix, 44px mobile targets, safe areas.
- **Reverse OTP phone verification: shipped** (backend + client + tests + docs +
  per-IP rate limiting; fails closed on Vercel prod without `DATABASE_URL`).
- **Encrypted Neon profiles + login backend: shipped & live** (`register`, `login`,
  `salt` with anti-enumeration, `profile`, `rate-limit`, `schema.sql` applied on
  Neon project `tailglass-chat`).
- TTS / voice cloning: **designed, not implemented**.
- Tests: `chat-core` **44/44 unit + `two_peers` integration**; web **28/28**;
  `egui-glass` clippy `-D warnings` clean (default + `--features blur`).

## Hard rules (do not violate)

- **UI shell:** `rust-glass` is NOT an `egui` plugin and is **mutually exclusive**
  with `eframe`. Never try to "use eframe with rust-glass". If a fallback is ever
  needed, add a **separate** `crates/chat-ui-eframe` binary over the same
  `chat-core` snapshots. Keep `chat-core` free of UI code.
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
cargo build --release --bin tailglass-chat
cargo test -p chat-core --features voice
cargo clippy --all-targets -p chat-core -- -D warnings
cargo fmt -p chat-core -p chat-ui -p tailglass-web   # NOT --all (vendored third_party)
```
Note: `.cargo/config.toml` intentionally does **not** force mold/sccache (CI lacks
them). Locally, `RUSTC_WRAPPER=sccache` is set in `~/.zshenv`; mold is opt-in via
env (see the file's comments).

Web:
```sh
cd web
npm install
npm test            # node --test api/  (19 tests, no deps)
npm run build       # wasm + vite -> dist/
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

## Suggested next work (pick one, keep PRs small)

1. **Encrypted Neon profiles + login** — implement the design in
   `docs/deployment.md` (`web/api/register|login|profile`, Argon2id, AES-256-GCM
   client-side). Reuse `web/api/_lib/store.ts` patterns and the Neon env.
2. **TTS** — implement `docs/tts-voice-cloning.md`. Add an opt-in `tts` feature to
   `chat-core` (`ort` + a permissive G2P), synthesize 24 kHz PCM → reuse the
   existing `voice::encode_webm_opus` → send on port 103 (no wire change).
3. **Rate limiting** on `/api/verify/start` (per-IP; Upstash or Postgres counter)
   before any public launch (noted in `docs/phone-verification.md`).
4. **Interop test** native↔browser with the real `tailcatchat` (manual checklist
   in the brief; not yet automated).
5. **Screenshots** into `docs/screenshots/` and wire into the README.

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
