//! # Spectra Mobile FFI Bridge
//!
//! Shared C ABI and platform-specific bridges (`android_jni` for Android Kotlin/SurfaceView/AudioTrack,
//! `ios_ffi` for iOS Swift/SwiftUI/AVAudioEngine) wrapping `spectra-core` and `spectra-ui`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::Mutex;

use spectra_core::types::PlaybackState;
use spectra_ui::{SpectraPlayerView, UiCommand};

#[cfg(target_os = "android")]
pub mod android_jni;
pub mod ios_ffi;

/// Opaque session handle shared across C ABI, Android JNI, and iOS Swift callers.
pub struct MobilePlayerHandle {
    pub view: Mutex<SpectraPlayerView>,
    pub frame_argb: Mutex<Vec<u32>>,
}

impl Default for MobilePlayerHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl MobilePlayerHandle {
    pub fn new() -> Self {
        Self {
            view: Mutex::new(SpectraPlayerView::new()),
            frame_argb: Mutex::new(Vec::new()),
        }
    }

    pub fn open_path(&self, path: &str) {
        if let Ok(mut view) = self.view.lock() {
            view.engine.open_path(path);
        }
    }

    pub fn open_multiple_paths(&self, paths: &[String]) {
        if let Ok(mut view) = self.view.lock() {
            view.engine.open_multiple_paths(paths);
        }
    }

    pub fn open_directory(&self, dir: &str) {
        if let Ok(mut view) = self.view.lock() {
            view.engine.open_directory(dir);
        }
    }

    pub fn load_subtitle_file(&self, path: &str) -> bool {
        if let Ok(mut view) = self.view.lock() {
            view.engine.load_subtitle_file(path).is_ok()
        } else {
            false
        }
    }

    pub fn save_playlist_file(&self, path: &str) -> bool {
        if let Ok(mut view) = self.view.lock() {
            let m3u = view.engine.playlist.to_m3u8();
            match std::fs::write(path, m3u) {
                Ok(_) => {
                    view.show_osd("Playlist saved (M3U8)");
                    true
                }
                Err(e) => {
                    view.show_osd(format!("Save failed: {e}"));
                    false
                }
            }
        } else {
            false
        }
    }

    pub fn playlist_m3u8(&self) -> String {
        self.view
            .lock()
            .map(|v| v.engine.playlist.to_m3u8())
            .unwrap_or_default()
    }

    pub fn take_snapshot(&self) -> bool {
        if let Ok(mut view) = self.view.lock() {
            match view.engine.take_snapshot() {
                Ok(path) => {
                    view.show_osd(format!("Snapshot saved: {path}"));
                    true
                }
                Err(e) => {
                    view.show_osd(format!("Snapshot failed: {e}"));
                    false
                }
            }
        } else {
            false
        }
    }

    pub fn paste_text(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut view) = self.view.lock() {
            if view.active_modal != spectra_ui::components::input_modal::ActiveModal::None {
                view.handle_text_input(trimmed);
            } else {
                view.engine.open_path(trimmed);
                view.show_osd(format!("Opened from clipboard"));
            }
        }
    }

    pub fn show_osd(&self, msg: &str) {
        if let Ok(mut view) = self.view.lock() {
            view.show_osd(msg);
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        self.view.lock().map(|v| v.is_fullscreen).unwrap_or(false)
    }

    pub fn is_modal_open(&self) -> bool {
        self.view
            .lock()
            .map(|v| v.active_modal != spectra_ui::components::input_modal::ActiveModal::None)
            .unwrap_or(false)
    }

    pub fn set_external_video_surface(&self, active: bool) {
        if let Ok(mut view) = self.view.lock() {
            view.external_video_surface = active;
        }
    }

    pub fn render_into(&self, delta_ms: u64, width: usize, height: usize, out_argb: &mut [u32]) {
        let pixel_count = match width.checked_mul(height) {
            Some(n) if n > 0 && out_argb.len() >= n => n,
            _ => return,
        };

        let Ok(mut view) = self.view.lock() else {
            return;
        };
        view.tick(delta_ms);

        let Ok(mut scratch) = self.frame_argb.lock() else {
            return;
        };
        if scratch.len() != pixel_count {
            scratch.resize(pixel_count, 0xFF00_0000);
        }
        view.render(&mut scratch[..pixel_count], width, height);
        out_argb[..pixel_count].copy_from_slice(&scratch[..pixel_count]);
    }

    pub fn pull_audio(&self, out_pcm: &mut [f32]) {
        if let Ok(mut view) = self.view.lock() {
            view.engine.fill_audio_output(out_pcm);
        } else {
            out_pcm.fill(0.0);
        }
    }

    pub fn on_touch_down(&self, x: i32, y: i32, width: usize, height: usize) -> bool {
        if let Ok(mut view) = self.view.lock() {
            view.handle_click(x, y, width, height)
        } else {
            false
        }
    }

    pub fn on_touch_move(&self, x: i32, y: i32, is_down: bool, width: usize, height: usize) {
        if let Ok(mut view) = self.view.lock() {
            view.handle_mouse_move(x, y, is_down, width, height);
        }
    }

    pub fn on_touch_up(&self) {
        if let Ok(mut view) = self.view.lock() {
            view.handle_mouse_up();
        }
    }

    pub fn on_scroll(&self, delta_y: f32) {
        if let Ok(mut view) = self.view.lock() {
            view.handle_scroll(delta_y);
        }
    }

    pub fn poll_command_code(&self) -> c_int {
        let Ok(mut view) = self.view.lock() else {
            return 0;
        };
        if view.pending_commands.is_empty() {
            return 0;
        }
        let cmd = view.pending_commands.remove(0);
        command_to_code(cmd)
    }
}

pub fn command_to_code(cmd: UiCommand) -> c_int {
    match cmd {
        UiCommand::OpenFileDialog => 1,
        UiCommand::OpenMultipleDialog => 2,
        UiCommand::OpenDirectoryDialog => 3,
        UiCommand::OpenSubtitleDialog => 4,
        UiCommand::SavePlaylistDialog => 5,
        UiCommand::PasteFromClipboard => 6,
        UiCommand::TakeSnapshot => 7,
        UiCommand::ToggleOsFullscreen => 8,
        UiCommand::CheckForUpdates => 9,
        UiCommand::InstallAppUpdate => 10,
        UiCommand::RestartAppNow => 11,
        UiCommand::QuitApp => 12,
        UiCommand::OpenMobileMoreMenu => 13,
    }
}

pub fn state_to_code(state: PlaybackState) -> c_int {
    match state {
        PlaybackState::Stopped => 0,
        PlaybackState::Playing => 1,
        PlaybackState::Paused => 2,
        PlaybackState::Buffering => 3,
        PlaybackState::Ended => 4,
    }
}

#[no_mangle]
pub extern "C" fn spectra_mobile_create() -> *mut MobilePlayerHandle {
    Box::into_raw(Box::new(MobilePlayerHandle::new()))
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`, or null.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_destroy(handle: *mut MobilePlayerHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// # Safety
/// `handle` must be non-null and `path` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_open_path(
    handle: *mut MobilePlayerHandle,
    path: *const c_char,
) {
    if handle.is_null() || path.is_null() {
        return;
    }
    if let Ok(s) = CStr::from_ptr(path).to_str() {
        (*handle).open_path(s);
    }
}

/// # Safety
/// `handle` must be non-null and `path` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_load_subtitle(
    handle: *mut MobilePlayerHandle,
    path: *const c_char,
) -> c_int {
    if handle.is_null() || path.is_null() {
        return 0;
    }
    if let Ok(s) = CStr::from_ptr(path).to_str() {
        if (*handle).load_subtitle_file(s) {
            1
        } else {
            0
        }
    } else {
        0
    }
}

/// # Safety
/// `handle` must be non-null; `out_argb` must point to at least `width * height` writable `u32` pixels.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_render_frame(
    handle: *mut MobilePlayerHandle,
    delta_ms: u64,
    width: c_int,
    height: c_int,
    out_argb: *mut u32,
) {
    if handle.is_null() || out_argb.is_null() || width <= 0 || height <= 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let Some(len) = w.checked_mul(h) else {
        return;
    };
    let out_slice = std::slice::from_raw_parts_mut(out_argb, len);
    (*handle).render_into(delta_ms, w, h, out_slice);
}

/// # Safety
/// `handle` must be non-null; `out_pcm` must point to `len` writable stereo-interleaved `f32` samples.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_pull_audio(
    handle: *mut MobilePlayerHandle,
    out_pcm: *mut f32,
    len: c_int,
) {
    if handle.is_null() || out_pcm.is_null() || len <= 0 {
        return;
    }
    let slice = std::slice::from_raw_parts_mut(out_pcm, len as usize);
    (*handle).pull_audio(slice);
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_play(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.play();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_pause(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.pause();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_toggle_play(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.toggle_play();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_stop(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.stop();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_seek(handle: *mut MobilePlayerHandle, target_ms: u64) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.seek(target_ms);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_seek_relative(
    handle: *mut MobilePlayerHandle,
    delta_ms: i64,
) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.seek_relative(delta_ms);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_set_volume(handle: *mut MobilePlayerHandle, volume: f32) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.audio.set_volume(volume);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_toggle_mute(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.audio.toggle_mute();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_set_speed(handle: *mut MobilePlayerHandle, speed: f32) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.set_speed(speed);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_get_position_ms(handle: *mut MobilePlayerHandle) -> u64 {
    if handle.is_null() {
        return 0;
    }
    (*handle)
        .view
        .lock()
        .map(|v| v.engine.position_ms)
        .unwrap_or(0)
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_get_duration_ms(handle: *mut MobilePlayerHandle) -> u64 {
    if handle.is_null() {
        return 0;
    }
    (*handle)
        .view
        .lock()
        .map(|v| v.engine.metadata.duration_ms)
        .unwrap_or(0)
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
/// Returns: 0 = Stopped, 1 = Playing, 2 = Paused, 3 = Buffering, 4 = Ended.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_get_state(handle: *mut MobilePlayerHandle) -> c_int {
    if handle.is_null() {
        return 0;
    }
    (*handle)
        .view
        .lock()
        .map(|v| state_to_code(v.engine.state))
        .unwrap_or(0)
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_on_touch_down(
    handle: *mut MobilePlayerHandle,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
) -> c_int {
    if handle.is_null() || width <= 0 || height <= 0 {
        return 0;
    }
    if (*handle).on_touch_down(x, y, width as usize, height as usize) {
        1
    } else {
        0
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_on_touch_move(
    handle: *mut MobilePlayerHandle,
    x: c_int,
    y: c_int,
    is_down: c_int,
    width: c_int,
    height: c_int,
) {
    if handle.is_null() || width <= 0 || height <= 0 {
        return;
    }
    (*handle).on_touch_move(x, y, is_down != 0, width as usize, height as usize);
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_on_touch_up(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    (*handle).on_touch_up();
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_on_scroll(handle: *mut MobilePlayerHandle, delta_y: f32) {
    if handle.is_null() {
        return;
    }
    (*handle).on_scroll(delta_y);
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
/// Returns 0 when no UI command is pending, or a numeric command code (see `command_to_code`).
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_poll_command(handle: *mut MobilePlayerHandle) -> c_int {
    if handle.is_null() {
        return 0;
    }
    (*handle).poll_command_code()
}

/// # Safety
/// `handle` must be non-null and `path` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_open_directory(
    handle: *mut MobilePlayerHandle,
    path: *const c_char,
) {
    if handle.is_null() || path.is_null() {
        return;
    }
    if let Ok(s) = CStr::from_ptr(path).to_str() {
        (*handle).open_directory(s);
    }
}

/// # Safety
/// `handle` must be non-null; `paths` must point to `count` valid null-terminated UTF-8 C strings.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_open_multiple(
    handle: *mut MobilePlayerHandle,
    paths: *const *const c_char,
    count: c_int,
) {
    if handle.is_null() || paths.is_null() || count <= 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(paths, count as usize);
    let mut collected = Vec::with_capacity(slice.len());
    for &p in slice {
        if !p.is_null() {
            if let Ok(s) = CStr::from_ptr(p).to_str() {
                collected.push(s.to_string());
            }
        }
    }
    if !collected.is_empty() {
        (*handle).open_multiple_paths(&collected);
    }
}

/// # Safety
/// `handle` must be non-null and `path` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_save_playlist(
    handle: *mut MobilePlayerHandle,
    path: *const c_char,
) -> c_int {
    if handle.is_null() || path.is_null() {
        return 0;
    }
    if let Ok(s) = CStr::from_ptr(path).to_str() {
        if (*handle).save_playlist_file(s) {
            1
        } else {
            0
        }
    } else {
        0
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_take_snapshot(handle: *mut MobilePlayerHandle) -> c_int {
    if handle.is_null() {
        return 0;
    }
    if (*handle).take_snapshot() {
        1
    } else {
        0
    }
}

/// # Safety
/// `handle` must be non-null and `text` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_paste_text(
    handle: *mut MobilePlayerHandle,
    text: *const c_char,
) {
    if handle.is_null() || text.is_null() {
        return;
    }
    if let Ok(s) = CStr::from_ptr(text).to_str() {
        (*handle).paste_text(s);
    }
}

/// # Safety
/// `handle` must be non-null and `msg` must point to a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_show_osd(
    handle: *mut MobilePlayerHandle,
    msg: *const c_char,
) {
    if handle.is_null() || msg.is_null() {
        return;
    }
    if let Ok(s) = CStr::from_ptr(msg).to_str() {
        (*handle).show_osd(s);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_is_fullscreen(handle: *mut MobilePlayerHandle) -> c_int {
    if handle.is_null() {
        return 0;
    }
    if (*handle).is_fullscreen() {
        1
    } else {
        0
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_is_modal_open(handle: *mut MobilePlayerHandle) -> c_int {
    if handle.is_null() {
        return 0;
    }
    if (*handle).is_modal_open() {
        1
    } else {
        0
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_handle_key(handle: *mut MobilePlayerHandle, key_sym: u32) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.handle_key(key_sym);
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_modal_submit(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.handle_modal_submit();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_modal_backspace(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.handle_modal_backspace();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_next_track(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.next_track();
    }
}

/// # Safety
/// `handle` must be a valid pointer returned by `spectra_mobile_create`.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_previous_track(handle: *mut MobilePlayerHandle) {
    if handle.is_null() {
        return;
    }
    if let Ok(mut view) = (*handle).view.lock() {
        view.engine.previous_track();
    }
}

/// Returns a newly allocated UTF-8 C string containing the crate version.
/// Caller must release it with `spectra_mobile_free_string`.
#[no_mangle]
pub extern "C" fn spectra_mobile_version() -> *mut c_char {
    CString::new(env!("CARGO_PKG_VERSION"))
        .expect("static package version contains no NUL")
        .into_raw()
}

/// # Safety
/// `ptr` must be a pointer returned by `spectra_mobile_version` or null.
#[no_mangle]
pub unsafe extern "C" fn spectra_mobile_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mobile_handle_render_audio_and_touch() {
        let handle = spectra_mobile_create();
        assert!(!handle.is_null());

        let w = 640;
        let h = 360;
        let mut pixels = vec![0u32; (w * h) as usize];
        let mut pcm = vec![1.0f32; 512];

        unsafe {
            spectra_mobile_render_frame(handle, 16, w, h, pixels.as_mut_ptr());
            assert!(pixels.iter().any(|&p| p != 0));

            spectra_mobile_pull_audio(handle, pcm.as_mut_ptr(), pcm.len() as c_int);
            assert!(pcm.iter().all(|&s| s == 0.0));

            assert_eq!(spectra_mobile_get_state(handle), 0);
            spectra_mobile_set_volume(handle, 0.75);
            spectra_mobile_set_speed(handle, 1.25);

            // Click standby Open File button to verify command queue bridging
            let open_btn = (*handle)
                .view
                .lock()
                .unwrap()
                .idle_areas
                .as_ref()
                .unwrap()
                .open_file_btn;
            let handled = spectra_mobile_on_touch_down(
                handle,
                open_btn.x + 8,
                open_btn.y + 8,
                w,
                h,
            );
            assert_eq!(handled, 1);
            assert_eq!(spectra_mobile_poll_command(handle), 1);
            assert_eq!(spectra_mobile_poll_command(handle), 0);

            let ver = spectra_mobile_version();
            assert!(!ver.is_null());
            let ver_str = CStr::from_ptr(ver).to_str().unwrap();
            assert_eq!(ver_str, env!("CARGO_PKG_VERSION"));
            spectra_mobile_free_string(ver);

            spectra_mobile_destroy(handle);
        }
    }
}
