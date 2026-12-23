# Reverse OTP Phone Verification (WhatsApp Cloud API)

Zero-per-SMS-cost phone verification: instead of *sending* an SMS OTP, the user
sends **us** a short code over WhatsApp. Because the user initiates the message,
there is **no per-message charge** from Meta (only inbound-message pricing, which
on a business-initiated-free flow is effectively free within Meta's rules).

This proves the person controls that **WhatsApp account**, which is enough for
signups, lead qualification, and spam prevention. It is **not** SIM-ownership or
KYC-grade proof (see [Security caveats](#security-caveats)).

## Core mechanism

1. `POST /api/verify/start` → backend makes a 128-bit random token, stores **only
   its HMAC-SHA256 hash** with a 5-minute TTL, and returns
   `{ sessionId, waLink, expiresAt, ttlSeconds }` where
   `waLink = https://wa.me/<business-number>?text=VERIFY-<token>`.
2. The user sends `VERIFY-<token>` to the business number from their WhatsApp.
3. Meta delivers the message to `POST /api/verify/webhook`, signed with
   `X-Hub-Signature-256`. We verify the HMAC, extract the token, hash it, look up
   the pending session, and mark it **verified** with the sender's number.
4. The client learns of success through polling (`/api/verify/status/:id`) and,
   opportunistically, an SSE stream (`/api/verify/stream/:id`).

## Platform handoff strategy

| Platform | Handoff |
| --- | --- |
| **Android / iOS** | Open the `wa.me` deep link directly (`window.location`). WhatsApp opens with the message pre-filled. |
| **Web / Windows / Linux** | Render the `wa.me` link as a **QR code** for phone scanning, plus a secondary **“Open in WhatsApp Web”** link (`web.whatsapp.com/send?phone=…&text=…`), a live **countdown**, and a real-time listener that auto-completes on success. |

The reusable client lives in [`web/src/verify.js`](../web/src/verify.js) and is
demonstrated by [`web/verify-demo.html`](../web/verify-demo.html).

### Real-time completion

- **Polling is the reliable path**: `GET /api/verify/status/:id` every ~2s.
  This works within Vercel's short function limits and is the backbone.
- **SSE is an accelerator**: `GET /api/verify/stream/:id` pushes the status the
  moment it changes. On Vercel **Hobby** a function is capped at ~10s, so the
  stream sends `event: timeout` and closes at ~8s; the client reopens it and
  keeps polling, so verification still completes with low latency.

## Security model

- **Verify `X-Hub-Signature-256`** on every webhook `POST`, in constant time,
  *before* parsing. Unsigned or mismatched deliveries get `401` and are ignored.
- **Only hashes are stored.** The raw token never touches the database; it is
  HMAC-SHA256'd with `WHATSAPP_APP_SECRET`. A data leak reveals no live token.
- **Strict TTL** (default 5 min, max 1 h) with **lazy expiry** on read — no cron
  needed (Hobby has no cron).
- **Single use**: a token that has already matched will not match again.
- **Rate limiting**: **implemented** on `/api/verify/start` (default 5 req /
  60 s per hashed IP, `Retry-After` on `429`). Uses Neon `rate_limits` when
  `DATABASE_URL` is set, in-memory fallback in dev/tests. Configurable via
  `VERIFY_RATE_LIMIT` and `VERIFY_RATE_WINDOW_SECONDS`.
- **Tokens are unguessable**: 128 bits from a CSPRNG, Crockford base32, 26 chars.

## Security caveats (read before shipping)

- This proves **WhatsApp account control**, not **SIM ownership**. It is suitable
  for **signups, lead verification, and spam prevention**. Do **not** use it as
  the sole gate for **high-security KYC, payments, or account recovery of
  sensitive data**.
- A WhatsApp account can outlive a phone number (account moves) or be tied to a
  temporary number. Treat the verified number as *a* signal, not an identity.
- Meta's inbound pricing/eligibility rules change; confirm current terms for your
  WhatsApp Business Account.
- Never trust the sender's claimed identity; use `messages[].from` from the
  signed payload only.

## Endpoints

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/api/verify/start` | Create session, return `waLink`. |
| `GET`  | `/api/verify/webhook` | Meta subscription challenge (`hub.challenge`). |
| `POST` | `/api/verify/webhook` | Incoming message; signature-verified; marks verified. |
| `GET`  | `/api/verify/status/:id` | Polling: `{ status, expiresAt }` (`pending` / `verified` / `expired`). |
| `GET`  | `/api/verify/stream/:id` | SSE: `event: status` then close; `event: timeout` at ~8s. |

## Files

```
web/api/_lib/crypto.ts     token gen, HMAC hash, signature verify, phone mask
web/api/_lib/payload.ts    webhook parsing -> {from, text}
web/api/_lib/store.ts      VerifyStore + MemoryStore + NeonStore (lazy)
web/api/_lib/core.ts       start / processWebhook / challenge (pure)
web/api/_lib/http.ts       runtime-agnostic Req/Res helpers
web/api/verify/start.ts
web/api/verify/webhook.ts
web/api/verify/status/[sessionId].ts
web/api/verify/stream/[sessionId].ts
web/api/_lib/verify.test.ts    unit tests (token, HMAC, expiry, flow)
web/api/_lib/handlers.test.ts  integration tests through a Node HTTP adapter
web/src/verify.js              reusable client flow (platform-aware)
web/verify-demo.html           demo UI (QR + WhatsApp Web + countdown)
```

## Configuration (`.env` / Vercel env)

```
WHATSAPP_BUSINESS_NUMBER=15551234567     # E.164, no '+'
WHATSAPP_APP_SECRET=...                   # Meta App Secret; HMAC + token hashing
WHATSAPP_WEBHOOK_VERIFY_TOKEN=...         # echoed on GET challenge
VERIFY_TTL_SECONDS=300                    # optional
DATABASE_URL=postgres://...               # REQUIRED on Vercel (see below)
```

> **Vercel (free/Hobby) note.** Serverless functions **do not share memory**, so
> the in-memory store only works for a single `vercel dev` instance. Set
> `DATABASE_URL` (Neon free tier) so all function instances see the same
> sessions. The stream is capped at `maxDuration: 10` in `web/vercel.json`.

## Persistence: Neon DDL

Run once in Neon (or any Postgres):

```sql
create table if not exists verify_sessions (
  session_id  text primary key,
  token_hash  text not null,
  status      text not null default 'pending',   -- pending | verified | expired
  created_at  timestamptz not null default now(),
  expires_at  timestamptz not null,
  phone       text
);
create index if not exists verify_sessions_token_hash_idx on verify_sessions (token_hash);

-- Optional: auto-delete long-expired rows (Neon supports pg_cron on some tiers;
-- otherwise a periodic delete is fine — rows are tiny).
```

## Meta setup (WhatsApp Cloud API)

1. Create a Meta app → add **WhatsApp** product → note the **business number**.
2. Copy **App Secret** → `WHATSAPP_APP_SECRET`.
3. Webhook URL: `https://<your-vercel-domain>/api/verify/webhook`.
   Verify token: `WHATSAPP_WEBHOOK_VERIFY_TOKEN`.
4. Subscribe to the **`messages`** field. Meta calls our GET challenge; we echo
   `hub.challenge` when `hub.verify_token` matches.
5. Test with `curl` (see below) before going live.

### Test the flow locally

```bash
cd web
cp .env.example .env        # fill WHATSAPP_BUSINESS_NUMBER + APP_SECRET + VERIFY_TOKEN
vercel dev                  # serves web + /api on http://localhost:3000
# In another shell, sign a fake delivery and POST it:
node -e '
const {signHubPayload}=await import("./api/_lib/crypto.ts");
const body=JSON.stringify({entry:[{changes:[{value:{messages:[{from:"15550001111",id:"1",type:"text",text:{body:"VERIFY-<TOKEN>"}}]}}]}]});
console.log(signHubPayload(body, process.env.WHATSAPP_APP_SECRET));
'
```

## Tests

```bash
cd web && npm test      # node --test (19 tests; no dependencies)
```

Covers: token generation & uniqueness, secret-dependent hashing, `wa.me` link
shape, HMAC accept/reject (tampered body, wrong secret, malformed header), payload
parsing, full start→webhook→status flow, bad-signature rejection, expiry, single
use, challenge, and the SSE transition.

## Hardening

- **Rate limit** `/api/verify/start` per IP is implemented (`web/api/_lib/rate-limit.ts`,
  default 5/min, returns `429` + `Retry-After`). Backed by Postgres `rate_limits`
  when `DATABASE_URL` is set.
- **Dedupe** deliveries by `messages[].id` if you subscribe multiple times.
- Keep `WHATSAPP_APP_SECRET` server-only; never import `_lib/crypto.ts` client-side.
- Log with `maskPhone()` only; never log raw tokens or full numbers.
