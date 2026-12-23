//! Desktop sign-in through the Tailglass web app in the system browser.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;

const PRODUCTION_ORIGIN: &str = "https://tailglass-chat.vercel.app";
const TIMEOUT: Duration = Duration::from_secs(180);
const MAX_REQUEST: usize = 8192;

#[derive(Deserialize)]
struct Session {
    handle: String,
}

/// A validated desktop account session.
#[derive(Clone, Debug)]
pub struct Account {
    pub handle: String,
    pub token: String,
}

/// Open the account page and validate the resulting session with Tailglass.
pub fn sign_in() -> Result<Account> {
    let configured_origin = option_env!("TAILGLASS_AUTH_ORIGIN").unwrap_or(PRODUCTION_ORIGIN);
    let origin = url::Url::parse(configured_origin)?
        .origin()
        .ascii_serialization();
    ensure!(
        origin == configured_origin && origin.starts_with("https://"),
        "Invalid Tailglass sign-in origin"
    );
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|err| anyhow::anyhow!(err.to_string()))?;
    let state = URL_SAFE_NO_PAD.encode(random);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    webbrowser::open(&format!("{origin}/#desktop_port={port}&state={state}"))
        .context("Could not open your browser")?;

    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let result = read_token(&mut stream, port, &state, &origin).and_then(|token| {
                    validate_session(&client, &token, &origin).map(|session| Account {
                        handle: session.handle,
                        token,
                    })
                });
                if let Ok(account) = result {
                    let _ = respond(
                        &mut stream,
                        "200 OK",
                        "Signed in. You can return to Tailglass Chat.",
                    );
                    return Ok(account);
                }
                let _ = respond(
                    &mut stream,
                    "400 Bad Request",
                    "Sign-in could not be completed. Return to Tailglass and try again.",
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => return Err(err.into()),
        }
    }
    anyhow::bail!("Sign-in timed out. Open Tailglass again to retry.");
}

fn validate_session(
    client: &reqwest::blocking::Client,
    token: &str,
    origin: &str,
) -> Result<Session> {
    let response = client
        .get(format!("{origin}/api/session"))
        .bearer_auth(token)
        .send()?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Session rejected"
    );
    Ok(response.json()?)
}

fn read_token(stream: &mut TcpStream, port: u16, state: &str, origin: &str) -> Result<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut buffer = [0; MAX_REQUEST];
    let mut len = 0;
    let address = format!("127.0.0.1:{port}");
    let (start, length) = loop {
        len += read_more(stream, &mut buffer[len..], deadline)?;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        if let httparse::Status::Complete(start) = request.parse(&buffer[..len])? {
            let header = |name: &str| {
                request
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case(name))
                    .and_then(|h| std::str::from_utf8(h.value).ok())
            };
            ensure!(request.method == Some("POST") && request.path == Some("/desktop-sign-in"));
            ensure!(header("host") == Some(address.as_str()));
            ensure!(header("origin") == Some(origin));
            ensure!(header("content-type") == Some("application/x-www-form-urlencoded"));
            ensure!(header("transfer-encoding").is_none());
            let length: usize = header("content-length")
                .context("Missing body length")?
                .parse()?;
            ensure!(length <= MAX_REQUEST - start);
            break (start, length);
        }
    };
    while len < start + length {
        len += read_more(stream, &mut buffer[len..start + length], deadline)?;
    }
    let fields: Vec<_> = url::form_urlencoded::parse(&buffer[start..start + length]).collect();
    ensure!(fields.len() == 2);
    ensure!(
        fields
            .iter()
            .any(|(key, value)| key == "state" && value == state)
    );
    fields
        .into_iter()
        .find(|(key, value)| key == "token" && !value.is_empty())
        .map(|(_, value)| value.into_owned())
        .context("Missing Tailglass session")
}

fn read_more(stream: &mut TcpStream, buffer: &mut [u8], deadline: Instant) -> Result<usize> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    ensure!(!remaining.is_zero() && !buffer.is_empty());
    stream.set_read_timeout(Some(remaining))?;
    let bytes = stream.read(buffer)?;
    ensure!(bytes > 0);
    Ok(bytes)
}

fn respond(stream: &mut TcpStream, status: &str, message: &str) -> std::io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
        message.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn callback(origin: &str, body: &str) -> Result<String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let mut sender = TcpStream::connect(address)?;
        write!(
            sender,
            "POST /desktop-sign-in HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )?;
        let (mut receiver, _) = listener.accept()?;
        read_token(&mut receiver, address.port(), "expected", PRODUCTION_ORIGIN)
    }

    #[test]
    fn accepts_only_the_expected_origin_and_state() {
        assert_eq!(
            callback(PRODUCTION_ORIGIN, "state=expected&token=session").unwrap(),
            "session"
        );
        assert!(callback("https://example.com", "state=expected&token=session").is_err());
        assert!(callback(PRODUCTION_ORIGIN, "state=other&token=session").is_err());
        assert!(callback(PRODUCTION_ORIGIN, "state=expected&token=").is_err());
    }
}
