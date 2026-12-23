//! Voice notes: Opus encoding into a WebM container that browsers can play,
//! plus decoding for local playback.
//!
//! `tailcatchat` records with `MediaRecorder`, which in Chromium produces
//! `audio/webm;codecs=opus`. To be directly playable in the browser with no
//! transcoding, we emit the same container: WebM (Matroska subset) carrying
//! Opus at 48 kHz. Local playback decodes the Opus packets back to mono PCM.
//!
//! This module is gated behind the `voice` feature so the core builds without
//! audio libraries.

use crate::events::VoiceItem;
use std::sync::Arc;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 1;
/// Opus frame duration in milliseconds. 20 ms is the reference default.
pub const FRAME_MS: u32 = 20;
pub const SAMPLES_PER_FRAME: usize = (SAMPLE_RATE as usize * FRAME_MS as usize) / 1000;

/// Encode mono 48 kHz PCM into a WebM/Opus byte stream.
#[cfg(feature = "voice")]
pub fn encode_webm_opus(pcm: &[i16]) -> anyhow::Result<Vec<u8>> {
    use opus::{Application, Channels, Encoder};
    let mut encoder = Encoder::new(SAMPLE_RATE, Channels::Mono, Application::Voip)?;
    encoder.set_bitrate(opus::Bitrate::Bits(32_000))?;

    // WebM/Matroska muxing is done by hand: a minimal EBML document with an
    // Opus track and SimpleBlocks. Browsers accept this subset.
    let mut muxer = WebmMuxer::new();
    let mut packet = vec![0u8; 4000];
    for frame in pcm.chunks(SAMPLES_PER_FRAME) {
        let mut samples = [0i16; SAMPLES_PER_FRAME];
        let n = frame.len().min(SAMPLES_PER_FRAME);
        samples[..n].copy_from_slice(&frame[..n]);
        let len = encoder.encode(&samples, &mut packet)?;
        muxer.push_packet(&packet[..len])?;
    }
    Ok(muxer.finish())
}

/// Encode mono 48 kHz PCM into Ogg/Opus (fallback container).
#[cfg(feature = "voice")]
pub fn encode_ogg_opus(pcm: &[i16]) -> anyhow::Result<Vec<u8>> {
    use opus::{Application, Channels, Encoder};
    let mut encoder = Encoder::new(SAMPLE_RATE, Channels::Mono, Application::Voip)?;
    encoder.set_bitrate(opus::Bitrate::Bits(32_000))?;
    let mut out = Vec::new();
    let mut writer = ogg::PacketWriter::new(&mut out);
    let head = opus_head()?;
    writer.write_packet(head, OPUS_SERIAL, ogg::PacketWriteEndInfo::EndPage, 0)?;
    let tags = opus_tags()?;
    writer.write_packet(tags, OPUS_SERIAL, ogg::PacketWriteEndInfo::EndPage, 0)?;
    let mut packet = vec![0u8; 4000];
    let mut granule: u64 = 0;
    let total_frames = pcm.len().div_ceil(SAMPLES_PER_FRAME);
    for (i, frame) in pcm.chunks(SAMPLES_PER_FRAME).enumerate() {
        let mut samples = [0i16; SAMPLES_PER_FRAME];
        let n = frame.len().min(SAMPLES_PER_FRAME);
        samples[..n].copy_from_slice(&frame[..n]);
        let len = encoder.encode(&samples, &mut packet)?;
        granule += SAMPLES_PER_FRAME as u64;
        let end = if i + 1 == total_frames {
            ogg::PacketWriteEndInfo::EndStream
        } else {
            ogg::PacketWriteEndInfo::NormalPacket
        };
        writer.write_packet(packet[..len].to_vec(), OPUS_SERIAL, end, granule)?;
    }
    Ok(out)
}

#[cfg(feature = "voice")]
const OPUS_SERIAL: u32 = 0x7A17_0001;

#[cfg(feature = "voice")]
fn opus_head() -> anyhow::Result<Vec<u8>> {
    let mut v = Vec::new();
    v.extend_from_slice(b"OpusHead");
    v.push(1); // version
    v.push(CHANNELS as u8);
    v.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
    v.extend_from_slice(&SAMPLE_RATE.to_le_bytes()); // input sample rate
    v.extend_from_slice(&0i16.to_le_bytes()); // output gain
    v.push(0); // channel mapping family
    Ok(v)
}

#[cfg(feature = "voice")]
fn opus_tags() -> anyhow::Result<Vec<u8>> {
    let mut v = Vec::new();
    v.extend_from_slice(b"OpusTags");
    let vendor = b"tailglass-chat";
    v.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    v.extend_from_slice(vendor);
    v.extend_from_slice(&0u32.to_le_bytes()); // no comments
    Ok(v)
}

/// Decode a WebM/Opus or Ogg/Opus byte stream into mono 48 kHz PCM for local
/// playback. Best-effort: returns `None` when the container is not understood.
#[cfg(feature = "voice")]
pub fn decode_opus_to_pcm(bytes: &[u8]) -> Option<Vec<i16>> {
    use opus::{Channels, Decoder};
    let packets = extract_opus_packets(bytes)?;
    let mut decoder = Decoder::new(SAMPLE_RATE, Channels::Mono).ok()?;
    let mut pcm = Vec::new();
    let mut buf = vec![0i16; SAMPLES_PER_FRAME * 6];
    for p in packets {
        if let Ok(n) = decoder.decode(&p, &mut buf, false) {
            pcm.extend_from_slice(&buf[..n]);
        }
    }
    (!pcm.is_empty()).then_some(pcm)
}

#[cfg(feature = "voice")]
fn extract_opus_packets(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    if bytes.starts_with(b"OggS") {
        extract_ogg_packets(bytes)
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        extract_webm_packets(bytes)
    } else {
        None
    }
}

#[cfg(feature = "voice")]
fn extract_ogg_packets(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    use ogg::PacketReader;
    let mut reader = PacketReader::new(std::io::Cursor::new(bytes));
    let mut out = Vec::new();
    while let Ok(Some(pkt)) = reader.read_packet() {
        // Skip the two header packets.
        if pkt.data.starts_with(b"OpusHead") || pkt.data.starts_with(b"OpusTags") {
            continue;
        }
        out.push(pkt.data);
    }
    Some(out)
}

#[cfg(feature = "voice")]
fn extract_webm_packets(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    // A minimal EBML reader: walk elements, collect SimpleBlock payloads.
    let mut out = Vec::new();
    walk_ebml(bytes, &mut out);
    Some(out)
}

/// Recursively scan EBML for SimpleBlock (0xA3) payloads and strip the track
/// number / timestamp header. Container-level correctness is not required for
/// playback; we only need the Opus frames.
#[cfg(feature = "voice")]
fn walk_ebml(data: &[u8], out: &mut Vec<Vec<u8>>) {
    let mut i = 0;
    while i < data.len() {
        let (id, id_len) = match read_vint_id(&data[i..]) {
            Some(v) => v,
            None => break,
        };
        i += id_len;
        let (size, size_len) = match read_vint_size(&data[i..]) {
            Some(v) => v,
            None => break,
        };
        i += size_len;
        let end = match size {
            Some(s) => (i + s).min(data.len()),
            None => data.len(), // unknown size: consume to end
        };
        let body = &data[i..end];
        match id {
            0xA3 => {
                // SimpleBlock: track number (vint), 2-byte timecode, flags, data.
                if body.len() > 4
                    && let Some((_, tn_len)) = read_vint_size(body)
                    && body.len() > tn_len + 3
                {
                    out.push(body[tn_len + 3..].to_vec());
                }
            }
            // Master elements we descend into.
            0x18538067 | 0x1F43B675 | 0xA0 | 0xAE => walk_ebml(body, out),
            _ => {}
        }
        if end <= i {
            break;
        }
        i = end;
    }
}

#[cfg(feature = "voice")]
fn read_vint_id(b: &[u8]) -> Option<(u32, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || b.len() < len {
        return None;
    }
    let mut id = 0u32;
    for &byte in &b[..len] {
        id = (id << 8) | u32::from(byte);
    }
    Some((id, len))
}

#[cfg(feature = "voice")]
fn read_vint_size(b: &[u8]) -> Option<(Option<usize>, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || b.len() < len {
        return None;
    }
    let mut value: u64 = u64::from(first) & (0xFF >> len);
    let mut all_ones = value == (0xFF >> len) as u64;
    for &byte in &b[1..len] {
        value = (value << 8) | u64::from(byte);
        if byte != 0xFF {
            all_ones = false;
        }
    }
    if all_ones {
        Some((None, len)) // unknown size
    } else {
        Some((Some(value as usize), len))
    }
}

/// A minimal WebM (Matroska) muxer carrying a single Opus track.
///
/// We write an EBML header, a Segment with Info, Tracks, and Clusters of
/// SimpleBlocks. This is the smallest document browsers accept for
/// `audio/webm;codecs=opus`.
#[cfg(feature = "voice")]
struct WebmMuxer {
    body: Vec<u8>,
    cluster: Vec<u8>,
    timecode: u16,
    frames_in_cluster: u32,
}

#[cfg(feature = "voice")]
impl WebmMuxer {
    fn new() -> Self {
        Self {
            body: Vec::new(),
            cluster: Vec::new(),
            timecode: 0,
            frames_in_cluster: 0,
        }
    }

    fn push_packet(&mut self, packet: &[u8]) -> anyhow::Result<()> {
        // SimpleBlock: track 1 (0x81), 16-bit timecode, flags 0x80 (keyframe).
        let mut block = Vec::with_capacity(4 + packet.len());
        block.push(0x81);
        block.extend_from_slice(&self.timecode.to_be_bytes());
        block.push(0x80);
        block.extend_from_slice(packet);
        write_element(&mut self.cluster, 0xA3, &block);
        self.frames_in_cluster += 1;
        self.timecode = self.timecode.wrapping_add(FRAME_MS as u16);
        Ok(())
    }

    fn finish(mut self) -> Vec<u8> {
        // Flush the cluster into the segment body.
        let cluster_time = 0u16;
        let mut cluster = Vec::new();
        write_element(&mut cluster, 0xE7, &cluster_time.to_be_bytes());
        cluster.extend_from_slice(&self.cluster);
        write_element(&mut self.body, 0x1F43B675, &cluster);

        let mut out = Vec::new();
        // EBML header.
        let mut hdr = Vec::new();
        write_element(&mut hdr, 0x4286, &1u32.to_be_bytes()); // EBMLVersion
        write_element(&mut hdr, 0x42F7, &1u32.to_be_bytes()); // EBMLReadVersion
        write_element(&mut hdr, 0x42F2, &4u32.to_be_bytes()); // EBMLMaxIDLength
        write_element(&mut hdr, 0x42F3, &8u32.to_be_bytes()); // EBMLMaxSizeLength
        write_string(&mut hdr, 0x4282, "webm"); // DocType
        write_element(&mut hdr, 0x4287, &4u32.to_be_bytes()); // DocTypeVersion
        write_element(&mut hdr, 0x4285, &2u32.to_be_bytes()); // DocTypeReadVersion
        write_element(&mut out, 0x1A45DFA3, &hdr);

        // Segment (unknown size is allowed but we know it, so write the size).
        let mut seg = Vec::new();
        // Info: TimecodeScale 1ms, Duration (ms), MuxingApp/WritingApp.
        let mut info = Vec::new();
        write_element(&mut info, 0x2AD7B1, &1_000_000u32.to_be_bytes()); // TimecodeScale
        let duration_ms = f64::from(self.timecode);
        write_element(&mut info, 0x4489, &duration_ms.to_be_bytes()); // Duration
        write_string(&mut info, 0x4D80, "tailglass-chat");
        write_string(&mut info, 0x5741, "tailglass-chat");
        write_element(&mut seg, 0x1549A966, &info);
        // Tracks: one Opus audio track, number 1.
        let mut track = Vec::new();
        write_element(&mut track, 0xD7, &1u8.to_be_bytes()); // TrackNumber
        write_element(&mut track, 0x73C5, &1u8.to_be_bytes()); // TrackUID
        write_element(&mut track, 0x83, &2u8.to_be_bytes()); // TrackType = audio
        write_string(&mut track, 0x86, "A_OPUS"); // CodecID
        let mut audio = Vec::new();
        write_element(&mut audio, 0xB5, &(SAMPLE_RATE as f64).to_be_bytes()); // SamplingFrequency
        write_element(&mut audio, 0x9F, &(CHANNELS as u8).to_be_bytes()); // Channels
        write_element(&mut track, 0xE1, &audio);
        let mut tracks = Vec::new();
        write_element(&mut tracks, 0xAE, &track);
        write_element(&mut seg, 0x1654AE6B, &tracks);
        // Cluster(s) were appended to self.body.
        seg.extend_from_slice(&self.body);
        write_element(&mut out, 0x18538067, &seg);
        out
    }
}

/// Writes an EBML element with a known size.
#[cfg(feature = "voice")]
fn write_element(out: &mut Vec<u8>, id: u32, body: &[u8]) {
    write_id(out, id);
    write_size(out, body.len() as u64);
    out.extend_from_slice(body);
}

#[cfg(feature = "voice")]
fn write_string(out: &mut Vec<u8>, id: u32, s: &str) {
    write_element(out, id, s.as_bytes());
}

#[cfg(feature = "voice")]
fn write_id(out: &mut Vec<u8>, id: u32) {
    let bytes = id.to_be_bytes();
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(3);
    out.extend_from_slice(&bytes[start..]);
}

#[cfg(feature = "voice")]
fn write_size(out: &mut Vec<u8>, size: u64) {
    // Choose the smallest length whose marker bit fits.
    for len in 1..=8 {
        let max = (1u64 << (7 * len)) - 1;
        if size < max {
            let marker = 1u64 << (7 * len);
            let value = size | marker;
            let bytes = value.to_be_bytes();
            out.extend_from_slice(&bytes[8 - len..]);
            return;
        }
    }
    // Fall back to 8 bytes.
    out.extend_from_slice(&size.to_be_bytes());
}

/// Build a [`VoiceItem`] from raw PCM, encoding to WebM/Opus.
#[cfg(feature = "voice")]
pub fn voice_from_pcm(pcm: &[i16], duration_secs: u32) -> anyhow::Result<VoiceItem> {
    let data = encode_webm_opus(pcm)?;
    Ok(VoiceItem {
        mime: "audio/webm;codecs=opus".to_owned(),
        duration: duration_secs.max(1),
        data: Arc::new(data),
        pcm: Some(Arc::new(pcm.to_vec())),
    })
}

/// Build a [`VoiceItem`] from already-encoded WebM/Opus bytes (e.g. from the
/// browser), decoding PCM for local playback when possible.
///
/// Available with or without the `voice` feature; without it, no PCM decode is
/// attempted (the encoded bytes are still stored and can be saved/forwarded).
pub fn voice_from_encoded(mime: &str, duration: u32, data: Vec<u8>) -> VoiceItem {
    #[cfg(feature = "voice")]
    let pcm = decode_opus_to_pcm(&data).map(Arc::new);
    #[cfg(not(feature = "voice"))]
    let pcm = None;
    VoiceItem {
        mime: mime.to_owned(),
        duration: duration.max(1),
        data: Arc::new(data),
        pcm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "voice")]
    fn tone(secs: f32) -> Vec<i16> {
        let n = (SAMPLE_RATE as f32 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16
            })
            .collect()
    }

    #[cfg(feature = "voice")]
    #[test]
    fn webm_round_trip() {
        let pcm = tone(0.5);
        let webm = encode_webm_opus(&pcm).unwrap();
        assert!(webm.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]), "EBML magic");
        let decoded = decode_opus_to_pcm(&webm).expect("decode webm");
        // Decoded length is close to input (Opus adds a little delay).
        let diff = (decoded.len() as i64 - pcm.len() as i64).abs();
        assert!(
            diff < SAMPLES_PER_FRAME as i64 * 6,
            "len {} vs {}",
            decoded.len(),
            pcm.len()
        );
    }

    #[cfg(feature = "voice")]
    #[test]
    fn ogg_round_trip() {
        let pcm = tone(0.3);
        let ogg = encode_ogg_opus(&pcm).unwrap();
        assert!(ogg.starts_with(b"OggS"));
        let decoded = decode_opus_to_pcm(&ogg).expect("decode ogg");
        assert!(!decoded.is_empty());
    }

    #[cfg(feature = "voice")]
    #[test]
    fn voice_item_from_pcm() {
        let pcm = tone(0.2);
        let item = voice_from_pcm(&pcm, 1).unwrap();
        assert_eq!(item.mime, "audio/webm;codecs=opus");
        assert_eq!(item.duration, 1);
        assert!(item.pcm.is_some());
    }
}
