# Voice synthesis & voice cloning (design)

You asked about shipping a TTS model inside the app and adding a
"train your voice → speak as me" feature. Here is the grounded design.

## The model: KingNish/Chotu-TTS-v0.3

Verified facts (from the model card + `config.json`, 2026-12-23):

| Property | Value |
| --- | --- |
| Task | Text-to-speech (English) |
| Size | **792K params**, INT8 ONNX as small as **0.95 MB** (`int8_all`), 1.28 MB `int8_mm`, 3.2 MB `fp32` |
| Output | **24 kHz mono float32**, `[-1, 1]` |
| Speed | up to ~125× realtime on one CPU core; ~5 ms time-to-first-audio |
| Runtime | **ONNX Runtime** (opset 17), also WASM; reference PyTorch `.pt` |
| Inputs | `phoneme_chunk` (int64 tokens), `voice_vec` (float `[1,224]`), plus streaming state (`enc_kv`, `dec_kv`, positions, buffers) |
| Voices | **8 built-in**, each a **`224×float32` (896 B) speaker vector** in `voices/*.bin` |
| License | **Apache-2.0** (compatible with this project) |

Two important consequences:

1. **It is phoneme-in, not text-in.** The ONNX graph consumes phoneme tokens
   (`vocab.json`, `vocab_size=179`). Text → phoneme needs a **grapheme-to-phoneme
   (G2P)** step. The official `chotu-tts` Python package does this (and picks the
   accent for `bf_*`/`bm_*` voices). Our app must ship or call a G2P.
2. **It is streaming/stateful.** You feed chunks and carry KV-cache + buffers
   between calls, which is exactly what we want for low-latency playback.

## Two features, two very different difficulties

### A. Text-to-speech in a **pickable** voice (easy, ship this first)
- "Speak this message aloud" and "read incoming messages in voice X".
- Use one of the 8 baked voice vectors. No training.
- Path: **native** runs ONNX Runtime (Rust `ort` crate) and plays 24 kHz audio;
  **web** runs the model in the browser via `onnxruntime-web` + WASM.

### B. **Your own voice** (hard — this is *voice cloning*, and Chotu alone can't do it)
Chotu-TTS v0.3 is a **fixed 8-voice** model. It does **not** contain a speaker
encoder, so you cannot feed it a raw clip and get that timbre. "Train my voice"
therefore has three realistic routes, in increasing effort:

| Route | What it does | Effort | Quality |
| --- | --- | --- | --- |
| **B1. Voice-vector fine-tune** | Fine-tune/extract a new `224-d` speaker vector for your voice using the project's PyTorch training path, then plug it in as a 9th voice. | Medium (needs a training box + a few minutes of clean audio) | Good; stays tiny |
| **B2. Blend/shift vectors** | Interpolate the 8 existing vectors toward a target recorded voice (cheap approximation). | Low | Rough — timbre drifts |
| **B3. Swap to a zero-shot cloning model** | Use a model that *clones from a reference clip* (e.g. XTTS / F5-TTS / Kokoro+voice-encoder class). | High (big models, licensing varies) | Best |

**Recommendation:** ship **A** now with Chotu (sub-1 MB, CPU, Apache-2.0 — a great
default). Offer **B1** as an opt-in "Add my voice" flow that runs on a machine
with PyTorch (local or a job you control) and produces a `.bin` speaker vector
that the app then uses like any other voice. Avoid B3 unless quality demands it.

## How it plugs into Tailglass (no protocol change)

TTS is a **local render** step. It does **not** change the wire format:

```
text message ──► TTS (local) ──► WebM/Opus voice note ──► port 103 (same as any voice note)
```

Because voice notes are already **WebM/Opus on port 103** and every client plays
them, a synthesized note is indistinguishable from a recorded one. The receiver
does not need the model. This is the key design win: **TTS rides the existing
voice-note path**.

For the native app we already have Opus/WebM muxing (`chat-core::voice`), so:

1. `chotu` produces 24 kHz f32 PCM;
2. resample 24 kHz → 48 kHz (existing `resample` helper);
3. `voice::encode_webm_opus(pcm)` → bytes;
4. send as a normal `Meta::Voice { mime: "audio/webm;codecs=opus", duration }`.

## Integration sketch (native)

```toml
# crates/chat-core/Cargo.toml (feature "tts")
ort = { version = "2", optional = true }        # ONNX Runtime
# phonemizer: e.g. `espeak-ng` via FFI, or a pure-Rust G2P crate
```

```rust
// pseudocode
let tokens = g2p::phonemes(text, "af_heart");          // int64 ids
let voice  = load_voice_vec("voices/af_heart.bin");     // [224] f32
let pcm    = chotu.run_streaming(tokens, voice)?;       // 24 kHz f32, from KV cache
let webm   = voice::encode_webm_opus(&to_48k(&pcm))?;   // existing muxer
session.send_voice(VoiceItem { mime: "audio/webm;codecs=opus", data: webm, .. });
```

## Integration sketch (web)

```js
import * as ort from "onnxruntime-web";
const sess = await ort.InferenceSession.create("/models/chotu_int8.onnx");
// feed phoneme_chunk + voice_vec + carried state buffers; read audio_chunk
// then feed to the same voice-note path (MediaRecorder is not needed — we
// already have PCM; encode with an in-page Opus encoder or send as-is).
```

Bundle only `int8_all.onnx` (≈0.95 MB) + the 8 `.bin` voices (896 B each). Total
payload added to the static site: ~1 MB.

## "Train my voice" UX (B1), concretely

1. **Record** ~30–60 s of clean speech in-app (reuse the PTT recorder).
2. **Submit** to a training job (local script today; a small GPU/CPU worker later).
   The job runs the Chotu training path to fit a new `224-d` speaker vector.
3. **Return** a `myvoice.bin` (896 B). Store it in the encrypted profile
   (see `docs/deployment.md`) so it syncs across the user's devices privately.
4. **Use** it exactly like a built-in voice: `send_voice` with that vector.

Nothing about this leaks: the speaker vector stays in the user's encrypted
profile; messages are still E2E-encrypted WireGuard streams.

## Licensing & hygiene checklist

- Chotu-TTS is **Apache-2.0** — fine to bundle; keep its NOTICE/attribution.
- Record the exact model revision + hash in `third_party/NOTICE` if bundled.
- If we add a G2P dependency (e.g. `espeak-ng` is **GPL**) prefer a permissive
  pure-Rust G2P, or invoke espeak-ng as an optional external binary (not linked),
  to keep our dual MIT/Apache licensing clean.
- Never train on, or upload, other people's voices without consent. Clone only
  your own voice by default; require explicit confirmation.

## Status

- **Designed** here; not yet implemented. Phase 1 continues to use recorded
  voice notes (already working). TTS is additive and protocol-neutral, so it can
  land without touching `chat-core`'s wire codec or the transport.
