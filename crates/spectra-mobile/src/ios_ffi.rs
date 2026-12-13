//! iOS-friendly convenience helpers layered over the core C ABI exported in `lib.rs`.
//!
//! All primary symbols (`spectra_mobile_create`, `spectra_mobile_render_frame`,
//! `spectra_mobile_pull_audio`, etc.) are declared in `mobile/ios/include/spectra_mobile.h`.

use std::os::raw::c_int;

use crate::MobilePlayerHandle;

/// Renders a frame as packed RGBA8888 bytes (`width * height * 4`), convenient for
/// CoreGraphics `CGImage` / `CGContext` on iOS and macOS without swizzling ARGB -> RGBA in Swift.
///
/// # Safety
/// `handle` must be non-null; `out_rgba` must point to at least `width * height * 4` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_render_frame_rgba(
    handle: *mut MobilePlayerHandle,
    delta_ms: u64,
    width: c_int,
    height: c_int,
    out_rgba: *mut u8,
) {
    if handle.is_null() || out_rgba.is_null() || width <= 0 || height <= 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let Some(pixel_count) = w.checked_mul(h) else {
        return;
    };
    let Some(byte_count) = pixel_count.checked_mul(4) else {
        return;
    };

    let mut argb = vec![0xFF00_0000u32; pixel_count];
    (*handle).render_into(delta_ms, w, h, &mut argb);

    let out = std::slice::from_raw_parts_mut(out_rgba, byte_count);
    for (i, &px) in argb.iter().enumerate() {
        let off = i * 4;
        out[off] = ((px >> 16) & 0xFF) as u8;     // R
        out[off + 1] = ((px >> 8) & 0xFF) as u8;  // G
        out[off + 2] = (px & 0xFF) as u8;         // B
        out[off + 3] = 0xFF;                      // A (opaque)
    }
}
