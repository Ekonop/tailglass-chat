# Contributing to Tailglass Chat

Thanks for your interest! This project is a Rust workspace (`chat-core` +
`chat-ui-eframe`) plus a web client (`web/`). Please keep PRs focused and small.

## Development setup

```bash
git clone https://github.com/Ekonop/tailglass-chat.git
cd tailglass-chat
rustup target add wasm32-unknown-unknown   # only needed for the web client
cargo build
cargo test
```

System dependencies (Linux) are listed in the [README](README.md#building-from-source).
The repo ships a `.cargo/config.toml` that uses `mold` + `sccache` if present;
remove those lines if you don't have them installed.

## Before you open a PR

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

All three must pass. CI runs the same checks.

## Project layout

- `crates/chat-core` — protocol, transport, session, media. **No UI code here.**
  Anything user-visible is an event/snapshot consumed by the UI.
- `crates/chat-ui-eframe` — the `eframe`/`egui` desktop binary (`tailglass-chat-egui`).
  Keep it thin.
- `web/` — the browser client. Reuses `chat-core`'s wire codec via wasm.

## Code style

- Match the surrounding code; prefer clarity over cleverness.
- No new dependencies without a reason in the PR description.
- Protocol changes must keep byte-compatibility with `tailcatchat`; add/adjust the
  golden fixtures in `crates/chat-core/src/wire.rs`.

## Commit messages

Use short imperative subjects (`Add QR share`, `Fix file name sanitize`). Reference
issues with `#N`. Squash-merge is fine.

## Reporting bugs & requesting features

Use the issue templates. For security issues, **do not** open a public issue — see
[SECURITY.md](SECURITY.md).

## Code of Conduct

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

By contributing you agree your contributions are dual-licensed under MIT OR
Apache-2.0, matching the project.
