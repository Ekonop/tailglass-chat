// Integration test: drives the real Vercel handlers through a tiny Node HTTP
// adapter, exercising start -> webhook POST -> status + SSE transition.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

import startHandler from "../verify/start.ts";
import webhookHandler from "../verify/webhook.ts";
import statusHandler from "../verify/status/[sessionId].ts";
import streamHandler from "../verify/stream/[sessionId].ts";
import { signHubPayload } from "./crypto.ts";
import type { Req, Res } from "./http.ts";

const SECRET = "it-app-secret";

// Configure env for the handlers.
process.env.WHATSAPP_BUSINESS_NUMBER = "15551234567";
process.env.WHATSAPP_APP_SECRET = SECRET;
process.env.WHATSAPP_WEBHOOK_VERIFY_TOKEN = "verify-me";
process.env.VERIFY_TTL_SECONDS = "300";
delete process.env.DATABASE_URL; // use in-memory

type Handler = (req: Req, res: Res) => Promise<void> | void;

/** Builds a Node request listener that adapts to our Req/Res shape. */
function adapt(handler: Handler, route: (url: URL) => Record<string, string>) {
  return async (nodeReq: import("node:http").IncomingMessage, nodeRes: import("node:http").ServerResponse) => {
    const url = new URL(nodeReq.url ?? "/", "http://localhost");
    const query: Record<string, string> = {};
    url.searchParams.forEach((v, k) => (query[k] = v));
    const extra = route(url);
    Object.assign(query, extra);

    const chunks: Buffer[] = [];
    for await (const c of nodeReq) chunks.push(c as Buffer);
    const body = Buffer.concat(chunks).toString("utf8");

    const res: Res = {
      status(code) {
        nodeRes.statusCode = code;
        return res;
      },
      setHeader(n, v) {
        nodeRes.setHeader(n, v as string);
        return res;
      },
      json(obj) {
        nodeRes.setHeader("content-type", "application/json");
        nodeRes.end(JSON.stringify(obj));
      },
      send(b) {
        nodeRes.end(b);
      },
      end() {
        nodeRes.end();
      },
      write(chunk) {
        return nodeRes.write(chunk);
      },
      flushHeaders() {
        nodeRes.flushHeaders();
      },
    };

    const req: Req = {
      method: nodeReq.method,
      query,
      headers: nodeReq.headers as Record<string, string | string[] | undefined>,
      body,
      url: nodeReq.url,
    };
    await handler(req, res);
  };
}

function listen(handler: Handler, route: (url: URL) => Record<string, string> = () => ({})): Promise<{ url: string; close: () => void }> {
  const server = createServer(adapt(handler, route));
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as AddressInfo;
      resolve({ url: `http://127.0.0.1:${port}`, close: () => server.close() });
    });
  });
}

/** Route `/:id` from the last path segment. */
const lastSegment = (url: URL) => ({ sessionId: url.pathname.split("/").filter(Boolean).pop() ?? "" });

test("handlers: start -> webhook -> status verifies", async () => {
  const start = await listen(startHandler);
  const hook = await listen(webhookHandler);
  const status = await listen(statusHandler, lastSegment);
  try {
    // 1. start
    const sres = await fetch(`${start.url}/api/verify/start`, { method: "POST" });
    assert.equal(sres.status, 200);
    const s = (await sres.json()) as { sessionId: string; waLink: string };
    assert.ok(s.sessionId);
    assert.ok(s.waLink.startsWith("https://wa.me/15551234567?text=VERIFY-"));

    const token = decodeURIComponent(s.waLink).split("VERIFY-")[1];

    // 2. status before webhook = pending
    const before = (await (await fetch(`${status.url}/x/${s.sessionId}`)).json()) as { status: string };
    assert.equal(before.status, "pending");

    // 3. signed webhook
    const payload = JSON.stringify({
      entry: [{ changes: [{ value: { messages: [{ from: "15550009999", id: "1", type: "text", text: { body: `VERIFY-${token}` } }] } }] }],
    });
    const sig = signHubPayload(payload, SECRET);
    const wres = await fetch(`${hook.url}/api/verify/webhook`, {
      method: "POST",
      headers: { "x-hub-signature-256": sig, "content-type": "application/json" },
      body: payload,
    });
    assert.equal(wres.status, 200);

    // 4. status after webhook = verified
    const after = (await (await fetch(`${status.url}/x/${s.sessionId}`)).json()) as { status: string };
    assert.equal(after.status, "verified");
  } finally {
    start.close();
    hook.close();
    status.close();
  }
});

test("handlers: unsigned webhook is rejected with 401", async () => {
  const hook = await listen(webhookHandler);
  try {
    const res = await fetch(`${hook.url}/api/verify/webhook`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ entry: [] }),
    });
    assert.equal(res.status, 401);
  } finally {
    hook.close();
  }
});

test("handlers: GET challenge echoes when verify token matches", async () => {
  const hook = await listen(webhookHandler);
  try {
    const ok = await fetch(
      `${hook.url}/api/verify/webhook?hub.mode=subscribe&hub.verify_token=verify-me&hub.challenge=42`,
    );
    assert.equal(ok.status, 200);
    assert.equal(await ok.text(), "42");

    const bad = await fetch(`${hook.url}/api/verify/webhook?hub.mode=subscribe&hub.verify_token=nope&hub.challenge=42`);
    assert.equal(bad.status, 403);
  } finally {
    hook.close();
  }
});

test("handlers: SSE stream emits status and finishes on verify", async () => {
  const start = await listen(startHandler);
  const hook = await listen(webhookHandler);
  const stream = await listen(streamHandler, lastSegment);
  try {
    const s = (await (await fetch(`${start.url}/api/verify/start`, { method: "POST" })).json()) as {
      sessionId: string;
      waLink: string;
    };
    const token = decodeURIComponent(s.waLink).split("VERIFY-")[1];

    // Open the stream and read events.
    const ac = new AbortController();
    const sres = await fetch(`${stream.url}/x/${s.sessionId}`, { signal: ac.signal });
    assert.equal(sres.status, 200);
    const reader = sres.body!.getReader();
    const decoder = new TextDecoder();

    // Kick off the webhook shortly after the stream opens.
    setTimeout(() => {
      const payload = JSON.stringify({
        entry: [{ changes: [{ value: { messages: [{ from: "15550009999", id: "2", type: "text", text: { body: `VERIFY-${token}` } }] } }] }],
      });
      const sig = signHubPayload(payload, SECRET);
      fetch(`${hook.url}/api/verify/webhook`, {
        method: "POST",
        headers: { "x-hub-signature-256": sig },
        body: payload,
      }).catch(() => {});
    }, 300);

    let text = "";
    const deadline = Date.now() + 8000;
    while (Date.now() < deadline) {
      const { value, done } = await reader.read();
      if (done) break;
      text += decoder.decode(value);
      if (text.includes('"status":"verified"')) break;
    }
    ac.abort();
    assert.match(text, /event: status/);
    assert.match(text, /"status":"verified"/);
  } finally {
    start.close();
    hook.close();
    stream.close();
  }
});
