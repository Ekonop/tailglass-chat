# Security Policy

## Reporting a vulnerability

**Please do not open a public issue for security problems.** Instead, use GitHub's
private [Security Advisories](https://github.com/Ekonop/tailglass-chat/security/advisories/new)
or email the maintainer. We will acknowledge within 72 hours and coordinate a fix
and disclosure timeline with you.

## Threat model (summary)

Tailglass Chat treats the `tc…` address as a bearer capability: anyone holding it can
reach the room owner. Content is end-to-end encrypted by WireGuard inside the Tailcat
transport; DERP relays see connection metadata (who/when/volume) but not content.

What we actively defend against:

- **Log leakage** — addresses are masked (`first 8 chars…`) in all logs and never
  placed in telemetry or crash dumps.
- **Memory exhaustion** — inbound frames, headers, payloads, images, and voice notes
  are all size/dimension/duration bounded before allocation.
- **Path traversal & unsafe writes** — incoming filenames are sanitized; downloads are
  explicit and collision-safe.
- **Permission hygiene** — persisted identity/config files are written `0600`.
- **Silent hangs** — dropped streams and peer restarts surface a clear state and a
  bounded retry.

## Out of scope

- Compromise of a peer's device.
- Denial of service on third-party DERP relays you chose to use.
- Metadata analysis by someone who already observes your network.

## Supported versions

The `main` branch receives security fixes. Tagged releases note fixes in
[CHANGELOG.md](CHANGELOG.md).
