// Pure, framework-agnostic Reverse OTP logic. The Vercel handlers are thin
// wrappers around these functions so they can be unit-tested without HTTP.
import { generateToken, hashToken, verifyHubSignature } from "./crypto.ts";
import { extractVerifyToken, parseInboundMessages } from "./payload.ts";
import type { VerifySession, VerifyStore } from "./store.ts";

export interface VerifyConfig {
  /** Business WhatsApp number in E.164 *without* +, e.g. "15551234567". */
  businessNumber: string;
  /** HMAC secret used to hash tokens (WHATSAPP_APP_SECRET). */
  tokenSecret: string;
  /** Max lifetime of a session in seconds (default 300 = 5 minutes). */
  ttlSeconds: number;
}

export function configFromEnv(env: Record<string, string | undefined> = process.env): VerifyConfig {
  const ttl = Number(env.VERIFY_TTL_SECONDS ?? "300");
  return {
    businessNumber: (env.WHATSAPP_BUSINESS_NUMBER ?? "").replace(/[^\d]/g, ""),
    tokenSecret: env.WHATSAPP_APP_SECRET ?? "",
    ttlSeconds: Number.isFinite(ttl) && ttl > 0 ? Math.min(ttl, 3600) : 300,
  };
}

export interface StartResult {
  sessionId: string;
  /** Deep link the client shows / opens / encodes as a QR. */
  waLink: string;
  /** ISO timestamp of expiry. */
  expiresAt: string;
  /** Whole seconds the client can count down from. */
  ttlSeconds: number;
}

/** Builds a wa.me deep link that pre-fills the VERIFY-<token> message. */
export function buildWaLink(businessNumber: string, token: string): string {
  const text = encodeURIComponent(`VERIFY-${token}`);
  return `https://wa.me/${businessNumber}?text=${text}`;
}

/**
 * Starts a verification session: creates a random token, stores only its hash
 * with a TTL, and returns the client-facing payload.
 */
export async function startVerification(
  store: VerifyStore,
  cfg: VerifyConfig,
  now: number = Date.now(),
): Promise<StartResult> {
  if (!cfg.businessNumber) throw new Error("WHATSAPP_BUSINESS_NUMBER is not configured");
  if (!cfg.tokenSecret) throw new Error("WHATSAPP_APP_SECRET is not configured");

  const token = generateToken(16);
  const sessionId = generateToken(12); // opaque, non-secret id
  const expiresAt = now + cfg.ttlSeconds * 1000;

  const session: VerifySession = {
    sessionId,
    tokenHash: hashToken(token, cfg.tokenSecret),
    status: "pending",
    createdAt: now,
    expiresAt,
  };
  await store.create(session);

  return {
    sessionId,
    waLink: buildWaLink(cfg.businessNumber, token),
    expiresAt: new Date(expiresAt).toISOString(),
    ttlSeconds: cfg.ttlSeconds,
  };
}

export type WebhookOutcome =
  | { kind: "ignored"; reason: string }
  | { kind: "verified"; sessionId: string; phone: string }
  | { kind: "rejected"; reason: "bad_signature" | "bad_payload" };

export interface WebhookInput {
  rawBody: string;
  signatureHeader: string | undefined;
  appSecret: string;
}

/**
 * Processes one Meta webhook delivery: verifies the signature, extracts the
 * VERIFY-<token> message, and marks the matching session verified.
 *
 * Signature is checked *before* parsing. The phone that actually sent the
 * message is recorded — this proves WhatsApp-account control for that number.
 */
export async function processWebhook(
  store: VerifyStore,
  cfg: VerifyConfig,
  input: WebhookInput,
  now: number = Date.now(),
): Promise<WebhookOutcome> {
  if (!verifyHubSignature(input.rawBody, input.signatureHeader, input.appSecret)) {
    return { kind: "rejected", reason: "bad_signature" };
  }

  let payload: unknown;
  try {
    payload = JSON.parse(input.rawBody);
  } catch {
    return { kind: "rejected", reason: "bad_payload" };
  }

  const messages = parseInboundMessages(payload);
  if (messages.length === 0) return { kind: "ignored", reason: "no_text_messages" };

  for (const msg of messages) {
    const token = extractVerifyToken(msg.text);
    if (!token) continue;
    const tokenHash = hashToken(token, cfg.tokenSecret);
    const session = await store.findByTokenHash(tokenHash);
    if (!session) continue; // unknown or already-used token

    if (session.expiresAt <= now) {
      await store.markExpired(session.sessionId);
      continue;
    }
    if (session.status !== "pending") continue;

    await store.markVerified(session.sessionId, msg.from);
    return { kind: "verified", sessionId: session.sessionId, phone: msg.from };
  }

  return { kind: "ignored", reason: "no_matching_session" };
}

/** Meta's GET verification challenge. Returns the body to echo or null. */
export function buildChallenge(
  query: Record<string, string | string[] | undefined>,
  expectedVerifyToken: string,
): { ok: true; body: string } | { ok: false; reason: string } {
  const mode = first(query["hub.mode"]);
  const token = first(query["hub.verify_token"]);
  const challenge = first(query["hub.challenge"]);
  if (mode !== "subscribe") return { ok: false, reason: "bad_mode" };
  if (!expectedVerifyToken || token !== expectedVerifyToken) {
    return { ok: false, reason: "bad_token" };
  }
  if (!challenge) return { ok: false, reason: "no_challenge" };
  return { ok: true, body: challenge };
}

function first(v: string | string[] | undefined): string | undefined {
  return Array.isArray(v) ? v[0] : v;
}
