//! Microphone capture (push-to-talk) and voice playback on Linux via `cpal`
//! (PipeWire/PulseAudio/ALSA backend).
//!
//! Capture records mono 48 kHz `i16` into a shared buffer while active.
//! Playback streams mono 48 kHz `i16` from an in-memory buffer with simple
//! pause/resume/seek. All of this is optional: when no audio device is
//! available, the UI degrades gracefully.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Shared capture buffer filled by the input callback.
struct CaptureBuf {
    samples: Mutex<Vec<i16>>,
    recording: AtomicBool,
}

/// A microphone recorder. `start`/`stop` are idempotent.
pub struct Recorder {
    buf: Arc<CaptureBuf>,
    stream: Option<cpal::Stream>,
    sample_rate: u32,
}

impl Recorder {
    /// Opens the default input device and prepares to record.
    pub fn new() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("no input device")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let sample_rate = supported.sample_rate();
        let channels = supported.channels() as usize;
        let config: cpal::StreamConfig = supported.config();

        let buf = Arc::new(CaptureBuf {
            samples: Mutex::new(Vec::new()),
            recording: AtomicBool::new(false),
        });
        let cb_buf = buf.clone();
        let err_fn = |e| tracing::warn!("audio input error: {e}");

        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                config.clone(),
                move |data: &[f32], _| push_f32(&cb_buf, data, channels),
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                config.clone(),
                move |data: &[i16], _| push_i16(&cb_buf, data, channels),
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                config.clone(),
                move |data: &[u16], _| push_u16(&cb_buf, data, channels),
                err_fn,
                None,
            ),
            other => return Err(format!("unsupported sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;

        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            buf,
            stream: Some(stream),
            sample_rate,
        })
    }

    /// The device sample rate (resampled to 48 kHz on encode).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Begins capturing. Clears any previous samples.
    pub fn start(&self) {
        self.buf.samples.lock().unwrap().clear();
        self.buf.recording.store(true, Ordering::SeqCst);
    }

    /// Stops capturing and returns mono 48 kHz PCM.
    pub fn stop(&self) -> Vec<i16> {
        self.buf.recording.store(false, Ordering::SeqCst);
        let raw = std::mem::take(&mut *self.buf.samples.lock().unwrap());
        if self.sample_rate == 48_000 {
            raw
        } else {
            resample(&raw, self.sample_rate, 48_000)
        }
    }

    /// Whether capture is active.
    pub fn is_recording(&self) -> bool {
        self.buf.recording.load(Ordering::SeqCst)
    }

    /// Drops the stream.
    pub fn close(&mut self) {
        self.stream.take();
    }
}

fn push_f32(buf: &Arc<CaptureBuf>, data: &[f32], channels: usize) {
    if !buf.recording.load(Ordering::Relaxed) {
        return;
    }
    let mut s = buf.samples.lock().unwrap();
    for frame in data.chunks(channels) {
        let mono: f32 = frame.iter().sum::<f32>() / channels as f32;
        s.push((mono.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
}

fn push_i16(buf: &Arc<CaptureBuf>, data: &[i16], channels: usize) {
    if !buf.recording.load(Ordering::Relaxed) {
        return;
    }
    let mut s = buf.samples.lock().unwrap();
    for frame in data.chunks(channels) {
        let mono: i32 = frame.iter().map(|&x| x as i32).sum::<i32>() / channels as i32;
        s.push(mono as i16);
    }
}

fn push_u16(buf: &Arc<CaptureBuf>, data: &[u16], channels: usize) {
    if !buf.recording.load(Ordering::Relaxed) {
        return;
    }
    let mut s = buf.samples.lock().unwrap();
    for frame in data.chunks(channels) {
        let mono: i64 = frame.iter().map(|&x| x as i64 - 32768).sum::<i64>() / channels as i64;
        s.push(mono as i16);
    }
}

/// Linear resampling to 48 kHz.
fn resample(input: &[i16], from: u32, to: u32) -> Vec<i16> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let out_len = (input.len() as f64 * ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 / ratio;
        let idx = src as usize;
        let frac = src - idx as f64;
        let a = input.get(idx).copied().unwrap_or(0) as f64;
        let b = input.get(idx + 1).copied().unwrap_or(a as i16) as f64;
        out.push((a + (b - a) * frac) as i16);
    }
    out
}

/// Shared playback position, in samples.
struct PlayBuf {
    samples: Mutex<Vec<i16>>,
    pos: AtomicU64,
    playing: AtomicBool,
}

/// A simple in-memory PCM player.
pub struct Player {
    buf: Arc<PlayBuf>,
    stream: Option<cpal::Stream>,
    total: u64,
}

impl Player {
    /// Creates a player for `pcm` (mono 48 kHz).
    pub fn new(pcm: Vec<i16>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no output device")?;
        let config = cpal::StreamConfig {
            channels: 1,
            sample_rate: 48_000,
            buffer_size: cpal::BufferSize::Default,
        };
        let total = pcm.len() as u64;
        let buf = Arc::new(PlayBuf {
            samples: Mutex::new(pcm),
            pos: AtomicU64::new(0),
            playing: AtomicBool::new(false),
        });
        let cb = buf.clone();
        let err_fn = |e| tracing::warn!("audio output error: {e}");
        let stream = device
            .build_output_stream(
                config.clone(),
                move |data: &mut [i16], _| {
                    if !cb.playing.load(Ordering::Relaxed) {
                        for s in data.iter_mut() {
                            *s = 0;
                        }
                        return;
                    }
                    let samples = cb.samples.lock().unwrap();
                    let mut pos = cb.pos.load(Ordering::Relaxed) as usize;
                    for s in data.iter_mut() {
                        *s = samples.get(pos).copied().unwrap_or(0);
                        pos += 1;
                    }
                    if pos as u64 >= samples.len() as u64 {
                        cb.playing.store(false, Ordering::Relaxed);
                        cb.pos.store(0, Ordering::Relaxed);
                    } else {
                        cb.pos.store(pos as u64, Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            buf,
            stream: Some(stream),
            total,
        })
    }

    pub fn play(&self) {
        self.buf.playing.store(true, Ordering::SeqCst);
    }
    pub fn pause(&self) {
        self.buf.playing.store(false, Ordering::SeqCst);
    }
    pub fn toggle(&self) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }
    pub fn is_playing(&self) -> bool {
        self.buf.playing.load(Ordering::SeqCst)
    }
    /// Progress in seconds.
    pub fn position(&self) -> f32 {
        self.buf.pos.load(Ordering::Relaxed) as f32 / 48_000.0
    }
    pub fn duration(&self) -> f32 {
        self.total as f32 / 48_000.0
    }
    /// Seeks to `seconds`.
    pub fn seek(&self, seconds: f32) {
        let pos = ((seconds * 48_000.0) as u64).min(self.total);
        self.buf.pos.store(pos, Ordering::SeqCst);
    }
    pub fn close(&mut self) {
        self.stream.take();
    }
}
