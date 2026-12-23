//! Persistent `0600` node identity storage and key-fingerprint formatting.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use sha2::{Digest, Sha256};
use tailcat::PrivateKey;

const KEY_FILENAME: &str = "identity.key";
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Returns a short human-readable fingerprint for `s`: SHA-256 of the UTF-8
/// bytes, first 4 bytes formatted as uppercase hex `XXXX-XXXX`.
pub fn fingerprint_from_str(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    format!(
        "{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

/// Loads the persistent [`PrivateKey`] from `dir/identity.key`, or generates and
/// atomically persists a new one with `0600` permissions if missing.
///
/// When `persist` is `false`, returns `Ok(None)` without touching the filesystem
/// (ephemeral mode).
pub fn load_or_create_key(dir: &Path, persist: bool) -> anyhow::Result<Option<PrivateKey>> {
    if !persist {
        return Ok(None);
    }

    ensure_identity_dir(dir)?;
    let path = dir.join(KEY_FILENAME);

    match fs::read_to_string(&path) {
        Ok(contents) => {
            let key = contents
                .trim()
                .parse::<PrivateKey>()
                .with_context(|| format!("parsing identity key at {}", path.display()))?;
            Ok(Some(key))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            generate_and_write_key(dir).map(Some)
        }
        Err(err) => {
            Err(err).with_context(|| format!("reading identity key at {}", path.display()))
        }
    }
}

/// Generates a fresh [`PrivateKey`] and atomically overwrites
/// `dir/identity.key` with `0600` permissions.
pub fn rotate_key(dir: &Path) -> anyhow::Result<PrivateKey> {
    ensure_identity_dir(dir)?;
    generate_and_write_key(dir)
}

fn ensure_identity_dir(dir: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        if !dir.exists() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .with_context(|| format!("creating identity directory {}", dir.display()))?;
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("setting 0700 permissions on {}", dir.display()))?;
    }
    #[cfg(not(unix))]
    {
        DirBuilder::new()
            .recursive(true)
            .create(dir)
            .with_context(|| format!("creating identity directory {}", dir.display()))?;
    }
    Ok(())
}

fn generate_and_write_key(dir: &Path) -> anyhow::Result<PrivateKey> {
    let key = PrivateKey::new();
    write_key_atomic(dir, &key)?;
    Ok(key)
}

fn write_key_atomic(dir: &Path, key: &PrivateKey) -> anyhow::Result<()> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{KEY_FILENAME}.{}.{seq}.tmp", std::process::id()));
    let dst_path = dir.join(KEY_FILENAME);

    let result = (|| -> anyhow::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options
            .open(&tmp_path)
            .with_context(|| format!("creating temporary key file {}", tmp_path.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .with_context(|| format!("setting 0600 permissions on {}", tmp_path.display()))?;
        }

        let payload = format!("{key}\n");
        file.write_all(payload.as_bytes())
            .with_context(|| format!("writing temporary key file {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("syncing temporary key file {}", tmp_path.display()))?;
        drop(file);

        fs::rename(&tmp_path, &dst_path)
            .with_context(|| format!("renaming key file to {}", dst_path.display()))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_from_str_format_determinism_and_uniqueness() {
        let fp1 = fingerprint_from_str("tc1234567890abcdef");
        let fp2 = fingerprint_from_str("tc1234567890abcdef");
        let fp3 = fingerprint_from_str("tc0000000000000000");

        assert_eq!(fp1, fp2);
        assert_ne!(fp1, fp3);
        assert_eq!(fp1.len(), 9);
        assert_eq!(fp1.as_bytes()[4], b'-');
        for (idx, b) in fp1.bytes().enumerate() {
            if idx != 4 {
                assert!(
                    matches!(b, b'0'..=b'9' | b'A'..=b'F'),
                    "expected uppercase hex at index {idx}, got {:?}",
                    b as char
                );
            }
        }
        // Known SHA-256 prefix for empty string: e3b0c442...
        assert_eq!(fingerprint_from_str(""), "E3B0-C442");
    }

    #[test]
    fn load_or_create_key_ephemeral_returns_none() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("ephemeral-dir");

        let key = load_or_create_key(&target, false).unwrap();
        assert!(key.is_none());
        assert!(!target.exists());
    }

    #[test]
    fn load_or_create_key_persists_with_0600_and_reloads_same_key() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("nested/identity");

        let first = load_or_create_key(&dir, true)
            .unwrap()
            .expect("persist=true should yield a key");
        let second = load_or_create_key(&dir, true)
            .unwrap()
            .expect("second load should yield the saved key");

        assert_eq!(first, second);

        let key_path = dir.join(KEY_FILENAME);
        assert!(key_path.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            let file_mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
        }
    }

    #[test]
    fn rotate_key_replaces_stored_key_with_new_one() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("identity");

        let initial = load_or_create_key(&dir, true)
            .unwrap()
            .expect("initial key should exist");
        let rotated = rotate_key(&dir).unwrap();

        assert_ne!(initial, rotated);

        let reloaded = load_or_create_key(&dir, true)
            .unwrap()
            .expect("rotated key should persist");
        assert_eq!(reloaded, rotated);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(dir.join(KEY_FILENAME))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600);
        }
    }
}
