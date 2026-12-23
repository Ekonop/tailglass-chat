// Extracts the inbound text + sender from a WhatsApp Cloud API webhook payload.
//
// Shape (abridged):
//   entry[].changes[].value.messages[] = { from, id, timestamp, type, text?{body} }
// We only care about free-form text messages (the user sending VERIFY-<token>).

export interface InboundMessage {
  /** Sender's WhatsApp ID, usually a phone number in E.164 digits (no +). */
  from: string;
  /** Message body text, trimmed. */
  text: string;
  /** Meta message id, for de-duplication. */
  id: string;
}

/** Returns every text message in a webhook payload (usually 0 or 1). */
export function parseInboundMessages(payload: unknown): InboundMessage[] {
  const out: InboundMessage[] = [];
  if (!payload || typeof payload !== "object") return out;
  const entry = (payload as Record<string, unknown>).entry;
  if (!Array.isArray(entry)) return out;

  for (const e of entry) {
    const changes = e && typeof e === "object" ? (e as Record<string, unknown>).changes : undefined;
    if (!Array.isArray(changes)) continue;
    for (const change of changes) {
      const value = change && typeof change === "object" ? (change as Record<string, unknown>).value : undefined;
      if (!value || typeof value !== "object") continue;
      const messages = (value as Record<string, unknown>).messages;
      if (!Array.isArray(messages)) continue;
      for (const m of messages) {
        if (!m || typeof m !== "object") continue;
        const msg = m as Record<string, unknown>;
        const from = typeof msg.from === "string" ? msg.from : "";
        const id = typeof msg.id === "string" ? msg.id : "";
        const type = typeof msg.type === "string" ? msg.type : "";
        if (!from) continue;
        if (type === "text") {
          const text = msg.text && typeof msg.text === "object"
            ? String((msg.text as Record<string, unknown>).body ?? "")
            : "";
          if (text) out.push({ from, text: text.trim(), id });
        }
      }
    }
  }
  return out;
}

const VERIFY_RE = /^VERIFY-([0-9A-Z]{6,64})$/i;

/** Pulls the token out of a `VERIFY-<token>` message, or null. */
export function extractVerifyToken(text: string): string | null {
  const m = VERIFY_RE.exec(text.trim());
  return m ? m[1].toUpperCase() : null;
}
