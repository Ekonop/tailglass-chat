//! QR code rendering for invite links.
//!
//! Produces an RGBA bitmap that the UI uploads with `ctx.add_image`.

/// Renders `text` as a QR code into an RGBA8 bitmap.
///
/// `module_px` is the pixel size of each QR module; the quiet zone is 4 modules.
/// Returns `(width, height, rgba)`.
pub fn render_qr(text: &str, module_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    use qrcode::QrCode;
    let code = QrCode::new(text.as_bytes()).ok()?;
    let modules = code.to_colors();
    let w = code.width() as u32;
    let quiet = 4u32;
    let total = w + quiet * 2;
    let px = total * module_px;
    let mut rgba = vec![0u8; (px * px * 4) as usize];

    // Fill white background.
    for chunk in rgba.chunks_exact_mut(4) {
        chunk.copy_from_slice(&[255, 255, 255, 255]);
    }

    for y in 0..w {
        for x in 0..w {
            let on = modules[(y * w + x) as usize] == qrcode::types::Color::Dark;
            if !on {
                continue;
            }
            let px0 = (x + quiet) * module_px;
            let py0 = (y + quiet) * module_px;
            for dy in 0..module_px {
                for dx in 0..module_px {
                    let idx = (((py0 + dy) * px + (px0 + dx)) * 4) as usize;
                    rgba[idx..idx + 4].copy_from_slice(&[18, 18, 20, 255]);
                }
            }
        }
    }
    Some((px, px, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_square_bitmap() {
        let (w, h, rgba) = render_qr("https://example.test/#invite=tcABC", 4).unwrap();
        assert_eq!(w, h);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // Not entirely blank.
        assert!(rgba.chunks_exact(4).any(|p| p[0] < 100));
    }
}
