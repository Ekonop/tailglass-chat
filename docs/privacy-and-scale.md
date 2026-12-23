# Tailglass messaging, privacy, and scale

Tailglass is a username-first messenger with persistent conversations. Users sign in across web and desktop, start a direct conversation by username, and join groups through invitations. A personal QR code opens the same contact request as a username lookup. A group QR code opens a group invitation. The default message path runs between devices and requires no Matrix homeserver.

## Tailcatchat interoperability reference

[Tailscale's Tailcatchat](https://github.com/tailscale/tailcatchat) is the upstream reference for Tailcat invite URLs, the peer handshake, TCH1 text/file/voice framing, and browser transport over DERP. Its browser client is the counterpart to use when checking invite-based interoperability. Tailglass already tests its Rust codec against reference bytes. A change to the transport should also be checked in both directions with an upstream browser peer.

Tailcatchat's chat is ephemeral. Tailglass accounts, username discovery, persistent conversations, and group membership belong to the Tailglass client and services. Preserve the shared invite and message behavior as those features evolve. Tailcatchat's WebRTC call setup is a separate reference for future live calls.

## Matrix SDK decision

Keep Tailcat as the default transport and use Matrix clients as a reference for conversation lists, timelines, and delivery states. The full [Matrix Rust SDK](https://matrix-org.github.io/matrix-rust-sdk/matrix_sdk/) expects a homeserver for Matrix login and sync. Its lower-level crates omit network I/O but still model Matrix events and device state. Tailglass has no Matrix SDK dependency. Revisit the full SDK if Matrix interoperability or a homeserver-backed mode becomes a product requirement.

### Client internals

Follow the structure of Matrix's [RoomListService](https://docs.rs/matrix-sdk-ui/latest/matrix_sdk_ui/room_list_service/struct.RoomListService.html) and [Timeline](https://docs.rs/matrix-sdk-ui/latest/matrix_sdk_ui/timeline/struct.Timeline.html) with Tailglass's own data. Extend the existing `chat-core` snapshot and event boundary so the web and desktop interfaces can consume conversation summaries and paginated timelines backed by device-local storage. Each list starts with a snapshot and receives incremental updates as messages arrive, unread counts change, or a queued send is acknowledged. Send immediately adds a local timeline item. The persistent outbox updates that same item through retries and acknowledgments using its stable message ID. The platform interfaces own rendering and navigation. The conversation model owns persistence, ordering, and delivery state.

#### Open-source frontend candidates

| Project | What Tailglass could reuse | Fit |
| --- | --- | --- |
| [Chatscope Chat UI Kit](https://github.com/chatscope/chat-ui-kit-react) and [use-chat](https://github.com/chatscope/use-chat) | Conversation list, message groups, composer, and a headless chat state hook with custom storage and transport interfaces. | The closest complete web UI kit in this shortlist. Requires React. Its state hook would overlap with the shared Tailglass conversation model. |
| [Quikchat](https://github.com/deftio/quikchat) | Plain JavaScript message pane and composer with an application-provided send callback. | Framework-free web candidate. Its documented history API is oriented around AI conversations. Evaluate with the Tailglass model supplying history, attachments, and delivery state. |
| [TanStack Virtual](https://tanstack.com/virtual/latest/docs/introduction) | Framework-independent virtualization for a long, variable-height web timeline. | Fits the current Vite client and leaves the composer, attachment rendering, and chat state in Tailglass. |
| [egui_infinite_scroll 0.13](https://docs.rs/crate/egui_infinite_scroll/0.13.0) | Variable-height scrolling and older-message pagination. The companion [virtual list](https://docs.rs/egui_virtual_list/0.13.0/egui_virtual_list/) supports adding rows above the viewport while preserving position. | Candidate for the egui 0.37 client (`crates/chat-ui-eframe`). The 0.14 series uses egui 0.38. |
| [Signal-Tauri](https://github.com/awcjack/signal-tauri) and [Chatmail Core](https://github.com/chatmail/core) | A native egui messenger to study for app structure, and a shared Rust core to study for API boundaries across clients. | Architecture references. The projects depend on their respective messaging protocols. Signal-Tauri also documents inconsistent license metadata. |

Keep the current renderers and use the shared conversation model for persistent chats. Evaluate timeline widgets with text, images, and voice notes, and check that prepending older messages preserves the reading position. Compare web bundle size and native dependencies before choosing a package. This shortlist is based on upstream documentation and the Tailglass manifests. Integration and performance have yet to be tested.

#### Browser renderer and build tooling

The current browser UI uses HTML, CSS, and JavaScript. Vite serves it locally and bundles it with the browser-compatible Tailcat WebAssembly module. [eframe supports running an egui interface on a browser canvas](https://docs.rs/eframe/0.37.0/eframe/#usage-web). An eframe browser experiment could use the same Vite pipeline. The desktop binary currently relies on native transport, OS dialogs, notifications, file storage, and desktop sign-in. An experiment would need a browser entry point and browser implementations for the features under test. The current desktop target fails a WebAssembly compile check in a transitive `getrandom` dependency.

Keep the existing app frameworks as the baseline. Evaluate crates in small, reversible experiments using the same conversation data. Compare initial download size and startup time, scroll anchoring, keyboard and screen-reader access, and mobile layout. Evaluate the browser port on its own before considering a renderer change.

## What exists today

| Area | Current code | Target |
| --- | --- | --- |
| Sign-in | The shared browser sign-in page supports Tailglass passwords and Google through Firebase Auth. The desktop client uses the same page. | GitHub support is wired in the client and needs a configured OAuth app before it becomes visible. |
| Directory | A contacts API supports exact username lookup and consent-based contacts in the working tree. | Persistent new-chat and contacts flows on web and desktop, with stable account IDs. |
| Chat transport | Tailcat carries a single active conversation over WireGuard. Native can use direct UDP or DERP. The browser uses DERP. | Persistent direct and group conversations with authenticated device identities. |
| History and delivery | The timeline is session-local. A successful send reports a transport write. | Encrypted local history, persistent outbox, verified device acknowledgments, and optional bounded offline delivery. |
| Group encryption | The current room is a two-party invite flow. | A reviewed group encryption library and membership changes that update who can read new messages. |

## How content is encrypted today

On the sending device, Tailglass packages text, files, and voice notes in a TCH1 envelope. Tailcat carries that envelope inside an authenticated WireGuard tunnel. If the path uses DERP, the relay forwards encrypted packets. The receiving device decrypts the tunnel traffic, then unpacks the envelope. The Tailglass account API and its database are outside the message path. See [WireGuard's protocol](https://www.wireguard.com/protocol/), [DERP](https://tailscale.com/docs/reference/derp-servers), and the [TCH1 wire format](architecture.md#14-exact-tailcatchat-wire-protocol-from-source-not-readme).

```mermaid
sequenceDiagram
    participant A as Sender device
    participant R as DERP relay
    participant B as Receiver device
    Note over A: Create TCH1 envelope and encrypt in WireGuard
    alt Direct UDP available
        A->>B: Encrypted WireGuard packets
    else Relayed path
        A->>R: Encrypted WireGuard packets
        R->>B: Forward encrypted packets
    end
    Note over B: Decrypt locally and unpack TCH1
```

WireGuard authenticates the tunnel peer. The app currently uses a secret `tc…` invite as the entry point and its inbound message handling lacks a verified mapping between every incoming stream and a chosen account. Anyone who obtains a valid invitation can attempt to connect. Username chat needs device-key binding and explicit contact approval before it can claim that a message came from the named person. Keep live `tc…` addresses out of public lookup, QR payloads, logs, and analytics.

## Identity and encryption design

For provider sign-in, the backend verifies the Firebase ID token and maps the verified Firebase UID to a stable Tailglass account ID. Neon owns the unique username, accepted contacts, registered devices, and group membership. Renaming a username leaves the account ID and conversation IDs intact. Account authentication controls access to the directory. Decryption authority lives on the devices. See [Firebase ID token verification](https://firebase.google.com/docs/auth/admin/verify-id-tokens).

```mermaid
flowchart LR
    U["User on web or desktop"] -->|"Sign in"| F["Firebase Auth"]
    F -->|"ID token"| U
    U -->|"Token and public device information"| A["Tailglass API"]
    A -->|"Verify token and authorize the request"| N["Neon account and contact directory"]
    U -->|"Keep private keys"| K["Device key storage"]
    A -->|"Approved contact devices and public keys"| U
    U -->|"Encrypted messages via Tailcat"| P["Verified recipient devices"]
```

- Each device generates its own private messaging keys. Native devices use the OS credential store where available. Web clients use origin-scoped storage with non-extractable keys where the selected library supports them. On both platforms, each approved device can read the conversations it has keys for.
- An accepted contact authorizes presence and device lookup. Bind public device keys to the stable account and pin the keys already verified by the client. Offer an out-of-band safety comparison and hold sends on unexpected changes until the user verifies the change. Device keys served by the directory alone cannot establish trust against a compromised directory on first contact. A key transparency design would strengthen this property at scale.
- Add an established, reviewed **message-level E2EE library** before shipping a mailbox or group messaging. Encrypt content and private metadata on the sending device, then deliver the ciphertext through the existing transport. The same ciphertext may travel over a relay or through a mailbox. Keep WireGuard for live transport protection.
- Store local history and the outbox encrypted at rest using device-held keys. Define how a trusted device explicitly transfers history or recovery keys to a new device before implementing sync. Account recovery can restore access to the username. Recovery of old content depends on access to a trusted device or an encrypted user-controlled backup.
- Personal QR codes should contain the Tailglass identity reference. A contact QR and a safety-comparison QR serve different actions and need distinct UI. Group QR codes resolve a revocable, expiring invitation. A QR scan grants neither a content key nor access to past messages by itself.

### Group conversations

Use a maintained implementation of a reviewed standard such as [Messaging Layer Security, RFC 9420](https://www.rfc-editor.org/rfc/rfc9420.html). Select the library after verifying native and web support. A group member's authorized devices can read messages for the epochs they belong to. The delivery service coordinates ordered membership changes and distributes ciphertext and protocol messages. Devices process the membership update before sending into the new epoch.

```mermaid
sequenceDiagram
    participant A as Authorized group device
    participant S as Membership and delivery service
    participant B as Remaining group devices
    participant C as Removed device
    A->>S: Authenticated removal and encrypted group update
    S->>B: Deliver ordered group update
    Note over A,B: Active devices advance to a new key epoch
    A->>B: Message encrypted for the new epoch
    Note over C: Can retain previously received content
```

Removing a member excludes that member's devices from future epochs after the removal takes effect. New members start with current membership. Any transfer of earlier conversation history requires a separate, explicit product decision.

### What Tailglass can see

| Data | Who can see it |
| --- | --- |
| Message bodies, file contents, voice notes, and attachment names inside the encrypted envelope | Authorized conversation devices. They decrypt locally. |
| Account email or provider ID | The sign-in provider and the backend fields required to administer the account. Keep email out of the public directory. |
| Usernames, contact and group membership, public device keys, presence leases | The Tailglass services that need those records. Limit client visibility to authorized users. |
| IP addresses, timing, packet volume | Infrastructure on the network path, including relay operators for relayed traffic. |
| Optional mailbox entries | The service can see ciphertext, routing records, sizes, and expiry. Store the minimum needed to deliver and delete. |
| Local plaintext while a conversation is open | The authorized device, including its OS and active app code. Participants can save or forward what they receive. |

In normal operation, Tailglass staff should have no keys or plaintext message contents in Vercel, Neon, logs, or relay infrastructure. A malicious client update or compromised sender or recipient can still read content on that device. This matters on the web because hosted JavaScript is the client. Use reviewed releases and protected deploy access, keep third-party scripts out of the chat and auth pages, and keep content and credentials out of telemetry. Native release signatures and reproducible build verification strengthen the update path.

## Presence and offline delivery

Clients renew one short-lived presence lease per active device. The lease means the device checked in recently. On a crash, suspension, or network loss, it expires. Only accepted contacts can request presence, and users can hide it. Batch lookups for visible contacts and queued recipients. Probe a particular peer during an active conversation, on a send, or as a bounded retry. Pause background refresh when the app is suspended, and use backoff with jitter during outages.

The web client renews a per-device lease every 30 seconds. A lease older than 90 seconds is shown offline. `POST /api/presence` authenticates the Tailglass session and writes only the caller's lease. `GET /api/presence` seals a read-only Neon Realtime query whose accepted-contact filter is bound to that session on the server. The browser receives that capability, never the Realtime signing secret. Presence is an approximate hint and does not prove that a peer's chat listener is reachable. The current lease writer runs in the web client; other platform clients must call the same authenticated endpoint before their presence is represented.

```mermaid
sequenceDiagram
    participant W as Web client
    participant A as Tailglass API
    participant N as Neon Postgres
    participant R as Neon Realtime
    W->>A: POST /api/presence (session, device ID)
    A->>N: Upsert caller's short-lived lease
    W->>A: GET /api/presence (session)
    A->>A: Seal accepted-contact query with caller ID
    A-->>W: Short-lived query capability
    W->>R: Subscribe with capability
    R->>N: Track leases for accepted contacts
    N-->>R: Lease changes
    R-->>W: Online/offline snapshots
```

Contact requests and username discovery are account metadata in Neon. Message content and file/voice payloads remain on the Tailcat peer transport and are not sent to Neon Realtime. The current web contact list supports username lookup, requests and acceptance. A named contact does not yet resolve to a verified Tailcat device address, so the list is not yet a complete username-to-chat launch flow.

```mermaid
sequenceDiagram
    participant A as Sender device
    participant P as Presence directory
    participant B as Recipient device
    B->>P: Renew active device lease
    Note over A: Encrypt and persist pending message locally
    A->>P: Check presence of queued recipients in one batch
    alt Recent lease and successful peer connection
        A->>B: Send encrypted message with stable message ID
        Note over B: Verify sender, deduplicate, and commit to history
        B-->>A: Authenticated receipt after commit
    else No working connection
        Note over A: Keep queued and back off
    end
```

Show **Queued** for a local item, **Sent** when the transport accepts it, and **Delivered** when the receiving client acknowledges the stored message. Presence is a hint. A message can remain queued even while the recipient has a fresh presence lease.

A local outbox can retry when both devices are reachable. For delivery while the sender is offline, an optional mailbox would receive an already encrypted envelope while the sender is still online. The recipient fetches it on return. Authorize access per receiver device, deduplicate retries, and delete acknowledged entries or expire them within a documented retention window. Apply message size, byte, and queue quotas. Keep large attachments peer-to-peer by default. If push is added, use a generic wake-up signal without message previews or sender identifiers.

## Scaling without running a message server

The capacity goal is **avoid increasing Tailglass-hosted message bandwidth with direct chat traffic**. Registered users add account state, while active users add API and presence traffic. Relayed traffic also consumes bandwidth somewhere, especially for browser clients. An offline mailbox and group fan-out have storage, bandwidth, and operation costs. Fixed infrastructure capacity cannot support an unlimited number of active users.

| Load | Design |
| --- | --- |
| Sign-in and username search | Serve static assets from the CDN. Keep the API stateless and use pooled Neon connections. Index normalized usernames for exact lookup and paginate contacts. Rate-limit lookup by account and cap request sizes. |
| Presence | A device renewing every 60 seconds produces about one write a minute, whether it has 5 friends or 500. Batch reads, look up a bounded set of contacts, and reuse a short-lived cache scoped to the requesting user. Set intervals and TTLs from load tests. |
| Direct traffic | Send messages and attachments over Tailcat. For directly connected devices, attachment bytes use peer bandwidth. Relay bandwidth grows with the share of relayed traffic. Measure that share separately for web and native. |
| Offline storage | Keep the mailbox optional and expire ciphertext. Bound stored bytes per device and enforce limits before accepting an upload. |
| Groups | Group encryption can produce one content ciphertext for the epoch. Each receiving device still needs a copy. Cap early group sizes, send attachments on demand, and measure fan-out before increasing limits. |
| Reconnect bursts | Add jitter to lease renewal and bounded concurrency for retries. Use cursor pagination, idempotent writes, and server throttling so retries do not multiply work. |

For example, 60,000 simultaneously active devices renewing once per minute produce about **1,000 presence writes per second**, before retries. Polling 100 friends from each of those devices at the same interval would instead generate **100,000 friend checks per second** before batching or caching. Those are load estimates. Set numeric service and cost budgets with real traffic before launch.

Track API requests per active device, presence write rate, index query latency, direct versus relay bytes, queued ciphertext bytes and age, and delivery latency. Load-test reconnects, relay-heavy traffic, and group fan-out. When a budget is reached, reduce background update frequency and defer optional uploads before adding capacity. Account actions and explicit sends take precedence over refreshing the presence of quiet contacts.

## Release checks

Update this document and the deployment guide with changes to data access, key
handling, or capacity limits. Move a feature into the current column after its
implementation and verification are in the release.

1. Capture a test conversation through direct and relay paths and verify that only the conversation endpoints can read known test content. Confirm that account API payloads, logs, push events, and mailbox records contain neither plaintext content nor private keys.
2. Test a changed or unapproved device key, unauthorized contact lookup, invitation expiry, and an attempted send after a group member is removed.
3. Restart both clients with pending messages. Verify encrypted history and outbox restore, duplicate detection, and that a message is marked delivered only after an authenticated receipt.
4. Measure foreground use, suspended clients, reconnect storms, and relay-only web clients against the service budgets. Publish measured capacity and retention limits when the features ship.
