//! Tailcatchat wire codec.
//!
//! Every chat item travels in its own Tailcat TCP stream carrying one envelope:
//!
//! ```text
//! offset 0   : magic "TCH1"                (4 bytes)
//! offset 4   : header length               (4 bytes, big-endian u32)
//! offset 8   : JSON metadata               (header length bytes, UTF-8)
//! offset 8+N : payload                     (rest of the stream)
//! ```
//!
//! This mirrors `packEnvelope`/`unpackEnvelope` in tailcatchat's `web/app.js`
//! exactly, including the `{ ...meta, v: 1 }` metadata shape. JSON field order
//! is not significant to the receiver (it uses `JSON.parse`), but we emit the
//! same order the reference does so fixtures stay byte-comparable.

use serde_json::Value;

pub const MAGIC: [u8; 4] = *b"TCH1";

/// Legacy raw Tailcat port: plain text or file bytes, no envelope.
pub const LEGACY_PORT: u16 = 1;
/// Peer handshake and WebRTC signaling.
pub const CONTROL_PORT: u16 = 100;
/// Text messages.
pub const CHAT_PORT: u16 = 101;
/// File transfers.
pub const FILE_PORT: u16 = 102;
/// Voice notes.
pub const VOICE_PORT: u16 = 103;

/// The fixed `v` field of the envelope metadata.
pub const VERSION: u8 = 1;

/// Inbound size bounds. A peer that exceeds these is rejected rather than
/// allowed to exhaust memory.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum JSON metadata length in bytes.
    pub max_header: usize,
    /// Maximum text message length in bytes.
    pub max_text: usize,
    /// Maximum file payload length in bytes.
    pub max_file: usize,
    /// Maximum voice note payload length in bytes.
    pub max_voice: usize,
    /// Maximum voice note duration in seconds.
    pub max_voice_duration: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_header: 64 * 1024,
            max_text: 1024 * 1024,
            max_file: 100 * 1024 * 1024,
            max_voice: 16 * 1024 * 1024,
            max_voice_duration: 300,
        }
    }
}

/// The metadata of one envelope, plus which port it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum Meta {
    /// Port 101: a UTF-8 text message.
    Text,
    /// Port 102: a file with a display name and MIME type.
    File { name: String, mime: String },
    /// Port 103: a voice note with a MIME type and duration in seconds.
    Voice { mime: String, duration: u32 },
    /// Port 100: handshake carrying the sender's listener address.
    Hello { reply_to: String },
    /// Port 100: typing indicator (`typing: true/false`), ephemeral.
    Typing { typing: bool },
    /// Port 100: WebRTC offer (Phase 2).
    RtcOffer { mode: String, description: Value },
    /// Port 100: WebRTC answer (Phase 2).
    RtcAnswer { description: Value },
    /// Port 100: WebRTC hangup (Phase 2).
    RtcHangup,
}

impl Meta {
    /// The Tailcat port this metadata is carried on.
    pub fn port(&self) -> u16 {
        match self {
            Meta::Text => CHAT_PORT,
            Meta::File { .. } => FILE_PORT,
            Meta::Voice { .. } => VOICE_PORT,
            Meta::Hello { .. }
            | Meta::Typing { .. }
            | Meta::RtcOffer { .. }
            | Meta::RtcAnswer { .. }
            | Meta::RtcHangup => CONTROL_PORT,
        }
    }

    /// A short type name, matching the reference `type` field.
    pub fn type_name(&self) -> &'static str {
        match self {
            Meta::Text => "text",
            Meta::File { .. } => "file",
            Meta::Voice { .. } => "voice",
            Meta::Hello { .. } => "hello",
            Meta::Typing { .. } => "typing",
            Meta::RtcOffer { .. } => "rtc-offer",
            Meta::RtcAnswer { .. } => "rtc-answer",
            Meta::RtcHangup => "rtc-hangup",
        }
    }
}

/// A decode failure.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("not a Tailcatchat message")]
    BadMagic,
    #[error("message is too short for a header")]
    TooShort,
    #[error("invalid message header")]
    BadLength,
    #[error("message header exceeds the {0} byte limit")]
    HeaderTooLarge(usize),
    #[error("metadata is not valid JSON: {0}")]
    BadJson(#[from] serde_json::Error),
    #[error("metadata has no string `type`")]
    MissingType,
    #[error("unknown message type `{0}`")]
    UnknownType(String),
    #[error("message type `{0}` requires field `{1}`")]
    MissingField(&'static str, &'static str),
    #[error("payload of {got} bytes exceeds the {max} byte limit")]
    PayloadTooLarge { got: usize, max: usize },
    #[error("voice duration {got}s exceeds the {max}s limit")]
    DurationTooLong { got: u32, max: u32 },
}

fn json_string(s: &str) -> String {
    // serde_json escapes correctly and never fails for a &str.
    serde_json::to_string(s).expect("string serialization is infallible")
}

/// Encodes one envelope. Field order matches tailcatchat's `JSON.stringify`.
pub fn encode(meta: &Meta, payload: &[u8]) -> Vec<u8> {
    let json = match meta {
        Meta::Text => format!(r#"{{"type":"text","v":{VERSION}}}"#),
        Meta::File { name, mime } => format!(
            r#"{{"type":"file","name":{},"mime":{},"v":{VERSION}}}"#,
            json_string(name),
            json_string(mime)
        ),
        Meta::Voice { mime, duration } => format!(
            r#"{{"type":"voice","mime":{},"duration":{duration},"v":{VERSION}}}"#,
            json_string(mime)
        ),
        Meta::Hello { reply_to } => format!(
            r#"{{"type":"hello","replyTo":{},"v":{VERSION}}}"#,
            json_string(reply_to)
        ),
        Meta::Typing { typing } => {
            format!(r#"{{"type":"typing","typing":{typing},"v":{VERSION}}}"#,)
        }
        Meta::RtcOffer { mode, description } => format!(
            r#"{{"type":"rtc-offer","mode":{},"description":{},"v":{VERSION}}}"#,
            json_string(mode),
            description
        ),
        Meta::RtcAnswer { description } => format!(
            r#"{{"type":"rtc-answer","description":{},"v":{VERSION}}}"#,
            description
        ),
        Meta::RtcHangup => format!(r#"{{"type":"rtc-hangup","v":{VERSION}}}"#),
    };
    let bytes = json.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len() + payload.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out.extend_from_slice(payload);
    out
}

/// Decodes one envelope, enforcing `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<(Meta, Vec<u8>), WireError> {
    if bytes.len() < 8 {
        return Err(WireError::TooShort);
    }
    if bytes[0..4] != MAGIC {
        return Err(WireError::BadMagic);
    }
    let len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if len > bytes.len() - 8 {
        return Err(WireError::BadLength);
    }
    if len > limits.max_header {
        return Err(WireError::HeaderTooLarge(limits.max_header));
    }
    let meta: Value = serde_json::from_slice(&bytes[8..8 + len])?;
    let payload = bytes[8 + len..].to_vec();
    let meta = meta_from_value(&meta, limits)?;
    let max = match &meta {
        Meta::Text => limits.max_text,
        Meta::File { .. } => limits.max_file,
        Meta::Voice { .. } => limits.max_voice,
        _ => limits.max_header,
    };
    if payload.len() > max {
        return Err(WireError::PayloadTooLarge {
            got: payload.len(),
            max,
        });
    }
    Ok((meta, payload))
}

fn str_field<'a>(v: &'a Value, name: &'static str) -> Result<&'a str, WireError> {
    v.get(name)
        .and_then(Value::as_str)
        .ok_or(WireError::MissingField(name, "string"))
}

fn meta_from_value(v: &Value, limits: &Limits) -> Result<Meta, WireError> {
    let ty = v
        .get("type")
        .and_then(Value::as_str)
        .ok_or(WireError::MissingType)?;
    Ok(match ty {
        "text" => Meta::Text,
        "file" => Meta::File {
            name: str_field(v, "name")?.to_owned(),
            mime: str_field(v, "mime")?.to_owned(),
        },
        "voice" => {
            let duration = v
                .get("duration")
                .and_then(Value::as_u64)
                .ok_or(WireError::MissingField("voice", "duration"))?
                .min(u64::from(u32::MAX)) as u32;
            if duration > limits.max_voice_duration {
                return Err(WireError::DurationTooLong {
                    got: duration,
                    max: limits.max_voice_duration,
                });
            }
            Meta::Voice {
                mime: str_field(v, "mime")?.to_owned(),
                duration,
            }
        }
        "hello" => Meta::Hello {
            reply_to: str_field(v, "replyTo")?.to_owned(),
        },
        "typing" => Meta::Typing {
            typing: v
                .get("typing")
                .and_then(Value::as_bool)
                .ok_or(WireError::MissingField("typing", "bool"))?,
        },
        "rtc-offer" => Meta::RtcOffer {
            mode: str_field(v, "mode")?.to_owned(),
            description: v.get("description").cloned().unwrap_or(Value::Null),
        },
        "rtc-answer" => Meta::RtcAnswer {
            description: v.get("description").cloned().unwrap_or(Value::Null),
        },
        "rtc-hangup" => Meta::RtcHangup,
        other => return Err(WireError::UnknownType(other.to_owned())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::default()
    }

    #[test]
    fn text_matches_reference_bytes() {
        // Exact output of packEnvelope({type:"text"}, <payload>) in app.js.
        let wire = encode(&Meta::Text, b"hello");
        let json = br#"{"type":"text","v":1}"#;
        let mut expected = Vec::new();
        expected.extend_from_slice(b"TCH1");
        expected.extend_from_slice(&(json.len() as u32).to_be_bytes());
        expected.extend_from_slice(json);
        expected.extend_from_slice(b"hello");
        assert_eq!(wire, expected);
    }

    #[test]
    fn file_matches_reference_bytes() {
        let wire = encode(
            &Meta::File {
                name: "a.png".into(),
                mime: "image/png".into(),
            },
            b"PNG",
        );
        let json = br#"{"type":"file","name":"a.png","mime":"image/png","v":1}"#;
        let mut expected = Vec::new();
        expected.extend_from_slice(b"TCH1");
        expected.extend_from_slice(&(json.len() as u32).to_be_bytes());
        expected.extend_from_slice(json);
        expected.extend_from_slice(b"PNG");
        assert_eq!(wire, expected);
    }

    #[test]
    fn voice_matches_reference_bytes() {
        let wire = encode(
            &Meta::Voice {
                mime: "audio/webm".into(),
                duration: 3,
            },
            b"OPUS",
        );
        let json = br#"{"type":"voice","mime":"audio/webm","duration":3,"v":1}"#;
        let mut expected = Vec::new();
        expected.extend_from_slice(b"TCH1");
        expected.extend_from_slice(&(json.len() as u32).to_be_bytes());
        expected.extend_from_slice(json);
        expected.extend_from_slice(b"OPUS");
        assert_eq!(wire, expected);
    }

    #[test]
    fn hello_matches_reference_bytes() {
        let wire = encode(
            &Meta::Hello {
                reply_to: "tcABC".into(),
            },
            b"",
        );
        let json = br#"{"type":"hello","replyTo":"tcABC","v":1}"#;
        let mut expected = Vec::new();
        expected.extend_from_slice(b"TCH1");
        expected.extend_from_slice(&(json.len() as u32).to_be_bytes());
        expected.extend_from_slice(json);
        assert_eq!(wire, expected);
    }

    #[test]
    fn typing_matches_reference_bytes() {
        let wire = encode(&Meta::Typing { typing: true }, b"");
        let json = br#"{"type":"typing","typing":true,"v":1}"#;
        let mut expected = Vec::new();
        expected.extend_from_slice(b"TCH1");
        expected.extend_from_slice(&(json.len() as u32).to_be_bytes());
        expected.extend_from_slice(json);
        assert_eq!(wire, expected);
    }

    #[test]
    fn round_trips_every_port() {
        let cases: Vec<(Meta, Vec<u8>)> = vec![
            (Meta::Text, b"hi there".to_vec()),
            (
                Meta::File {
                    name: "x.bin".into(),
                    mime: "application/octet-stream".into(),
                },
                vec![1, 2, 3],
            ),
            (
                Meta::Voice {
                    mime: "audio/webm".into(),
                    duration: 7,
                },
                vec![9, 9, 9],
            ),
            (
                Meta::Hello {
                    reply_to: "tcXYZ".into(),
                },
                vec![],
            ),
            (
                Meta::RtcOffer {
                    mode: "voice".into(),
                    description: serde_json::json!({"sdp":"v=0"}),
                },
                vec![],
            ),
            (
                Meta::RtcAnswer {
                    description: serde_json::json!({"sdp":"v=1"}),
                },
                vec![],
            ),
            (Meta::RtcHangup, vec![]),
            (Meta::Typing { typing: true }, vec![]),
            (Meta::Typing { typing: false }, vec![]),
        ];
        for (meta, payload) in cases {
            let wire = encode(&meta, &payload);
            let (got_meta, got_payload) = decode(&wire, &limits()).expect("decode");
            assert_eq!(got_meta, meta);
            assert_eq!(got_payload, payload);
            assert_eq!(got_meta.port(), meta.port());
        }
    }

    #[test]
    fn decodes_a_real_reference_stream() {
        // A stream as produced by tailcatchat for a file send.
        let mut wire = Vec::new();
        let json = br#"{"type":"file","name":"note.txt","mime":"text/plain","v":1}"#;
        wire.extend_from_slice(b"TCH1");
        wire.extend_from_slice(&(json.len() as u32).to_be_bytes());
        wire.extend_from_slice(json);
        wire.extend_from_slice(b"file body");
        let (meta, payload) = decode(&wire, &limits()).unwrap();
        assert_eq!(
            meta,
            Meta::File {
                name: "note.txt".into(),
                mime: "text/plain".into()
            }
        );
        assert_eq!(payload, b"file body");
    }

    #[test]
    fn rejects_bad_magic() {
        let mut wire = encode(&Meta::Text, b"x");
        wire[0] = b'X';
        assert!(matches!(decode(&wire, &limits()), Err(WireError::BadMagic)));
    }

    #[test]
    fn rejects_truncated_header() {
        assert!(matches!(
            decode(b"TCH1\x00\x00", &limits()),
            Err(WireError::TooShort)
        ));
        let mut wire = encode(&Meta::Text, b"x");
        // Claim more header than exists.
        wire[4..8].copy_from_slice(&9999u32.to_be_bytes());
        assert!(matches!(
            decode(&wire, &limits()),
            Err(WireError::BadLength)
        ));
    }

    #[test]
    fn rejects_oversized_header() {
        let mut wire = encode(&Meta::Text, b"x");
        wire[4..8].copy_from_slice(&100_000u32.to_be_bytes());
        let mut big = wire[0..8].to_vec();
        big.extend(std::iter::repeat_n(b' ', 100_000));
        assert!(matches!(
            decode(&big, &limits()),
            Err(WireError::HeaderTooLarge(_))
        ));
    }

    #[test]
    fn rejects_oversized_payload() {
        let l = Limits {
            max_text: 4,
            ..Limits::default()
        };
        let wire = encode(&Meta::Text, b"too long");
        assert!(matches!(
            decode(&wire, &l),
            Err(WireError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn rejects_too_long_voice() {
        let l = Limits {
            max_voice_duration: 5,
            ..Limits::default()
        };
        let wire = encode(
            &Meta::Voice {
                mime: "audio/webm".into(),
                duration: 60,
            },
            b"x",
        );
        assert!(matches!(
            decode(&wire, &l),
            Err(WireError::DurationTooLong { .. })
        ));
    }

    #[test]
    fn rejects_unknown_type() {
        let mut wire = Vec::new();
        let json = br#"{"type":"bogus","v":1}"#;
        wire.extend_from_slice(b"TCH1");
        wire.extend_from_slice(&(json.len() as u32).to_be_bytes());
        wire.extend_from_slice(json);
        assert!(matches!(
            decode(&wire, &limits()),
            Err(WireError::UnknownType(_))
        ));
    }
}
