// Minimal runtime-agnostic HTTP request/response types plus helpers that work
// with Vercel's Node functions and with a plain Node http adapter (for tests).
export interface Req {
  method?: string;
  query: Record<string, string | string[] | undefined>;
  headers: Record<string, string | string[] | undefined>;
  body: string;
  url?: string;
}

export interface Res {
  status(code: number): Res;
  setHeader(name: string, value: string | string[]): Res;
  json(obj: unknown): void;
  send(body: string): void;
  end(): void;
  write?(chunk: string): boolean | void;
  flushHeaders?(): void;
}

export function getHeader(req: Req, name: string): string | undefined {
  const v = req.headers[name.toLowerCase()];
  return Array.isArray(v) ? v[0] : v;
}

/** Reads the raw request body as a UTF-8 string (needed for HMAC). */
export async function readRawBody(req: Req & { rawBody?: string; on?: unknown }): Promise<string> {
  if (typeof req.rawBody === "string") return req.rawBody;
  if (typeof req.body === "string") return req.body;
  // Some adapters expose a stream.
  const stream = req as unknown as AsyncIterable<Uint8Array>;
  if (stream && typeof (stream as AsyncIterable<Uint8Array>)[Symbol.asyncIterator] === "function") {
    const chunks: Uint8Array[] = [];
    for await (const c of stream) chunks.push(c);
    return Buffer.concat(chunks.map((c) => Buffer.from(c))).toString("utf8");
  }
  return "";
}

/** Parses a JSON request body from either a pre-parsed object or raw string. */
export async function parseJsonBody(
  req: Req & { rawBody?: string; on?: unknown },
): Promise<Record<string, unknown> | null> {
  const b: unknown = req.body;
  if (b && typeof b === "object" && !Array.isArray(b)) {
    return b as Record<string, unknown>;
  }
  const raw = await readRawBody(req);
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}
