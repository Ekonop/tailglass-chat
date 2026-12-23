//! Shared user settings persisted at `$XDG_CONFIG_HOME/tailglass-chat/settings.json` (`0600`).

use std::path::PathBuf;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub display_name: String,
    pub notifications: bool,
    pub autoplay_voice: bool,
    pub enter_to_send: bool,
    pub reduce_motion: bool,
    pub downloads_dir: PathBuf,
    pub derp_map_url: String,
    pub persist_identity: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            notifications: true,
            autoplay_voice: false,
            enter_to_send: true,
            reduce_motion: false,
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
    pub fn load() -> Self {
        match std::fs::read_to_string(settings_path()) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = config_dir();
        let mut pending = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(pending.as_file_mut(), self).map_err(std::io::Error::other)?;
        pending.as_file().sync_all()?;
        pending
            .persist(dir.join("settings.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }
}
