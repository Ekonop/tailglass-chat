//! Invite parsing and generation, matching tailcatchat's URL fragment format.
//!
//! The canonical invite is `#invite=<url-encoded tc address>`; a bare `#tc…`
//! fragment is also accepted (see `inviteAddressFromHash` in `web/app.js`).

/// The default public web app the invites are built against.
pub const DEFAULT_APP_URL: &str = "https://tailscale.github.io/tailcatchat/";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InviteError {
    #[error("invite is empty")]
    Empty,
    #[error("not a tc… address")]
    NotTc,
    #[error("tc… address is too short")]
    TooShort,
    #[error("tc… address has invalid characters")]
    InvalidChars,
}

/// A validated `tc…` address. The inner string is the full address; it is a
/// secret capability and is masked by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct TcAddress(String);

impl TcAddress {
    /// Parses and validates a raw `tc…` address.
    pub fn parse(raw: &str) -> Result<Self, InviteError> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(InviteError::Empty);
        }
        if !raw.starts_with("tc") {
            return Err(InviteError::NotTc);
        }
        // A real address is a long base64url CBOR blob; require a plausible
        // minimum so obvious typos are caught early without rejecting valid
        // short test addresses.
        if raw.len() < 10 {
            return Err(InviteError::TooShort);
        }
        if !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(InviteError::InvalidChars);
        }
        Ok(Self(raw.to_owned()))
    }

    /// The raw address string. Treat as a secret.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A masked form safe for logs: first 8 chars plus an ellipsis.
    pub fn masked(&self) -> String {
        let head: String = self.0.chars().take(8).collect();
        format!("{head}…")
    }
}

impl std::fmt::Debug for TcAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TcAddress({})", self.masked())
    }
}

/// Extracts a `tc…` address from user input. Accepts:
/// - a raw `tc…` address,
/// - a full URL with `#invite=<address>`,
/// - a URL with a bare `#tc…` fragment,
/// - a URL with an `invite=` query parameter (lenient fallback).
pub fn parse_invite(input: &str) -> Result<TcAddress, InviteError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(InviteError::Empty);
    }

    // Raw address.
    if input.starts_with("tc") {
        return TcAddress::parse(input);
    }

    // Anything with a fragment or query: pull the address out.
    if let Some(frag) = input.split_once('#').map(|(_, f)| f)
        && !frag.is_empty()
    {
        // `#invite=tc…` or `#invite=<encoded tc…>`
        for pair in frag.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == "invite"
            {
                return TcAddress::parse(&percent_decode(v));
            }
        }
        // Bare `#tc…`
        if frag.starts_with("tc") {
            return TcAddress::parse(&percent_decode(frag));
        }
    }

    if let Some(query) = input.split_once('?').map(|(_, q)| q) {
        let query = query.split('#').next().unwrap_or(query);
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == "invite"
            {
                return TcAddress::parse(&percent_decode(v));
            }
        }
    }

    Err(InviteError::NotTc)
}

/// Builds a full invite URL from an app base URL and a `tc…` address.
pub fn build_invite_url(app_url: &str, addr: &TcAddress) -> String {
    let base = app_url.split('#').next().unwrap_or(app_url);
    format!("{}#invite={}", base, percent_encode(addr.as_str()))
}

/// Builds the invite URL against the default web app.
pub fn default_invite_url(addr: &TcAddress) -> String {
    build_invite_url(DEFAULT_APP_URL, addr)
}

/// Percent-encodes the characters that matter in a fragment value. `tc…`
/// addresses are base64url, so only `=` and a few extras need escaping; we
/// escape conservatively.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDR: &str =
        "tcpGFwWCCLCSxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

    #[test]
    fn parses_raw_address() {
        assert_eq!(parse_invite(ADDR).unwrap().as_str(), ADDR);
    }

    #[test]
    fn parses_invite_fragment() {
        let url = format!("https://tailscale.github.io/tailcatchat/#invite={ADDR}");
        assert_eq!(parse_invite(&url).unwrap().as_str(), ADDR);
    }

    #[test]
    fn parses_encoded_invite_fragment() {
        // Addresses are base64url, so encoding is a no-op, but the parser must
        // still handle percent escapes.
        let url = "https://x/#invite=tcABC%2Ddef_123";
        assert_eq!(parse_invite(url).unwrap().as_str(), "tcABC-def_123");
    }

    #[test]
    fn parses_bare_fragment() {
        let url = format!("https://x/#{ADDR}");
        assert_eq!(parse_invite(&url).unwrap().as_str(), ADDR);
    }

    #[test]
    fn parses_query_invite() {
        let url = format!("https://x/?invite={ADDR}");
        assert_eq!(parse_invite(&url).unwrap().as_str(), ADDR);
    }

    #[test]
    fn builds_default_url() {
        let addr = TcAddress::parse(ADDR).unwrap();
        let url = default_invite_url(&addr);
        assert_eq!(url, format!("{DEFAULT_APP_URL}#invite={ADDR}"));
    }

    #[test]
    fn round_trips_url() {
        let addr = TcAddress::parse(ADDR).unwrap();
        let url = build_invite_url("https://example.test/app", &addr);
        assert_eq!(parse_invite(&url).unwrap(), addr);
    }

    #[test]
    fn rejects_non_tc() {
        assert_eq!(parse_invite("https://example.com"), Err(InviteError::NotTc));
        assert_eq!(parse_invite("hello"), Err(InviteError::NotTc));
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(parse_invite("   "), Err(InviteError::Empty));
    }

    #[test]
    fn rejects_short_and_invalid() {
        assert_eq!(parse_invite("tc"), Err(InviteError::TooShort));
        assert_eq!(parse_invite("tc short"), Err(InviteError::TooShort));
        assert_eq!(
            parse_invite("tcHas Spaces Inside"),
            Err(InviteError::InvalidChars)
        );
    }

    #[test]
    fn masks_addresses() {
        let addr = TcAddress::parse(ADDR).unwrap();
        assert_eq!(addr.masked(), "tcpGFwWC…");
        assert!(!format!("{addr:?}").contains(&ADDR[20..]));
    }
}
