//! Cross-platform real-time audio output backend:
//! - Linux: dynamic `dlopen` of PulseAudio (`libpulse-simple.so.0` -> PipeWire/Pulse) with ALSA (`libasound.so.2`) fallback (zero `-dev` headers required)
//! - macOS & Windows: native `cpal` (CoreAudio / WASAPI)

use spectra_core::codec::media_backend::TARGET_AUDIO_RATE;
use spectra_ui::SpectraPlayerView;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct AudioOutputHandle {
    stop_flag: Arc<AtomicBool>,
    _thread: Option<JoinHandle<()>>,
    pub backend_name: String,
}

impl Drop for AudioOutputHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
    }
}

pub fn start_audio_output(view: Arc<Mutex<SpectraPlayerView>>) -> Option<AudioOutputHandle> {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);

    #[cfg(target_os = "linux")]
    {
        let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
        let handle = thread::spawn(move || {
            if run_pulse_simple(Arc::clone(&view), Arc::clone(&stop_clone), &tx).is_ok() {
                return;
            }
            if run_alsa(view, stop_clone, &tx).is_ok() {
                return;
            }
            let _ = tx.send(None);
        });
        let name = rx.recv_timeout(Duration::from_millis(800)).ok().flatten();
        if let Some(backend_name) = name {
            return Some(AudioOutputHandle {
                stop_flag,
                _thread: Some(handle),
                backend_name,
            });
        }
        stop_flag.store(true, Ordering::Release);
        None
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
        let handle = thread::spawn(move || {
            run_cpal(view, stop_clone, &tx);
        });
        let name = rx.recv_timeout(Duration::from_millis(1200)).ok().flatten();
        if let Some(backend_name) = name {
            return Some(AudioOutputHandle {
                stop_flag,
                _thread: Some(handle),
                backend_name,
            });
        }
        stop_flag.store(true, Ordering::Release);
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (view, stop_clone);
        None
    }
}

#[cfg(target_os = "linux")]
fn run_pulse_simple(
    view: Arc<Mutex<SpectraPlayerView>>,
    stop: Arc<AtomicBool>,
    ready_tx: &std::sync::mpsc::Sender<Option<String>>,
) -> Result<(), ()> {
    use std::ffi::{c_char, c_int, c_void, CString};

    #[repr(C)]
    struct PaSampleSpec {
        format: i32,
        rate: u32,
        channels: u8,
    }

    type PaSimpleNew = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const c_void,
        error: *mut c_int,
    ) -> *mut c_void;
    type PaSimpleWrite = unsafe extern "C" fn(
        s: *mut c_void,
        data: *const c_void,
        bytes: usize,
        error: *mut c_int,
    ) -> c_int;
    type PaSimpleFree = unsafe extern "C" fn(s: *mut c_void);

    let lib = unsafe { libloading::Library::new("libpulse-simple.so.0") }.map_err(|_| ())?;
    let pa_new: libloading::Symbol<PaSimpleNew> = unsafe { lib.get(b"pa_simple_new\0") }.map_err(|_| ())?;
    let pa_write: libloading::Symbol<PaSimpleWrite> = unsafe { lib.get(b"pa_simple_write\0") }.map_err(|_| ())?;
    let pa_free: libloading::Symbol<PaSimpleFree> = unsafe { lib.get(b"pa_simple_free\0") }.map_err(|_| ())?;

    let app_name = CString::new("Spectra Media Studio").unwrap();
    let stream_name = CString::new("Playback").unwrap();
    let ss = PaSampleSpec {
        format: 5, // PA_SAMPLE_FLOAT32LE
        rate: TARGET_AUDIO_RATE,
        channels: 2,
    };
    let mut err: c_int = 0;
    let handle = unsafe {
        pa_new(
            std::ptr::null(),
            app_name.as_ptr(),
            1, // PA_STREAM_PLAYBACK
            std::ptr::null(),
            stream_name.as_ptr(),
            &ss,
            std::ptr::null(),
            std::ptr::null(),
            &mut err,
        )
    };
    if handle.is_null() {
        return Err(());
    }

    let _ = ready_tx.send(Some("PulseAudio / PipeWire".to_string()));

    // 1024 stereo frames (~21.3 ms at 48 kHz) keeps A/V clock tracking tight and smooth.
    let mut pcm = vec![0.0_f32; 1024 * 2];
    while !stop.load(Ordering::Acquire) {
        let mut active = false;
        if let Ok(mut v) = view.lock() {
            active = v.engine.session.is_some()
                && matches!(v.engine.state, spectra_core::types::PlaybackState::Playing | spectra_core::types::PlaybackState::Buffering);
            if active {
                v.engine.fill_audio_output(&mut pcm);
            } else {
                pcm.fill(0.0);
            }
        }
        if !active {
            thread::sleep(Duration::from_millis(12));
            continue;
        }
        let bytes = pcm.len() * std::mem::size_of::<f32>();
        let rc = unsafe { pa_write(handle, pcm.as_ptr() as *const c_void, bytes, &mut err) };
        if rc < 0 {
            break;
        }
    }

    unsafe { pa_free(handle) };
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_alsa(
    view: Arc<Mutex<SpectraPlayerView>>,
    stop: Arc<AtomicBool>,
    ready_tx: &std::sync::mpsc::Sender<Option<String>>,
) -> Result<(), ()> {
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};

    type SndPcmOpen = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
    type SndPcmSetParams =
        unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type SndPcmWritei = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> isize;
    type SndPcmPrepare = unsafe extern "C" fn(*mut c_void) -> c_int;
    type SndPcmClose = unsafe extern "C" fn(*mut c_void) -> c_int;

    let lib = unsafe { libloading::Library::new("libasound.so.2") }.map_err(|_| ())?;
    let pcm_open: libloading::Symbol<SndPcmOpen> = unsafe { lib.get(b"snd_pcm_open\0") }.map_err(|_| ())?;
    let pcm_params: libloading::Symbol<SndPcmSetParams> =
        unsafe { lib.get(b"snd_pcm_set_params\0") }.map_err(|_| ())?;
    let pcm_writei: libloading::Symbol<SndPcmWritei> =
        unsafe { lib.get(b"snd_pcm_writei\0") }.map_err(|_| ())?;
    let pcm_prepare: libloading::Symbol<SndPcmPrepare> =
        unsafe { lib.get(b"snd_pcm_prepare\0") }.map_err(|_| ())?;
    let pcm_close: libloading::Symbol<SndPcmClose> =
        unsafe { lib.get(b"snd_pcm_close\0") }.map_err(|_| ())?;

    let dev = CString::new("default").unwrap();
    let mut pcm_ptr: *mut c_void = std::ptr::null_mut();
    if unsafe { pcm_open(&mut pcm_ptr, dev.as_ptr(), 0, 0) } < 0 || pcm_ptr.is_null() {
        return Err(());
    }
    // SND_PCM_FORMAT_S16_LE = 2, SND_PCM_ACCESS_RW_INTERLEAVED = 3
    if unsafe { pcm_params(pcm_ptr, 2, 3, 2, TARGET_AUDIO_RATE, 1, 50_000) } < 0 {
        unsafe { pcm_close(pcm_ptr) };
        return Err(());
    }

    let _ = ready_tx.send(Some("ALSA PCM".to_string()));

    // Pull and write the exact same frame count (512 stereo frames) and handle short writes.
    const ALSA_FRAMES: usize = 512;
    let mut fbuf = vec![0.0_f32; ALSA_FRAMES * 2];
    let mut ibuf = vec![0_i16; ALSA_FRAMES * 2];
    while !stop.load(Ordering::Acquire) {
        let mut active = false;
        if let Ok(mut v) = view.lock() {
            active = v.engine.session.is_some()
                && matches!(v.engine.state, spectra_core::types::PlaybackState::Playing | spectra_core::types::PlaybackState::Buffering);
            if active {
                v.engine.fill_audio_output(&mut fbuf);
            } else {
                fbuf.fill(0.0);
            }
        }
        if !active {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        for (i, &s) in fbuf.iter().enumerate() {
            ibuf[i] = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
        let mut offset = 0usize;
        while offset < ALSA_FRAMES && !stop.load(Ordering::Acquire) {
            let ptr = unsafe { ibuf.as_ptr().add(offset * 2) as *const c_void };
            let written = unsafe { pcm_writei(pcm_ptr, ptr, ALSA_FRAMES - offset) };
            if written < 0 {
                unsafe { pcm_prepare(pcm_ptr) };
                break;
            }
            if written == 0 {
                break;
            }
            offset += written as usize;
        }
    }

    unsafe { pcm_close(pcm_ptr) };
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct LinearStereoResampler {
    in_rate: f64,
    out_rate: f64,
    phase: f64,
    prev_l: f32,
    prev_r: f32,
    curr_l: f32,
    curr_r: f32,
    has_curr: bool,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl LinearStereoResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            in_rate: in_rate.max(8000) as f64,
            out_rate: out_rate.max(8000) as f64,
            phase: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            curr_l: 0.0,
            curr_r: 0.0,
            has_curr: false,
        }
    }

    /// Consumes stereo interleaved samples from `ring` with continuous fractional phase
    /// linear interpolation, eliminating aliasing and callback-boundary clicks.
    fn next_stereo_frame(&mut self, ring: &mut std::collections::VecDeque<f32>) -> (f32, f32) {
        let step = self.in_rate / self.out_rate;
        if !self.has_curr {
            if ring.len() >= 2 {
                self.prev_l = ring.pop_front().unwrap_or(0.0);
                self.prev_r = ring.pop_front().unwrap_or(0.0);
                if ring.len() >= 2 {
                    self.curr_l = ring.pop_front().unwrap_or(0.0);
                    self.curr_r = ring.pop_front().unwrap_or(0.0);
                } else {
                    self.curr_l = self.prev_l;
                    self.curr_r = self.prev_r;
                }
                self.has_curr = true;
            } else {
                // Fade gracefully to zero on underrun instead of popping.
                self.prev_l *= 0.9;
                self.prev_r *= 0.9;
                return (self.prev_l, self.prev_r);
            }
        }

        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.prev_l = self.curr_l;
            self.prev_r = self.curr_r;
            if ring.len() >= 2 {
                self.curr_l = ring.pop_front().unwrap_or(0.0);
                self.curr_r = ring.pop_front().unwrap_or(0.0);
            } else {
                self.has_curr = false;
                self.curr_l = self.prev_l * 0.9;
                self.curr_r = self.prev_r * 0.9;
                break;
            }
        }

        let t = self.phase as f32;
        let out_l = self.prev_l + (self.curr_l - self.prev_l) * t;
        let out_r = self.prev_r + (self.curr_r - self.prev_r) * t;
        self.phase += step;
        (out_l, out_r)
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn run_cpal(
    view: Arc<Mutex<SpectraPlayerView>>,
    stop: Arc<AtomicBool>,
    ready_tx: &std::sync::mpsc::Sender<Option<String>>,
) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;

    let host = cpal::default_host();
    let Some(device) = host.default_output_device() else {
        let _ = ready_tx.send(None);
        return;
    };
    let Ok(supported) = device.default_output_config() else {
        let _ = ready_tx.send(None);
        return;
    };
    let channels = supported.channels().max(1) as usize;
    let dev_rate = supported.sample_rate();
    let sample_fmt = supported.sample_format();
    let config = cpal::StreamConfig {
        channels: supported.channels(),
        sample_rate: supported.sample_rate(),
        buffer_size: cpal::BufferSize::Default,
    };

    // Dedicated jitter buffer decouples real-time CoreAudio/WASAPI callbacks from UI rendering locks.
    // 4096 stereo frames (~85 ms at 48 kHz) absorbs frame rendering spikes without silence dropouts.
    const JITTER_TARGET_SAMPLES: usize = 4096 * 2;
    const PULL_CHUNK_SAMPLES: usize = 512 * 2;
    let jitter: Arc<Mutex<VecDeque<f32>>> =
        Arc::new(Mutex::new(VecDeque::with_capacity(JITTER_TARGET_SAMPLES * 2)));

    let producer_stop = Arc::clone(&stop);
    let producer_view = Arc::clone(&view);
    let producer_jitter = Arc::clone(&jitter);
    let producer = thread::spawn(move || {
        let mut chunk = vec![0.0_f32; PULL_CHUNK_SAMPLES];
        while !producer_stop.load(Ordering::Acquire) {
            let need_more = producer_jitter
                .lock()
                .map(|q| q.len() < JITTER_TARGET_SAMPLES)
                .unwrap_or(false);
            if !need_more {
                thread::sleep(Duration::from_millis(4));
                continue;
            }
            let mut active = false;
            if let Ok(mut v) = producer_view.lock() {
                active = v.engine.session.is_some()
                    && matches!(
                        v.engine.state,
                        spectra_core::types::PlaybackState::Playing
                            | spectra_core::types::PlaybackState::Buffering
                    );
                if active {
                    v.engine.fill_audio_output(&mut chunk);
                }
            }
            if !active {
                if let Ok(mut q) = producer_jitter.lock() {
                    q.clear();
                }
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            if let Ok(mut q) = producer_jitter.lock() {
                q.extend(chunk.iter().copied());
            }
        }
    });

    let jitter_cb = Arc::clone(&jitter);
    let mut resampler = LinearStereoResampler::new(TARGET_AUDIO_RATE, dev_rate);
    let stream = match sample_fmt {
        cpal::SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                let out_frames = data.len() / channels;
                if let Ok(mut q) = jitter_cb.try_lock() {
                    for f in 0..out_frames {
                        let (fl, fr) = resampler.next_stereo_frame(&mut q);
                        let l = (fl.clamp(-1.0, 1.0) * 32767.0) as i16;
                        let r = (fr.clamp(-1.0, 1.0) * 32767.0) as i16;
                        for c in 0..channels {
                            data[f * channels + c] = if c == 0 { l } else { r };
                        }
                    }
                } else {
                    data.fill(0);
                }
            },
            |_err| {},
            None,
        ),
        cpal::SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _| {
                let out_frames = data.len() / channels;
                if let Ok(mut q) = jitter_cb.try_lock() {
                    for f in 0..out_frames {
                        let (fl, fr) = resampler.next_stereo_frame(&mut q);
                        let l = ((fl.clamp(-1.0, 1.0) + 1.0) * 32767.5) as u16;
                        let r = ((fr.clamp(-1.0, 1.0) + 1.0) * 32767.5) as u16;
                        for c in 0..channels {
                            data[f * channels + c] = if c == 0 { l } else { r };
                        }
                    }
                } else {
                    data.fill(32768);
                }
            },
            |_err| {},
            None,
        ),
        _ => device.build_output_stream(
            config,
            move |data: &mut [f32], _| {
                let out_frames = data.len() / channels;
                if let Ok(mut q) = jitter_cb.try_lock() {
                    for f in 0..out_frames {
                        let (l, r) = resampler.next_stereo_frame(&mut q);
                        for c in 0..channels {
                            data[f * channels + c] = if c == 0 { l } else { r };
                        }
                    }
                } else {
                    data.fill(0.0);
                }
            },
            |_err| {},
            None,
        ),
    };

    match stream {
        Ok(st) if st.play().is_ok() => {
            let backend = if cfg!(target_os = "macos") {
                "CoreAudio (cpal)"
            } else {
                "WASAPI (cpal)"
            };
            let _ = ready_tx.send(Some(backend.to_string()));
            while !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(25));
            }
        }
        _ => {
            stop.store(true, Ordering::Release);
            let _ = ready_tx.send(None);
        }
    }
    let _ = producer.join();
}
