//! User settings, persisted as JSON under `$XDG_CONFIG_HOME/tailglass-chat/`.

use std::path::PathBuf;

/// User-facing preferences. Serialized with `serde` to a `0600` file.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Optional local display name.
    pub display_name: String,
    /// Show desktop notifications when the window is unfocused.
    pub notifications: bool,
    /// Auto-play received voice notes.
    pub autoplay_voice: bool,
    /// Press Enter to send messages (Shift+Enter for newline).
    pub enter_to_send: bool,
    /// Where received files are saved.
    pub downloads_dir: PathBuf,
    /// Custom DERP map URL; empty means the built-in default.
    pub derp_map_url: String,
    /// Keep the identity key across launches (persistent) vs ephemeral.
    pub persist_identity: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            notifications: true,
            autoplay_voice: false,
            enter_to_send: true,
            downloads_dir: default_downloads(),
            derp_map_url: String::new(),
            persist_identity: false,
        }
    }
}

fn default_downloads() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_DOWNLOAD_DIR") {
        return PathBuf::from(x);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    PathBuf::from(".")
}

/// The config directory, creating it if needed.
pub fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("tailglass-chat");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

impl Settings {
    /// Loads settings from disk, or defaults when missing/invalid.
    pub fn load() -> Self {
        match std::fs::read_to_string(settings_path()) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Saves settings with `0600` permissions.
    pub fn save(&self) {
        let path = settings_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            if std::fs::write(&path, json).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
}
