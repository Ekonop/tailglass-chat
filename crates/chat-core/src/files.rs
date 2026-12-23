//! Filename sanitization, MIME detection, and safe download paths.

use std::path::{Component, Path, PathBuf};

/// Longest filename we keep, in bytes. Longer names are truncated before the
/// extension.
const MAX_NAME: usize = 180;

/// Result of sanitizing an incoming filename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeName {
    /// The cleaned base name, never containing separators.
    pub name: String,
}

impl SafeName {
    /// Sanitizes an incoming name. Never returns an empty string or a path.
    pub fn new(raw: &str) -> Self {
        // Take only the final path component, defeating both `/` and `\`
        // separators regardless of the sender's platform.
        let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let mut name: String = last
            .chars()
            .filter(|c| !c.is_control())
            // Reserved on Windows and confusing elsewhere; replace with `_`.
            .map(|c| {
                if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        name = name.trim().trim_start_matches('.').trim().to_owned();
        // Any remaining `.`/`..` or empty is rejected to a default.
        if name.is_empty() || name == "." || name == ".." {
            name = "download".to_owned();
        }
        if name.len() > MAX_NAME {
            name = truncate_name(&name, MAX_NAME);
        }
        Self { name }
    }

    /// The clean base name.
    pub fn as_str(&self) -> &str {
        &self.name
    }
}

fn truncate_name(name: &str, max: usize) -> String {
    // Keep the extension when possible.
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() < 16 => (s, Some(e)),
        _ => (name, None),
    };
    let keep = max.saturating_sub(ext.map_or(0, |e| e.len() + 1));
    let mut stem: String = stem.chars().take(keep).collect();
    if stem.is_empty() {
        stem.push_str("download");
    }
    match ext {
        Some(e) => format!("{stem}.{e}"),
        None => stem,
    }
}

/// Returns a path in `dir` for `name` that does not overwrite an existing file.
/// Appends ` (1)`, ` (2)`, … before the extension until the path is free.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let safe = SafeName::new(name);
    let candidate = dir.join(safe.as_str());
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match safe.as_str().rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), Some(e.to_owned())),
        _ => (safe.name.clone(), None),
    };
    for n in 1..10_000 {
        let fname = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let p = dir.join(fname);
        if !p.exists() {
            return p;
        }
    }
    // Fall back to a random-ish suffix.
    dir.join(format!(
        "{stem}-{}{}",
        std::process::id(),
        ext.map(|e| format!(".{e}")).unwrap_or_default()
    ))
}

/// True if `path` escapes `root` through any `..` or absolute component. Used
/// to assert that a computed download path stays inside the downloads dir.
pub fn is_within(root: &Path, path: &Path) -> bool {
    let path = normalize(path);
    path.starts_with(root)
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A small MIME sniffer: extension first, then common magic bytes. Returns
/// `application/octet-stream` when unsure.
pub fn detect_mime(name: &str, head: &[u8]) -> String {
    if let Some(ext) = name.rsplit('.').next()
        && let Some(m) = mime_from_ext(&ext.to_ascii_lowercase())
    {
        return m.to_owned();
    }
    mime_from_magic(head)
        .unwrap_or("application/octet-stream")
        .to_owned()
}

fn mime_from_ext(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "webm" => "audio/webm",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "zip" => "application/zip",
        _ => return None,
    })
}

fn mime_from_magic(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("audio/webm")
    } else if b.starts_with(b"OggS") {
        Some("audio/ogg")
    } else {
        None
    }
}

/// True if the MIME type is an image we can preview.
pub fn is_image(mime: &str) -> bool {
    mime.starts_with("image/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_directories() {
        assert_eq!(SafeName::new("../../etc/passwd").as_str(), "passwd");
        assert_eq!(SafeName::new("/abs/path/file.txt").as_str(), "file.txt");
        assert_eq!(SafeName::new("C:\\win\\boot.ini").as_str(), "boot.ini");
    }

    #[test]
    fn rejects_dot_names() {
        assert_eq!(SafeName::new(".").as_str(), "download");
        assert_eq!(SafeName::new("..").as_str(), "download");
        assert_eq!(SafeName::new("").as_str(), "download");
        assert_eq!(SafeName::new("....").as_str(), "download");
    }

    #[test]
    fn replaces_reserved_chars() {
        assert_eq!(
            SafeName::new("a<b>c:d\"e|f?g*h.txt").as_str(),
            "a_b_c_d_e_f_g_h.txt"
        );
    }

    #[test]
    fn strips_control_chars() {
        assert_eq!(SafeName::new("a\u{0000}b\u{001f}c.txt").as_str(), "abc.txt");
    }

    #[test]
    fn truncates_long_names_keeping_extension() {
        let long = format!("{}.tar", "a".repeat(400));
        let out = SafeName::new(&long);
        assert!(out.as_str().len() <= 180);
        assert!(out.as_str().ends_with(".tar"));
    }

    #[test]
    fn unique_path_avoids_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let p = unique_path(dir.path(), "a.txt");
        assert_eq!(p.file_name().unwrap(), "a (1).txt");
        std::fs::write(&p, b"y").unwrap();
        let p2 = unique_path(dir.path(), "a.txt");
        assert_eq!(p2.file_name().unwrap(), "a (2).txt");
    }

    #[test]
    fn within_root_check() {
        let root = Path::new("/home/u/Downloads");
        assert!(is_within(root, Path::new("/home/u/Downloads/x/y.png")));
        assert!(!is_within(
            root,
            Path::new("/home/u/Downloads/../../etc/passwd")
        ));
    }

    #[test]
    fn detects_by_extension_and_magic() {
        assert_eq!(detect_mime("photo.png", b""), "image/png");
        assert_eq!(detect_mime("blob", &[0x89, b'P', b'N', b'G']), "image/png");
        assert_eq!(detect_mime("clip.webm", b""), "audio/webm");
        assert_eq!(
            detect_mime("mystery", b"\x00\x01\x02"),
            "application/octet-stream"
        );
        assert!(is_image("image/webp"));
        assert!(!is_image("audio/ogg"));
    }
}
