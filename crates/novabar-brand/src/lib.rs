//! The NovaBar orb, rendered procedurally so the tray icon, the executable
//! icon and the installer icon are identical and no binary assets live in git.

/// Brand gradient (matches the default theme's accent → accent-alt).
const FROM: [f32; 3] = [0x8b as f32, 0x7b as f32, 0xff as f32];
const TO: [f32; 3] = [0x42 as f32, 0xd9 as f32, 0xf4 as f32];

/// Render the orb at `size`×`size` as straight (non-premultiplied) RGBA.
pub fn orb_rgba(size: u32) -> Vec<u8> {
    let n = size as f32;
    let c = n / 2.0;
    let radius = n * 0.453; // leaves a hairline of transparent margin
    let mut px = vec![0u8; (size * size * 4) as usize];
    // 4×4 supersampling for smooth edges at 16 px.
    const SS: u32 = 4;
    for y in 0..size {
        for x in 0..size {
            let (mut cover, mut rgb) = (0.0f32, [0.0f32; 3]);
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = x as f32 + (sx as f32 + 0.5) / SS as f32 - c;
                    let fy = y as f32 + (sy as f32 + 0.5) / SS as f32 - c;
                    if fx * fx + fy * fy > radius * radius {
                        continue;
                    }
                    cover += 1.0;
                    // Diagonal gradient plus a soft highlight towards the top-left.
                    let t = ((fx + fy) / (2.0 * radius) * 0.5 + 0.5).clamp(0.0, 1.0);
                    let hx = fx + radius * 0.38;
                    let hy = fy + radius * 0.42;
                    let hl = (1.0 - (hx * hx + hy * hy).sqrt() / (radius * 0.75)).clamp(0.0, 1.0).powf(1.6) * 0.55;
                    for i in 0..3 {
                        let base = FROM[i] * (1.0 - t) + TO[i] * t;
                        rgb[i] += base * (1.0 - hl) + 255.0 * hl;
                    }
                }
            }
            if cover > 0.0 {
                let idx = ((y * size + x) * 4) as usize;
                for i in 0..3 {
                    px[idx + i] = (rgb[i] / cover).round().clamp(0.0, 255.0) as u8;
                }
                px[idx + 3] = (cover / (SS * SS) as f32 * 255.0).round() as u8;
            }
        }
    }
    px
}

/// Build a multi-resolution `.ico` (32-bit BMP entries) from the orb.
pub fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bmp_entry(s, &orb_rgba(s))).collect();
    let mut out = Vec::new();
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let dim = if s >= 256 { 0 } else { s as u8 }; // 0 means 256
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}

/// One ICO image: BITMAPINFOHEADER + bottom-up BGRA + 1-bpp AND mask.
fn bmp_entry(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // XOR + AND
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(size * size * 4 + mask_row * size).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // AND mask: all zero (alpha channel governs transparency).
    out.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
    out
}

/// Sizes Windows uses across the shell (tray, taskbar, Explorer, installer).
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_is_round_and_opaque_in_the_middle() {
        let s = 32;
        let px = orb_rgba(s);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0, "corner transparent");
        let mid = ((16 * s + 16) * 4) as usize;
        assert_eq!(px[mid + 3], 255, "centre opaque");
        // Edge pixels are antialiased (partial alpha somewhere on the rim).
        assert!(px.chunks(4).any(|p| p[3] > 0 && p[3] < 255));
    }

    #[test]
    fn ico_structure() {
        let ico = ico(&ICO_SIZES);
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 6, 0]);
        // Directory entry for 256 encodes its size as 0.
        let e256 = 6 + 16 * 5;
        assert_eq!((ico[e256], ico[e256 + 1]), (0, 0));
        // Every entry's offset+size lies within the file.
        for i in 0..6 {
            let e = 6 + 16 * i;
            let len = u32::from_le_bytes(ico[e + 8..e + 12].try_into().unwrap()) as usize;
            let off = u32::from_le_bytes(ico[e + 12..e + 16].try_into().unwrap()) as usize;
            assert!(off + len <= ico.len());
            assert_eq!(u32::from_le_bytes(ico[off..off + 4].try_into().unwrap()), 40, "BITMAPINFOHEADER");
        }
    }
}
