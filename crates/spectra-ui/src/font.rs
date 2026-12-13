//! Typography engine for Spectra Media Studio:
//! - On desktop & mobile (`feature = "std"`): smooth anti-aliased TrueType system sans-serif rendering via `ab_glyph`
//! - On bare-metal NovaOS / fallback (`no_std` or no system font found): crisp embedded 5x7 ASCII bitmap font

use crate::geom::Color;

#[cfg(feature = "std")]
mod ttf {
    use super::Color;
    use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
    use std::sync::OnceLock;

    static SYSTEM_FONT: OnceLock<Option<FontArc>> = OnceLock::new();

    fn load_system_font() -> Option<FontArc> {
        let candidates: &[&str] = &[
            // macOS
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/SFNSText.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
            // Linux (Ubuntu / Debian / Fedora / Arch)
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            // Windows
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
            "C:\\Windows\\Fonts\\calibri.ttf",
            // Android
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/DroidSans.ttf",
            // iOS
            "/System/Library/Fonts/Core/SFUI.ttf",
            "/System/Library/Fonts/CoreUI/SFUI.ttf",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(font) = FontArc::try_from_vec(bytes) {
                    return Some(font);
                }
            }
        }
        None
    }

    pub fn get_font() -> Option<&'static FontArc> {
        SYSTEM_FONT.get_or_init(load_system_font).as_ref()
    }

    #[inline]
    pub fn px_scale(scale: i32) -> PxScale {
        // Map legacy bitmap scale (1 => ~13px, 2 => ~24px) to crisp readable UI point sizes.
        let s = scale.max(1) as f32;
        let px = if scale <= 1 { 12.5 } else { 11.5 * s };
        PxScale::from(px)
    }

    pub fn draw_text_ttf(
        surface: &mut [u32],
        surface_w: i32,
        surface_h: i32,
        x: i32,
        y: i32,
        text: &str,
        color: Color,
        scale: i32,
    ) -> bool {
        let Some(font) = get_font() else {
            return false;
        };
        let px_scale = px_scale(scale);
        let scaled = font.as_scaled(px_scale);
        let baseline_y = y as f32 + scaled.ascent() - 2.0 * scale.max(1) as f32;
        let mut cursor_x = x as f32;
        let mut prev_gid = None;

        let sr_base = color.r as f32;
        let sg_base = color.g as f32;
        let sb_base = color.b as f32;
        let base_a = color.a as f32 / 255.0;

        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(prev) = prev_gid {
                cursor_x += scaled.kern(prev, gid);
            }
            let glyph = gid.with_scale_and_position(px_scale, ab_glyph::point(cursor_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let alpha = (cov * base_a).clamp(0.0, 1.0);
                    if alpha < 0.01 {
                        return;
                    }
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && px < surface_w && py >= 0 && py < surface_h {
                        let idx = (py * surface_w + px) as usize;
                        let dst = surface[idx];
                        let dr = ((dst >> 16) & 0xFF) as f32;
                        let dg = ((dst >> 8) & 0xFF) as f32;
                        let db = (dst & 0xFF) as f32;
                        let inv = 1.0 - alpha;
                        let rr = (sr_base * alpha + dr * inv).round().clamp(0.0, 255.0) as u32;
                        let gg = (sg_base * alpha + dg * inv).round().clamp(0.0, 255.0) as u32;
                        let bb = (sb_base * alpha + db * inv).round().clamp(0.0, 255.0) as u32;
                        surface[idx] = 0xFF00_0000 | (rr << 16) | (gg << 8) | bb;
                    }
                });
            }
            cursor_x += scaled.h_advance(gid);
            prev_gid = Some(gid);
        }
        true
    }

    pub fn measure_text_ttf(text: &str, scale: i32) -> Option<i32> {
        let font = get_font()?;
        let scaled = font.as_scaled(px_scale(scale));
        let mut width = 0.0_f32;
        let mut prev_gid = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(prev) = prev_gid {
                width += scaled.kern(prev, gid);
            }
            width += scaled.h_advance(gid);
            prev_gid = Some(gid);
        }
        Some(width.ceil() as i32)
    }
}

// Basic 5x7 ASCII bitmap font definitions (used on NovaOS no_std and as fallback)
static FONT_GLYPHS: [[u8; 5]; 96] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // '!'
    [0x00, 0x07, 0x00, 0x07, 0x00], // '"'
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // '#'
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // '$'
    [0x23, 0x13, 0x08, 0x64, 0x62], // '%'
    [0x36, 0x49, 0x55, 0x22, 0x50], // '&'
    [0x00, 0x05, 0x03, 0x00, 0x00], // '\''
    [0x00, 0x1C, 0x22, 0x41, 0x00], // '('
    [0x00, 0x41, 0x22, 0x1C, 0x00], // ')'
    [0x14, 0x08, 0x3E, 0x08, 0x14], // '*'
    [0x08, 0x08, 0x3E, 0x08, 0x08], // '+'
    [0x00, 0x50, 0x30, 0x00, 0x00], // ','
    [0x08, 0x08, 0x08, 0x08, 0x08], // '-'
    [0x00, 0x60, 0x60, 0x00, 0x00], // '.'
    [0x20, 0x10, 0x08, 0x04, 0x02], // '/'
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // '0'
    [0x00, 0x42, 0x7F, 0x40, 0x00], // '1'
    [0x42, 0x61, 0x51, 0x49, 0x46], // '2'
    [0x21, 0x41, 0x45, 0x4B, 0x31], // '3'
    [0x18, 0x14, 0x12, 0x7F, 0x10], // '4'
    [0x27, 0x45, 0x45, 0x45, 0x39], // '5'
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // '6'
    [0x01, 0x71, 0x09, 0x05, 0x03], // '7'
    [0x36, 0x49, 0x49, 0x49, 0x36], // '8'
    [0x06, 0x49, 0x49, 0x29, 0x1E], // '9'
    [0x00, 0x36, 0x36, 0x00, 0x00], // ':'
    [0x00, 0x56, 0x36, 0x00, 0x00], // ';'
    [0x08, 0x14, 0x22, 0x41, 0x00], // '<'
    [0x14, 0x14, 0x14, 0x14, 0x14], // '='
    [0x00, 0x41, 0x22, 0x14, 0x08], // '>'
    [0x02, 0x01, 0x51, 0x09, 0x06], // '?'
    [0x32, 0x49, 0x79, 0x41, 0x3E], // '@'
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // 'A'
    [0x7F, 0x49, 0x49, 0x49, 0x36], // 'B'
    [0x3E, 0x41, 0x41, 0x41, 0x22], // 'C'
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // 'D'
    [0x7F, 0x49, 0x49, 0x49, 0x41], // 'E'
    [0x7F, 0x09, 0x09, 0x09, 0x01], // 'F'
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // 'G'
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // 'H'
    [0x00, 0x41, 0x7F, 0x41, 0x00], // 'I'
    [0x20, 0x40, 0x41, 0x3F, 0x01], // 'J'
    [0x7F, 0x08, 0x14, 0x22, 0x41], // 'K'
    [0x7F, 0x40, 0x40, 0x40, 0x40], // 'L'
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // 'M'
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // 'N'
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // 'O'
    [0x7F, 0x09, 0x09, 0x09, 0x06], // 'P'
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // 'Q'
    [0x7F, 0x09, 0x19, 0x29, 0x46], // 'R'
    [0x46, 0x49, 0x49, 0x49, 0x31], // 'S'
    [0x01, 0x01, 0x7F, 0x01, 0x01], // 'T'
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // 'U'
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // 'V'
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // 'W'
    [0x63, 0x14, 0x08, 0x14, 0x63], // 'X'
    [0x07, 0x08, 0x70, 0x08, 0x07], // 'Y'
    [0x61, 0x51, 0x49, 0x45, 0x43], // 'Z'
    [0x00, 0x7F, 0x41, 0x41, 0x00], // '['
    [0x02, 0x04, 0x08, 0x10, 0x20], // '\'
    [0x00, 0x41, 0x41, 0x7F, 0x00], // ']'
    [0x04, 0x02, 0x01, 0x02, 0x04], // '^'
    [0x40, 0x40, 0x40, 0x40, 0x40], // '_'
    [0x00, 0x01, 0x02, 0x04, 0x00], // '`'
    [0x20, 0x54, 0x54, 0x54, 0x78], // 'a'
    [0x7F, 0x48, 0x44, 0x44, 0x38], // 'b'
    [0x38, 0x44, 0x44, 0x44, 0x20], // 'c'
    [0x38, 0x44, 0x44, 0x48, 0x7F], // 'd'
    [0x38, 0x54, 0x54, 0x54, 0x18], // 'e'
    [0x08, 0x7E, 0x09, 0x01, 0x02], // 'f'
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // 'g'
    [0x7F, 0x08, 0x04, 0x04, 0x78], // 'h'
    [0x00, 0x44, 0x7D, 0x40, 0x00], // 'i'
    [0x20, 0x40, 0x44, 0x3D, 0x00], // 'j'
    [0x7F, 0x10, 0x28, 0x44, 0x00], // 'k'
    [0x00, 0x41, 0x7F, 0x40, 0x00], // 'l'
    [0x7C, 0x04, 0x18, 0x04, 0x78], // 'm'
    [0x7C, 0x08, 0x04, 0x04, 0x78], // 'n'
    [0x38, 0x44, 0x44, 0x44, 0x38], // 'o'
    [0x7C, 0x14, 0x14, 0x14, 0x08], // 'p'
    [0x08, 0x14, 0x14, 0x18, 0x7C], // 'q'
    [0x7C, 0x08, 0x04, 0x04, 0x08], // 'r'
    [0x48, 0x54, 0x54, 0x54, 0x20], // 's'
    [0x04, 0x3F, 0x44, 0x40, 0x20], // 't'
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // 'u'
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // 'v'
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // 'w'
    [0x44, 0x28, 0x10, 0x28, 0x44], // 'x'
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // 'y'
    [0x44, 0x64, 0x54, 0x4C, 0x44], // 'z'
    [0x00, 0x08, 0x36, 0x41, 0x00], // '{'
    [0x00, 0x00, 0x7F, 0x00, 0x00], // '|'
    [0x00, 0x41, 0x36, 0x08, 0x00], // '}'
    [0x08, 0x08, 0x2A, 0x1C, 0x08], // '~'
    [0x7F, 0x7F, 0x7F, 0x7F, 0x7F], // 127
];

pub fn draw_char(
    surface: &mut [u32],
    surface_w: i32,
    surface_h: i32,
    x: i32,
    y: i32,
    c: char,
    color: Color,
    scale: i32,
) {
    #[cfg(feature = "std")]
    {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        if ttf::draw_text_ttf(surface, surface_w, surface_h, x, y, s, color, scale) {
            return;
        }
    }
    let ascii = c as usize;
    if ascii < 32 || ascii >= 128 {
        return;
    }
    let glyph = &FONT_GLYPHS[ascii - 32];
    let col_u32 = color.to_u32();

    for col in 0..5 {
        let col_byte = glyph[col];
        for row in 0..7 {
            if (col_byte & (1 << row)) != 0 {
                let px = x + col as i32 * scale;
                let py = y + row as i32 * scale;

                for dy in 0..scale {
                    for dx in 0..scale {
                        let final_x = px + dx;
                        let final_y = py + dy;
                        if final_x >= 0 && final_x < surface_w && final_y >= 0 && final_y < surface_h
                        {
                            let idx = (final_y * surface_w + final_x) as usize;
                            surface[idx] = col_u32;
                        }
                    }
                }
            }
        }
    }
}

pub fn draw_text(
    surface: &mut [u32],
    surface_w: i32,
    surface_h: i32,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    scale: i32,
) {
    #[cfg(feature = "std")]
    {
        if ttf::draw_text_ttf(surface, surface_w, surface_h, x, y, text, color, scale) {
            return;
        }
    }
    let char_w = 6 * scale;
    let mut cur_x = x;
    for c in text.chars() {
        draw_char(surface, surface_w, surface_h, cur_x, y, c, color, scale);
        cur_x += char_w;
    }
}

pub fn measure_text(text: &str, scale: i32) -> i32 {
    #[cfg(feature = "std")]
    {
        if let Some(w) = ttf::measure_text_ttf(text, scale) {
            return w;
        }
    }
    text.len() as i32 * 6 * scale
}
