# Tailglass Chat — UI/UX Review & Animation Improvement Guide

Scope: web client (`web/src/app.js`, `web/style.css`, `web/index.html`), native
eframe client (`crates/chat-ui-eframe`). Source review only — nothing was built or
run. (The native rust-glass client `crates/chat-ui` covered by the original
review has since been removed.)

## Surfaces today

| Surface | Tech | Animation today | GPU raster | Verdict |
| --- | --- | --- | --- | --- |
| Web | Vanilla JS + CSS, Rust→WASM chat engine, Vite | CSS keyframes: message fade/slide, onboarding SVG draw, toasts, drawer | No (DOM/CSS) | Best design tokens; motion is shallow |
| Native eframe (`tailglass-chat-egui`) | eframe 0.37 + wgpu + egui_glass | Message enter fade/slide (latest item only), animated tab indicator, toggle, sheet, toast | Yes (wgpu) | Best foundation; motion is minimal |

The design system itself is solid on all surfaces: dark palette, consistent
radii, one accent, `reduce_motion` / `prefers-reduced-motion` respected.
The problem is **motion depth**: elements appear, but almost nothing *moves*.

## What is missing vs. the Vibe desktop feel

1. **Layout animation** — when a message arrives, messages below it should
   *slide* into place (FLIP-style). Today the web jumps (`scrollIntoView`) and
   eframe snaps (`ScrollArea::stick_to_bottom`).
2. **Per-message spring enter** — eframe animates only the single latest item
   (`latest_item` in `crates/chat-ui-eframe/src/main.rs`) with a plain
   fade + 8px slide. Web uses one generic `msgIn` for both directions.
3. **Typing indicator** — absent everywhere. Note: the `TCH1` wire protocol has
   no typing meta type, so this is either a local affordance or a future
   protocol extension. Do not fake it with invented peer activity.
4. **Animated delivery ticks** — "sending → sent" is plain text on every
   surface. Should be a spinner → drawn checkmark → error shake.
5. **Presence animation** — the connection dot is mostly static. Web has
   `connectedPop` / `connectPulse`; eframe has nothing. Should pulse while
   connecting, pop on connect, glow when live.

## Improvement guide

### Phase 1 — Native eframe (biggest native win; wgpu already rasterizes)

- **Per-item spring enter.** Replace the `latest_item` hack with a per-item
  animation clock keyed by item id (`ctx.animate_value_with_time` or an
  `Instant` map + `cubic_out`), ~220ms.
- **FLIP layout animation.** Record each visible item's `id → y` before a
  snapshot change; after, apply a decaying `TSTransform` offset so the thread
  glides when a message is inserted.
- **Smooth scroll.** Lerp the `ScrollArea` offset toward the target instead of
  `stick_to_bottom` snapping; `request_repaint_after(16ms)` while animating.
- **Typing indicator widget** (only with a real signal — see above).
- **Animated status dot** — pulse ring for `Bootstrapping`, one-shot scale pop
  on `DirectUdp` / `Relayed`.
- **Delivery ticks** — painted check that draws itself on `Sent`; replace the
  text status in `format_meta`.

### Phase 2 — Web client (make it visually superior to native)

Web-only advantages to exploit: real `backdrop-filter` glass, 60fps
CSS/WAAPI animation, gradients, ambient background.

- **Ambient animated backdrop** — slow-drifting radial-gradient blobs behind
  the app (`body::before/::after`, 26–34s alternate drift).
- **Glassmorphism** — `backdrop-filter: blur() saturate()` on sidebar, header,
  composer, sheets, toasts, pills.
- **Message bubbles** — gradient accent for own messages, translucent surface
  for peer messages, 18px radii with a 6px tail corner.
- **Spring, direction-aware entry** — own messages enter from the right,
  peer's from the left: `cubic-bezier(0.3, 1.35, 0.5, 1)`, ~260ms.
- **FLIP layout animation** — WAAPI `element.animate()` glide for existing
  messages on append; skip under reduced motion.
- **Scroll behavior** — instant stick-to-bottom on new messages (let FLIP
  provide the glide); smooth scroll for the "new message" pill.
- **Animated delivery ticks** — spinner while sending, SVG check with
  `stroke-dashoffset` draw on sent, shake on failed.
- **Polish** — glowing focus rings, gradient send button with hover lift,
  status dot glow, custom timeline scrollbar, hover-to-copy on text messages,
  floating empty-state icon.

A ready-to-paste execution brief for this phase lives in
[`web-visual-improvement-prompt.md`](./web-visual-improvement-prompt.md).

### Phase 3 — Consolidate (done)

The rust-glass `chat-ui` binary had zero animation and duplicated the settings
schema. It has been **removed**; `chat-ui-eframe` (`tailglass-chat-egui`) is now
the only native client, so no port or deprecation is needed.

## Optional: React for the web client

Using React for the web would unlock the community component ecosystem
(shadcn/ui, Radix primitives) and animation libraries (Framer Motion), and
make the timeline/composer easier to maintain. Tradeoffs:

- Rewrites the current vanilla DOM layer (`app.js`, ~1130 lines of imperative
  DOM code) — the WASM chat engine, auth, and session logic stay as they are.
- Larger bundle and build complexity; loses the current zero-dependency
  footprint (Vite is already the only dev dependency).
- Does **not** require giving up the JS web client — React would still be
  served as the same static Vercel site.

If chosen, prefer an incremental strangler approach: new visual components in
React, existing engine/auth glue untouched. The web visual improvement prompt
is written to allow either path.

## Suggested order

1. Web visual upgrade (Phase 2) — highest visible payoff, lowest risk.
2. eframe FLIP + smooth scroll + per-item spring enter (Phase 1a–c).
3. Typing indicator + status dot pulse + delivery ticks (Phase 1d–f).
4. ~~Deprecate rust-glass UI (Phase 3)~~ — done: the rust-glass client was removed.
