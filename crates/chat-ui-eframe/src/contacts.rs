//! Native contacts list and presence lease renewal against the Tailglass API.
//!
//! The desktop sign-in (`chat-auth`) yields a short-lived account token. This
//! module uses it to renew one presence lease per active device and to list the
//! account's contacts, mirroring the web client's behavior.

use std::time::Duration;

use serde::Deserialize;

const DEFAULT_ORIGIN: &str = "https://tailglass-chat.vercel.app";

#[derive(Clone, Debug, Deserialize)]
pub struct ContactPeer {
    pub username: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Contact {
    /// Stable contact id (used by API actions such as accept/decline).
    #[allow(dead_code)]
    pub id: String,
    pub peer: ContactPeer,
    pub state: String,
}

/// Latest contacts snapshot shared with the UI thread.
#[derive(Default)]
pub struct ContactsState {
    pub contacts: Vec<Contact>,
    pub error: Option<String>,
}

pub struct ContactsClient {
    client: reqwest::blocking::Client,
    origin: String,
    token: String,
    device_id: String,
}

impl ContactsClient {
    pub fn new(token: String, device_id: String) -> Self {
        let origin = option_env!("TAILGLASS_AUTH_ORIGIN")
            .unwrap_or(DEFAULT_ORIGIN)
            .to_owned();
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .expect("HTTP client");
        Self {
            client,
            origin,
            token,
            device_id,
        }
    }

    /// Renews this device's presence lease (`POST /api/presence`).
    pub fn renew_presence(&self) -> Result<(), String> {
        let response = self
            .client
            .post(format!("{}/api/presence", self.origin))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "deviceId": self.device_id }))
            .send()
            .map_err(|e| e.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("presence lease failed: {}", response.status()))
        }
    }

    /// Lists the account's contacts (`GET /api/contacts`).
    pub fn list_contacts(&self) -> Result<Vec<Contact>, String> {
        let response = self
            .client
            .get(format!("{}/api/contacts", self.origin))
            .bearer_auth(&self.token)
            .send()
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("contacts unavailable: {}", response.status()));
        }
        #[derive(Deserialize)]
        struct Page {
            contacts: Vec<Contact>,
        }
        let page: Page = response.json().map_err(|e| e.to_string())?;
        Ok(page.contacts)
    }
}

/// Reads or creates the persistent device id used for presence leases
/// (`~/.config/tailglass-chat/device-id`, `0600` on Unix).
pub fn device_id() -> String {
    let path = crate::settings::config_dir().join("device-id");
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim().to_owned();
        if uuid::Uuid::parse_str(&id).is_ok() {
            return id;
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
        {
            let _ = file.write_all(id.as_bytes());
        }
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(&path, &id);
    }
    id
}
