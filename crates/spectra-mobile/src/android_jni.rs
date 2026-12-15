//! Android JNI bindings for `org.novaos.spectra.mobile.SpectraNative`.

use jni::objects::{JClass, JFloatArray, JIntArray, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

use crate::MobilePlayerHandle;

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_createHandle(
    _env: JNIEnv,
    _class: JClass,
) -> jlong {
    Box::into_raw(Box::new(MobilePlayerHandle::new())) as jlong
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_destroyHandle(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            drop(Box::from_raw(handle as *mut MobilePlayerHandle));
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_openPath(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    path: JString,
) {
    if handle == 0 {
        return;
    }
    let Ok(rust_path) = env.get_string(&path) else {
        return;
    };
    let s: String = rust_path.into();
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).open_path(&s);
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_loadSubtitle(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    path: JString,
) -> jboolean {
    if handle == 0 {
        return JNI_FALSE;
    }
    let Ok(rust_path) = env.get_string(&path) else {
        return JNI_FALSE;
    };
    let s: String = rust_path.into();
    let ok = unsafe { (*(handle as *mut MobilePlayerHandle)).load_subtitle_file(&s) };
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_play(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.play();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_pause(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.pause();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_togglePlay(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.toggle_play();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_stop(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.stop();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_seek(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    target_ms: jlong,
) {
    if handle != 0 && target_ms >= 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.seek(target_ms as u64);
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_setVolume(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    volume: jfloat,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.audio.set_volume(volume);
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_onTouchDown(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    x: jint,
    y: jint,
    width: jint,
    height: jint,
) -> jboolean {
    if handle == 0 || width <= 0 || height <= 0 {
        return JNI_FALSE;
    }
    let handled = unsafe {
        (*(handle as *mut MobilePlayerHandle)).on_touch_down(x, y, width as usize, height as usize)
    };
    if handled {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_onTouchMove(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    x: jint,
    y: jint,
    is_down: jboolean,
    width: jint,
    height: jint,
) {
    if handle == 0 || width <= 0 || height <= 0 {
        return;
    }
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).on_touch_move(
            x,
            y,
            is_down == JNI_TRUE,
            width as usize,
            height as usize,
        );
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_onTouchUp(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            (*(handle as *mut MobilePlayerHandle)).on_touch_up();
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_pollCommand(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    if handle == 0 {
        return 0;
    }
    unsafe { (*(handle as *mut MobilePlayerHandle)).poll_command_code() }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_renderFrame(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    delta_ms: jlong,
    width: jint,
    height: jint,
    argb_out: JIntArray,
) {
    if handle == 0 || width <= 0 || height <= 0 || delta_ms < 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let Some(pixel_count) = w.checked_mul(h) else {
        return;
    };

    let Ok(arr_len) = env.get_array_length(&argb_out) else {
        return;
    };
    if (arr_len as usize) < pixel_count {
        return;
    }

    let mut scratch = match unsafe { (*(handle as *mut MobilePlayerHandle)).frame_argb.lock() } {
        Ok(g) => g,
        Err(_) => return,
    };
    if scratch.len() != pixel_count {
        scratch.resize(pixel_count, 0xFF00_0000);
    }
    if let Ok(mut view) = unsafe { (*(handle as *mut MobilePlayerHandle)).view.lock() } {
        view.tick(delta_ms as u64);
        view.render(&mut scratch[..pixel_count], w, h);
    }

    // Reinterpret ARGB u32 slice as JNI jint slice (identical 32-bit layout) without extra Vec allocation.
    let jint_slice =
        unsafe { std::slice::from_raw_parts(scratch.as_ptr() as *const jint, pixel_count) };
    let _ = env.set_int_array_region(&argb_out, 0, jint_slice);
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_pullAudio(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    pcm_out: JFloatArray,
) {
    if handle == 0 {
        return;
    }
    let Ok(len) = env.get_array_length(&pcm_out) else {
        return;
    };
    if len <= 0 {
        return;
    }

    let mut local_pcm = vec![0.0f32; len as usize];
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).pull_audio(&mut local_pcm);
    }
    let _ = env.set_float_array_region(&pcm_out, 0, &local_pcm);
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getPositionMs(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    if handle == 0 {
        return 0;
    }
    unsafe {
        (*(handle as *mut MobilePlayerHandle))
            .view
            .lock()
            .map(|v| v.engine.position_ms as jlong)
            .unwrap_or(0)
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getDurationMs(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jlong {
    if handle == 0 {
        return 0;
    }
    unsafe {
        (*(handle as *mut MobilePlayerHandle))
            .view
            .lock()
            .map(|v| v.engine.metadata.duration_ms as jlong)
            .unwrap_or(0)
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getState(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    if handle == 0 {
        return 0;
    }
    unsafe {
        (*(handle as *mut MobilePlayerHandle))
            .view
            .lock()
            .map(|v| crate::state_to_code(v.engine.state))
            .unwrap_or(0)
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_openDirectory(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    path: JString,
) {
    if handle == 0 {
        return;
    }
    let Ok(rust_path) = env.get_string(&path) else {
        return;
    };
    let s: String = rust_path.into();
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).open_directory(&s);
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_savePlaylist(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    path: JString,
) -> jboolean {
    if handle == 0 {
        return JNI_FALSE;
    }
    let Ok(rust_path) = env.get_string(&path) else {
        return JNI_FALSE;
    };
    let s: String = rust_path.into();
    let ok = unsafe { (*(handle as *mut MobilePlayerHandle)).save_playlist_file(&s) };
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getPlaylistM3u8(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jni::sys::jstring {
    if handle == 0 {
        return std::ptr::null_mut();
    }
    let m3u = unsafe { (*(handle as *mut MobilePlayerHandle)).playlist_m3u8() };
    env.new_string(m3u)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_takeSnapshot(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jboolean {
    if handle == 0 {
        return JNI_FALSE;
    }
    if unsafe { (*(handle as *mut MobilePlayerHandle)).take_snapshot() } {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_pasteText(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    text: JString,
) {
    if handle == 0 {
        return;
    }
    let Ok(rust_text) = env.get_string(&text) else {
        return;
    };
    let s: String = rust_text.into();
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).paste_text(&s);
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_showOsd(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    msg: JString,
) {
    if handle == 0 {
        return;
    }
    let Ok(rust_msg) = env.get_string(&msg) else {
        return;
    };
    let s: String = rust_msg.into();
    unsafe {
        (*(handle as *mut MobilePlayerHandle)).show_osd(&s);
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_isFullscreen(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jboolean {
    if handle == 0 {
        return JNI_FALSE;
    }
    if unsafe { (*(handle as *mut MobilePlayerHandle)).is_fullscreen() } {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_nextTrack(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.next_track();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_previousTrack(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.previous_track();
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_openMultiplePaths(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    paths: jni::objects::JObjectArray,
) {
    if handle == 0 {
        return;
    }
    let Ok(len) = env.get_array_length(&paths) else {
        return;
    };
    let mut collected = Vec::with_capacity(len.max(0) as usize);
    for i in 0..len {
        if let Ok(obj) = env.get_object_array_element(&paths, i) {
            let jstr = JString::from(obj);
            let rust_str: Option<String> = env.get_string(&jstr).ok().map(Into::into);
            if let Some(s) = rust_str {
                collected.push(s);
            }
        }
    }
    if !collected.is_empty() {
        unsafe {
            (*(handle as *mut MobilePlayerHandle)).open_multiple_paths(&collected);
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_setExternalVideoSurface(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    active: jboolean,
) {
    if handle != 0 {
        unsafe {
            (*(handle as *mut MobilePlayerHandle)).set_external_video_surface(active == JNI_TRUE);
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_setControlsVisible(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    visible: jboolean,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                let show = visible == JNI_TRUE;
                view.show_controls = show;
                if !show {
                    view.menubar_state.active_menu = None;
                    view.show_effects = false;
                    view.show_playlist = false;
                    view.show_info = false;
                    view.show_about = false;
                }
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_setDurationMs(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    duration_ms: jlong,
) {
    if handle != 0 && duration_ms > 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.metadata.duration_ms = duration_ms as u64;
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getVolume(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jfloat {
    if handle == 0 {
        return 1.0;
    }
    unsafe {
        (*(handle as *mut MobilePlayerHandle))
            .view
            .lock()
            .map(|v| v.engine.audio.volume)
            .unwrap_or(1.0)
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_seekRelative(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    delta_ms: jlong,
) {
    if handle != 0 {
        unsafe {
            if let Ok(mut view) = (*(handle as *mut MobilePlayerHandle)).view.lock() {
                view.engine.seek_relative(delta_ms);
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_novaos_spectra_mobile_SpectraNative_getVersion(
    env: JNIEnv,
    _class: JClass,
) -> jni::sys::jstring {
    env.new_string(env!("CARGO_PKG_VERSION"))
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
