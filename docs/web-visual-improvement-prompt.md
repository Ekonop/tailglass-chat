# Web Visual Improvement Prompt

Copy-paste brief for a coding agent. Goal: make the **web client visually
superior to the native desktop app** without changing any behavior.

```text
You are improving the web client of Tailglass Chat, an encrypted P2P chat.

PROJECT: /home/vansh/Projects/tailglass-chat
WEB ROOT: web/
  - web/index.html      — app shell (onboarding, sidebar, chat, modals)
  - web/style.css       — design tokens + all styling (edit freely)
  - web/src/app.js      — imperative DOM logic (edit only the rendering parts)
  - web/pkg/            — Rust→WASM chat engine (DO NOT TOUCH)

GOAL
Make the web client look and feel more premium than the native eframe desktop
app, using web-only capabilities: backdrop-filter glass, gradients, ambient
animation, and spring physics. Pure visual/motion upgrade — NO behavior changes.

HARD CONSTRAINTS
- Do not modify the chat engine, WASM bindings, auth, profiles, settings
  persistence, or any network/session logic in app.js.
- Keep message rendering XSS-safe (textContent, never innerHTML with user data).
- Respect prefers-reduced-motion: disable ambient drift, FLIP, and spring
  entry; keep everything instantly readable. The existing reduced-motion
  block at the end of style.css already kills CSS animations globally —
  extend the JS side with matchMedia("(prefers-reduced-motion: reduce)").
- Keep the existing design tokens (colors, radii, spacing) in :root; add to
  them, don't replace them.
- No new runtime dependencies are required. If you judge React + a component
  library (shadcn/ui, Radix) + Framer Motion would materially improve the
  result, you MAY migrate the DOM layer to React — but the WASM engine, auth,
  and session logic must remain untouched and the site must still build as
  static files. Otherwise keep the vanilla JS structure.

VISUAL REQUIREMENTS
1. Ambient backdrop: two fixed, pointer-events-none gradient blobs behind the
   app (body::before / body::after, negative z-index), accent/info colors at
   low opacity, slow alternate drift (26s and 34s). Make .app and .onboarding
   backgrounds transparent/translucent so the ambient layer shows through.
2. Glassmorphism: backdrop-filter: blur(24px) saturate(1.4) with translucent
   backgrounds on .sidebar, .chat-head, .composer, .sheet, .settings-sheet,
   .toast, .status-pill, .new-msg-pill, .ob-stage.
3. Message bubbles: 18px radius with 6px tail corner. Own messages: gradient
   linear-gradient(135deg, var(--accent), var(--accent-hover)) + soft accent
   shadow. Peer messages: translucent surface + border. Hover: shadow/border
   lift only (do not transform — it conflicts with entry animations).
4. Buttons/inputs: .btn.primary gets the accent gradient + soft shadow +
   hover lift. Inputs/textarea focus: accent border + 3px accent glow ring.
5. Timeline scrollbar: thin, rounded, themed (webkit + scrollbar-width).
6. Empty state icon: gentle float animation (translateY ±6px, 5s).
7. Status dots: soft glow (box-shadow) for ok/info states.

MOTION REQUIREMENTS
1. Spring entry, direction-aware: .msg.mine enters from the right,
   .msg.theirs from the left — translateX(±28px) scale(0.96) → rest,
   opacity 0 → 1, duration ~260ms, easing cubic-bezier(0.3, 1.35, 0.5, 1)
   (slight overshoot). Replace the current generic msgIn keyframes.
2. FLIP layout animation in app.js: before appending a message, record the
   top of every existing .msg; after append, for each whose position shifted,
   play el.animate([{transform: translateY(delta)}, {transform: none}],
   {duration: 240, easing: cubic-bezier(0.22, 1, 0.36, 1)}). Skip entirely
   under reduced motion. Apply in addMessage() and system().
3. Scrolling: on new messages that stick to bottom, scroll instantly
   (behavior: "auto") and let FLIP provide the glide. Keep behavior: "smooth"
   for the new-msg-pill click. Never fight FLIP with a simultaneous smooth
   scroll — measure FLIP deltas before scrolling.
4. Delivery ticks in the .meta line: restructure meta into a text span + a
   fixed 14px icon span. sending → .mini-spinner (CSS border spinner);
   sent → inline SVG check with class tick-path (stroke-dasharray 22,
   dashoffset 22 → 0, 240ms draw, 80ms delay); failed → SVG error icon with
   a 300ms shake. Only re-render the icon when the status actually changes.
   Do NOT invent read receipts — the protocol only knows sending/sent/failed.
5. Hover-to-copy on text messages: a small absolutely-positioned copy button
   (24px, top -10px, outside the bubble: left -32px for mine, right -32px for
   theirs), opacity 0 → 1 on .msg:hover / :focus-visible. Copies via
   navigator.clipboard + toast("Copied", "ok"). Hide under (hover: none).

ACCEPTANCE CRITERIA
- npm run build:web (vite build) passes with no errors.
- Onboarding, chat, settings, and QR modal all render with the new glass
  surfaces; ambient blobs are visible behind translucent regions.
- Sending a message shows spinner → drawn checkmark; failure shows the error
  icon + shake. Peer messages show no tick.
- With several messages in the timeline, appending one glides the others
  into place (FLIP) and the new bubble springs in from its side.
- prefers-reduced-motion: reduce → no ambient drift, no FLIP, no spring
  entry; all content still appears immediately.
- No console errors; no layout shift or overlap of the copy button with
  neighboring bubbles.

VERIFY BEFORE FINISHING
- Run the build. If you can, open the dev/preview server and check the
  onboarding screen and one conversation end to end. Report exactly what you
  verified and what you could not.
```
