//! REREAL Spitit v3: Thread-Safe Audio Recorder with WASAPI & 16kHz Resampling.
//! Complies with Sections 3.4, 3.5, 4.3, 4.5:
//! 1. Thread-safe architecture: cpal::Stream lives exclusively on a dedicated audio thread (zero unsafe Send/Sync).
//! 2. Real-time mic level streaming (30-50 Hz) with noise-floor filtering.
//! 3. Hard 90-second max limit with 10-second countdown notifications and automatic stop.
//! 4. Silence trimming before upload (leading and trailing dead air trimmed with safety pad).
//! 5. Microphone device selection with fallback to system default.
//! 6. Honest error diagnostics for device failure, permissions, and mute.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub const BUILT_IN_PREFERRED: &str = "Built-in mic (preferred)";
pub const TARGET_SAMPLE_RATE: u32 = 16000;
pub const MIN_DURATION_SECS: f32 = 0.25;
pub const MAX_DURATION_SECS: f32 = 90.0;
pub const COUNTDOWN_THRESHOLD_SECS: f32 = 80.0;
pub const DEFAULT_SILENCE_THRESHOLD: f32 = 0.0002;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

enum AudioCommand {
    Start {
        device_name: String,
        quiet_voice: bool,
        reply: Sender<Result<(), String>>,
    },
    Stop {
        reply: Sender<Result<Option<Vec<u8>>, String>>,
    },
    Cancel,
}

pub struct AudioRecorder {
    cmd_tx: Sender<AudioCommand>,
    #[allow(dead_code)]
    is_recording: Arc<AtomicBool>,
    last_duration_secs: Arc<Mutex<f32>>,
}

impl AudioRecorder {
    pub fn new<FLevel, FCountdown, FAutoStop>(
        on_mic_level: FLevel,
        on_countdown: FCountdown,
        on_auto_stop: FAutoStop,
    ) -> Self
    where
        FLevel: Fn(f32, [f32; 5]) + Send + 'static,
        FCountdown: Fn(u32) + Send + 'static,
        FAutoStop: Fn() + Send + 'static,
    {
        let (cmd_tx, cmd_rx) = channel::<AudioCommand>();
        let is_recording = Arc::new(AtomicBool::new(false));
        let last_duration_secs = Arc::new(Mutex::new(0.0f32));

        let is_rec_worker = Arc::clone(&is_recording);
        let last_dur_worker = Arc::clone(&last_duration_secs);

        // Dedicated audio worker thread — keeps cpal::Stream completely contained
        thread::spawn(move || {
            run_audio_worker(
                cmd_rx,
                is_rec_worker,
                last_dur_worker,
                on_mic_level,
                on_countdown,
                on_auto_stop,
            );
        });

        Self {
            cmd_tx,
            is_recording,
            last_duration_secs,
        }
    }

    #[allow(dead_code)]
    pub fn is_recording(&self) -> bool {
        self.is_recording.load(Ordering::SeqCst)
    }

    pub fn get_last_duration(&self) -> f32 {
        *self.last_duration_secs.lock().unwrap()
    }

    pub fn start(&self, device_name: String, quiet_voice: bool) -> Result<(), String> {
        let (tx, rx) = channel();
        self.cmd_tx
            .send(AudioCommand::Start {
                device_name,
                quiet_voice,
                reply: tx,
            })
            .map_err(|e| format!("Audio thread communication error: {e}"))?;
        rx.recv()
            .map_err(|e| format!("Audio thread reply error: {e}"))?
    }

    pub fn stop(&self) -> Result<Option<Vec<u8>>, String> {
        let (tx, rx) = channel();
        self.cmd_tx
            .send(AudioCommand::Stop { reply: tx })
            .map_err(|e| format!("Audio thread communication error: {e}"))?;
        rx.recv()
            .map_err(|e| format!("Audio thread reply error: {e}"))?
    }

    pub fn cancel(&self) {
        let _ = self.cmd_tx.send(AudioCommand::Cancel);
    }
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();

    let mut list = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for d in devices {
            if let Ok(name) = d.name() {
                let is_default = name == default_name;
                list.push(AudioDeviceInfo { name, is_default });
            }
        }
    }
    list
}

pub fn check_windows_mic_privacy() -> Result<(), String> {
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ,
        };

        let subkeys = [
            "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\0",
            "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged\0",
        ];

        let val_name: Vec<u16> = "Value\0".encode_utf16().collect();

        for (idx, subkey_str) in subkeys.iter().enumerate() {
            let subkey_wide: Vec<u16> = subkey_str.encode_utf16().collect();
            for root_hkey in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
                let mut hkey = HKEY::default();
                if RegOpenKeyExW(
                    root_hkey,
                    PCWSTR(subkey_wide.as_ptr()),
                    0,
                    KEY_READ,
                    &mut hkey,
                )
                .is_ok()
                {
                    let mut buf = [0u16; 32];
                    let mut buf_len = (buf.len() * 2) as u32;
                    let res = RegQueryValueExW(
                        hkey,
                        PCWSTR(val_name.as_ptr()),
                        None,
                        None,
                        Some(buf.as_mut_ptr() as *mut u8),
                        Some(&mut buf_len),
                    );
                    let _ = RegCloseKey(hkey);

                    if res.is_ok() {
                        let len = (buf_len / 2) as usize;
                        let val_str = String::from_utf16_lossy(&buf[..len])
                            .trim_matches(char::from(0))
                            .to_lowercase();
                        if val_str.contains("deny") {
                            if idx == 0 {
                                return Err("ERR_MIC_PRIVACY_GLOBAL: Windows microphone access is turned off globally in Privacy Settings.".into());
                            } else {
                                return Err("ERR_MIC_PRIVACY_APPS: Desktop app microphone access is turned off in Windows Privacy Settings.".into());
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn build_input_stream_for_config(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    buf: Arc<Mutex<Vec<i16>>>,
    rec_flag: Arc<AtomicBool>,
    counter: Arc<std::sync::atomic::AtomicUsize>,
) -> Result<cpal::Stream, String> {
    let channels = config.channels() as usize;
    let err_fn = |err| eprintln!("[Spitit Audio Stream Error] {err}");

    match config.sample_format() {
        cpal::SampleFormat::F32 => device
            .build_input_stream(
                &config.clone().into(),
                move |data: &[f32], _: &_| {
                    if !rec_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut b = buf.lock().unwrap();
                    for frame in data.chunks(channels) {
                        let sum: f32 = frame.iter().copied().sum();
                        let mono = sum / channels as f32;
                        let sample_i16 = (mono.clamp(-1.0, 1.0) * 32767.0) as i16;
                        b.push(sample_i16);
                    }
                    counter.fetch_add(data.len() / channels, Ordering::Relaxed);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("{e}")),
        cpal::SampleFormat::I16 => device
            .build_input_stream(
                &config.clone().into(),
                move |data: &[i16], _: &_| {
                    if !rec_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut b = buf.lock().unwrap();
                    for frame in data.chunks(channels) {
                        let sum: i32 = frame.iter().map(|&s| s as i32).sum();
                        let mono = (sum / channels as i32) as i16;
                        b.push(mono);
                    }
                    counter.fetch_add(data.len() / channels, Ordering::Relaxed);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("{e}")),
        cpal::SampleFormat::I32 => device
            .build_input_stream(
                &config.clone().into(),
                move |data: &[i32], _: &_| {
                    if !rec_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut b = buf.lock().unwrap();
                    for frame in data.chunks(channels) {
                        let sum: i64 = frame.iter().map(|&s| s as i64).sum();
                        let mono = (sum / channels as i64) as i32;
                        let sample_i16 = (mono >> 16) as i16;
                        b.push(sample_i16);
                    }
                    counter.fetch_add(data.len() / channels, Ordering::Relaxed);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("{e}")),
        cpal::SampleFormat::U16 => device
            .build_input_stream(
                &config.clone().into(),
                move |data: &[u16], _: &_| {
                    if !rec_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut b = buf.lock().unwrap();
                    for frame in data.chunks(channels) {
                        let sum: i32 = frame.iter().map(|&s| s as i32 - 32768).sum();
                        let mono = (sum / channels as i32) as i16;
                        b.push(mono);
                    }
                    counter.fetch_add(data.len() / channels, Ordering::Relaxed);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("{e}")),
        fmt => Err(format!(
            "ERR_AUDIO_FORMAT: Unsupported sample format {fmt:?}"
        )),
    }
}

fn run_audio_worker<FLevel, FCountdown, FAutoStop>(
    cmd_rx: Receiver<AudioCommand>,
    is_rec_flag: Arc<AtomicBool>,
    last_dur_store: Arc<Mutex<f32>>,
    on_mic_level: FLevel,
    on_countdown: FCountdown,
    on_auto_stop: FAutoStop,
) where
    FLevel: Fn(f32, [f32; 5]) + Send + 'static,
    FCountdown: Fn(u32) + Send + 'static,
    FAutoStop: Fn() + Send + 'static,
{
    let mut active_stream: Option<cpal::Stream> = None;
    let mut audio_buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::new()));
    let mut stream_sample_rate = TARGET_SAMPLE_RATE;
    let mut start_instant: Option<Instant> = None;
    let mut last_countdown_secs = 0u32;
    let mut quiet_mode = false;

    let sample_counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    loop {
        // Non-blocking poll for commands with a short timeout to handle live RMS level updates & 90s auto-stop
        match cmd_rx.recv_timeout(Duration::from_millis(25)) {
            Ok(AudioCommand::Start {
                device_name,
                quiet_voice,
                reply,
            }) => {
                if is_rec_flag.load(Ordering::SeqCst) {
                    let _ = reply.send(Ok(()));
                    continue;
                }

                last_countdown_secs = 0;
                let host = cpal::default_host();

                quiet_mode = quiet_voice;
                let device = if device_name == "System default" || device_name.is_empty() {
                    host.default_input_device()
                } else {
                    let preferred = host.input_devices().ok().and_then(|devices| {
                        devices
                            .filter_map(|d| d.name().ok().map(|name| (d, name)))
                            .filter_map(|(d, name)| {
                                if device_name == BUILT_IN_PREFERRED {
                                    built_in_score(&name).map(|score| (score, d))
                                } else {
                                    (name == device_name).then_some((0, d))
                                }
                            })
                            .max_by_key(|(score, _)| *score)
                            .map(|(_, d)| d)
                    });
                    preferred.or_else(|| host.default_input_device())
                };

                let device = match device {
                    Some(d) => d,
                    None => {
                        let _ = reply.send(Err("ERR_NO_DEVICE: No audio input device found. Check your microphone in Windows Settings.".into()));
                        continue;
                    }
                };

                let config = match device.default_input_config() {
                    Ok(c) => c,
                    Err(err) => {
                        // Fallback: search supported_input_configs
                        let mut fallback_config = None;
                        if let Ok(mut configs) = device.supported_input_configs() {
                            if let Some(supp) = configs.next() {
                                let rate = cpal::SampleRate(48000)
                                    .clamp(supp.min_sample_rate(), supp.max_sample_rate());
                                fallback_config = Some(supp.with_sample_rate(rate));
                            }
                        }
                        match fallback_config {
                            Some(c) => c,
                            None => {
                                let _ = reply.send(Err(format!(
                                    "ERR_DEVICE_BUSY: Failed to access microphone ({err})."
                                )));
                                continue;
                            }
                        }
                    }
                };

                let dev_rate = config.sample_rate().0;
                stream_sample_rate = dev_rate;

                audio_buffer = Arc::new(Mutex::new(Vec::with_capacity(dev_rate as usize * 10)));
                let buf_clone = Arc::clone(&audio_buffer);
                let rec_flag_clone = Arc::clone(&is_rec_flag);
                let counter_clone = Arc::clone(&sample_counter);

                let mut stream_res = build_input_stream_for_config(
                    &device,
                    &config,
                    Arc::clone(&buf_clone),
                    Arc::clone(&rec_flag_clone),
                    Arc::clone(&counter_clone),
                );

                if stream_res.is_err() {
                    thread::sleep(Duration::from_millis(45));
                    stream_res = build_input_stream_for_config(
                        &device,
                        &config,
                        Arc::clone(&buf_clone),
                        Arc::clone(&rec_flag_clone),
                        Arc::clone(&counter_clone),
                    );
                }

                match stream_res {
                    Ok(stream) => {
                        let mut play_res = stream.play();
                        if play_res.is_err() {
                            thread::sleep(Duration::from_millis(35));
                            play_res = stream.play();
                        }
                        if let Err(e) = play_res {
                            let _ = reply.send(Err(format!(
                                "ERR_DEVICE_BUSY: Could not start audio stream: {e}"
                            )));
                            continue;
                        }
                        active_stream = Some(stream);
                        is_rec_flag.store(true, Ordering::SeqCst);
                        start_instant = Some(Instant::now());
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => {
                        if let Err(priv_err) = check_windows_mic_privacy() {
                            let _ = reply.send(Err(priv_err));
                        } else {
                            let _ = reply.send(Err(format!(
                                "ERR_PERMISSION_DENIED: Failed to initialize microphone: {e}. Check microphone privacy settings in Windows."
                            )));
                        }
                    }
                }
            }

            Ok(AudioCommand::Stop { reply }) => {
                is_rec_flag.store(false, Ordering::SeqCst);
                if let Some(s) = active_stream.take() {
                    let _ = s.pause();
                }

                let elapsed = start_instant
                    .map(|t| t.elapsed().as_secs_f32().min(MAX_DURATION_SECS))
                    .unwrap_or(0.0);
                *last_dur_store.lock().unwrap() = elapsed;
                start_instant = None;

                if elapsed < MIN_DURATION_SECS {
                    let _ = reply.send(Ok(None));
                    continue;
                }

                let raw_samples = {
                    let mut buf = audio_buffer.lock().unwrap();
                    buf.truncate((stream_sample_rate as f32 * MAX_DURATION_SECS) as usize);
                    std::mem::take(&mut *buf)
                };

                if raw_samples.is_empty() {
                    if let Err(e) = check_windows_mic_privacy() {
                        let _ = reply.send(Err(e));
                    } else {
                        let _ = reply.send(Err("ERR_NO_SPEECH: We couldn't hear you. Microphone input was silent or muted in Windows.".into()));
                    }
                    continue;
                }

                if !quiet_mode && is_silent(&raw_samples, DEFAULT_SILENCE_THRESHOLD) {
                    let _ = reply.send(Err("ERR_NO_SPEECH: The microphone signal was silent or below the capture threshold.".into()));
                    continue;
                }
                let resampled = resample_to_16k(&raw_samples, stream_sample_rate);
                let audio_samples = if quiet_mode {
                    prepare_quiet_audio(&resampled)
                } else {
                    let trimmed =
                        trim_silence(&resampled, TARGET_SAMPLE_RATE, trim_threshold(&resampled));
                    if trimmed.is_empty() {
                        resampled
                    } else {
                        trimmed
                    }
                };

                if audio_samples.is_empty() {
                    let _ = reply.send(Err(
                        "ERR_NO_SPEECH: We couldn't hear you. No audible speech detected.".into(),
                    ));
                    continue;
                }

                // Encode to in-memory WAV
                match encode_wav(&audio_samples, TARGET_SAMPLE_RATE) {
                    Ok(wav) => {
                        let _ = reply.send(Ok(Some(wav)));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(format!("ERR_ENCODE: WAV encoding error: {e}")));
                    }
                }
            }

            Ok(AudioCommand::Cancel) => {
                is_rec_flag.store(false, Ordering::SeqCst);
                if let Some(s) = active_stream.take() {
                    let _ = s.pause();
                }
                audio_buffer.lock().unwrap().clear();
                start_instant = None;
            }

            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Audio loop heartbeat: compute mic level & check duration
                if is_rec_flag.load(Ordering::SeqCst) {
                    if let Some(start_t) = start_instant {
                        let elapsed = start_t.elapsed().as_secs_f32();

                        if elapsed >= MAX_DURATION_SECS {
                            // Freeze capture now, but preserve the buffer for the queued Stop.
                            is_rec_flag.store(false, Ordering::SeqCst);
                            on_auto_stop();
                            continue;
                        }
                        if elapsed >= COUNTDOWN_THRESHOLD_SECS {
                            let remaining = (MAX_DURATION_SECS - elapsed).ceil() as u32;
                            if remaining != last_countdown_secs {
                                last_countdown_secs = remaining;
                                on_countdown(remaining);
                            }
                        }

                        let (level, bands) = {
                            let buf = audio_buffer.lock().unwrap();
                            let window = (stream_sample_rate as usize / 33).min(buf.len());
                            voice_levels(&buf[buf.len() - window..], stream_sample_rate, quiet_mode)
                        };
                        on_mic_level(level, bands);
                    }
                }
            }

            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
        }
    }
}

/// Real band energies, from bass (left) to consonants/highs (right).
/// The lightweight crossover is for visualization, not speech classification.
fn voice_levels(samples: &[i16], rate: u32, quiet_voice: bool) -> (f32, [f32; 5]) {
    if samples.len() < 64 {
        return (0.0, [0.0; 5]);
    }
    let cutoff = [220.0_f32, 500.0, 1050.0, 2400.0];
    let coefficients = cutoff.map(|f| 1.0 - (-std::f32::consts::TAU * f / rate as f32).exp());
    let scale = 1.0 / 32768.0;
    let mut low = [samples[0] as f32 * scale; 4];
    let mut energy = [0.0_f32; 5];
    let mut sum = 0.0;
    for &sample in samples {
        let x = sample as f32 * scale;
        sum += x * x;
        for i in 0..4 {
            low[i] += coefficients[i] * (x - low[i]);
        }
        let parts = [
            low[0],
            low[1] - low[0],
            low[2] - low[1],
            low[3] - low[2],
            x - low[3],
        ];
        for (total, part) in energy.iter_mut().zip(parts) {
            *total += part * part;
        }
    }
    let rms = (sum / samples.len() as f32).sqrt();
    let db = 20.0 * rms.max(1e-6).log10();
    // Soft knee gives faint but real input more movement without inventing motion.
    let floor = if quiet_voice { -68.0 } else { -59.0 };
    let level = ((db - floor) / (-12.0 - floor)).clamp(0.0, 1.0).powf(0.8);
    let bands = energy.map(|e| level * (1.7 * (e / sum.max(1e-12)).sqrt()).min(1.0));
    (level, bands)
}

// WASAPI endpoint names don't universally identify hardware as internal. Prefer
// explicit internal/array names, exclude recognizable external/virtual inputs,
// and otherwise follow the system default. An explicit user choice wins.
fn built_in_score(name: &str) -> Option<u8> {
    let n = name.to_lowercase();
    if [
        "usb",
        "bluetooth",
        "headset",
        "webcam",
        "virtual",
        "stereo mix",
        "hands-free",
        "external",
    ]
    .iter()
    .any(|s| n.contains(*s))
    {
        return None;
    }
    if ["built-in", "internal mic", "integrated mic"]
        .iter()
        .any(|s| n.contains(*s))
    {
        Some(2)
    } else if ["microphone array", "mic array", "digital microphone array"]
        .iter()
        .any(|s| n.contains(*s))
    {
        Some(1)
    } else {
        None
    }
}

fn prepare_quiet_audio(samples: &[i16]) -> Vec<i16> {
    // Don't reject a quiet phrase just because the rest of the clip is a pause.
    // Require two energetic 20ms windows; non-speech is also checked by Whisper.
    let active = samples
        .chunks(TARGET_SAMPLE_RATE as usize / 50)
        .map(rms)
        .filter(|&level| level >= 0.00012);
    let (count, peak_window) =
        active.fold((0, 0.0_f32), |(n, peak), level| (n + 1, peak.max(level)));
    if count < 2 {
        return Vec::new();
    }
    // Preserve the original edges (and all pauses). One bounded gain per clip
    // prevents pumping and won't pretend to separate speech from steady noise.
    let peak = samples
        .iter()
        .map(|&s| (s as f32).abs())
        .fold(0.0_f32, f32::max);
    let gain = (0.035 / peak_window)
        .min(4.0)
        .min(30000.0 / peak.max(1.0))
        .max(1.0);
    samples
        .iter()
        .map(|&s| (s as f32 * gain).round() as i16)
        .collect()
}

fn trim_threshold(samples: &[i16]) -> f32 {
    // Never set the edge gate above a small fraction of a quiet mic's peak RMS.
    let peak = samples
        .chunks(TARGET_SAMPLE_RATE as usize / 50)
        .map(rms)
        .fold(0.0_f32, f32::max);
    (peak * 0.08).clamp(DEFAULT_SILENCE_THRESHOLD, 0.004)
}

/// Trim leading/trailing silence with a pad; never cut gaps within speech.
pub fn trim_silence(samples: &[i16], sample_rate: u32, threshold: f32) -> Vec<i16> {
    let window = (sample_rate as usize / 50).max(64);
    let pad = (sample_rate as usize * 18 / 100).max(128);
    let chunks = samples.chunks(window);
    let Some(first) = chunks.clone().position(|s| !is_silent(s, threshold)) else {
        return Vec::new();
    };
    let last = chunks.clone().len() - chunks.rev().position(|s| !is_silent(s, threshold)).unwrap();
    let start = (first * window).saturating_sub(pad);
    let end = (last * window + pad).min(samples.len());
    samples[start..end].to_vec()
}

/// Resamples any source sample rate to exact 16kHz mono using linear interpolation.
pub fn resample_to_16k(input: &[i16], from_rate: u32) -> Vec<i16> {
    if from_rate == TARGET_SAMPLE_RATE || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from_rate as f64 / TARGET_SAMPLE_RATE as f64;
    let target_len = ((input.len() as f64) / ratio).round() as usize;
    let mut output = Vec::with_capacity(target_len);

    for i in 0..target_len {
        let src_idx = (i as f64) * ratio;
        let idx0 = src_idx.floor() as usize;
        let idx1 = (idx0 + 1).min(input.len().saturating_sub(1));
        let frac = src_idx - (idx0 as f64);
        let s0 = input[idx0] as f64;
        let s1 = input[idx1] as f64;
        let interpolated = s0 + frac * (s1 - s0);
        output.push(interpolated.round().clamp(-32768.0, 32767.0) as i16);
    }
    output
}

/// Calculate RMS volume and test if below threshold.
pub fn is_silent(samples: &[i16], threshold: f32) -> bool {
    samples.is_empty() || rms(samples) < threshold
}

fn rms(samples: &[i16]) -> f32 {
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let norm = s as f64 / 32768.0;
            norm * norm
        })
        .sum();
    (sum_sq / samples.len().max(1) as f64).sqrt() as f32
}

/// Encode int16 PCM samples to in-memory WAV bytes.
pub fn encode_wav(samples: &[i16], sample_rate: u32) -> Result<Vec<u8>, String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)
            .map_err(|e| format!("Failed to create WavWriter: {e}"))?;
        for &sample in samples {
            writer
                .write_sample(sample)
                .map_err(|e| format!("Wav write error: {e}"))?;
        }
        writer
            .finalize()
            .map_err(|e| format!("Wav finalize error: {e}"))?;
    }

    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_voice_keeps_soft_words_and_edges_without_pumping_silence() {
        let mut clip = vec![0; 32_000];
        clip[0..960].fill(6);
        clip[31_040..].fill(-8);
        assert!(is_silent(&clip, DEFAULT_SILENCE_THRESHOLD));
        let enhanced = prepare_quiet_audio(&clip);
        assert_eq!(enhanced.len(), clip.len());
        assert!(enhanced[0] > 6 && enhanced[31_999] < -8);
        assert_eq!(enhanced[2000], 0);
        assert!(prepare_quiet_audio(&[0; 3200]).is_empty());
        assert_eq!(built_in_score("Microphone Array (Realtek Audio)"), Some(1));
        assert_eq!(built_in_score("Microphone Array (USB Webcam)"), None);
    }

    #[test]
    fn meter_is_flat_in_silence_and_tracks_bass_and_loudness() {
        let tone = |hz: f32, amp: f32| -> Vec<i16> {
            (0..1440)
                .map(|i| (amp * (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin()) as i16)
                .collect()
        };
        assert_eq!(voice_levels(&[0; 1440], 48000, false), (0.0, [0.0; 5]));
        let (baseline, bass) = voice_levels(&tone(130.0, 1000.0), 48000, false);
        let (louder, _) = voice_levels(&tone(130.0, 4000.0), 48000, false);
        let (_, highs) = voice_levels(&tone(3400.0, 1000.0), 48000, false);
        assert!(louder > baseline);
        assert!(bass[0] > bass[4] && highs[4] > highs[0]);
    }

    #[test]
    fn trimming_keeps_quiet_speech_and_internal_pauses() {
        let mut audio = vec![4; 8000];
        audio.extend([45; 3200]);
        audio.extend([4; 6000]);
        audio.extend([45; 3200]);
        audio.extend([4; 8000]);
        let out = trim_silence(&audio, 16000, trim_threshold(&audio));
        assert!(out.len() < audio.len());
        assert_eq!(out.iter().filter(|&&s| s == 45).count(), 6400);
        assert!(out.windows(6000).any(|w| w.iter().all(|&s| s == 4)));
    }

    #[test]
    fn test_resampling() {
        // 48kHz to 16kHz
        let input: Vec<i16> = (0..4800).map(|i| (i % 100) as i16).collect();
        let resampled = resample_to_16k(&input, 48000);
        assert_eq!(resampled.len(), 1600);
    }

    #[test]
    fn test_silence_detection() {
        let zeroes = vec![0i16; 1600];
        assert!(is_silent(&zeroes, DEFAULT_SILENCE_THRESHOLD));

        let loud_sine: Vec<i16> = (0..1600)
            .map(|i| ((i as f64 * 0.1).sin() * 20000.0) as i16)
            .collect();
        assert!(!is_silent(&loud_sine, DEFAULT_SILENCE_THRESHOLD));
    }

    #[test]
    fn test_trim_silence() {
        let mut audio = vec![0i16; 3200]; // 200ms silence
        let speech: Vec<i16> = (0..3200)
            .map(|i| ((i as f64 * 0.1).sin() * 20000.0) as i16)
            .collect();
        audio.extend_from_slice(&speech); // 200ms speech
        audio.extend_from_slice(&vec![0i16; 3200]); // 200ms silence

        let trimmed = trim_silence(&audio, 16000, DEFAULT_SILENCE_THRESHOLD);
        assert!(!trimmed.is_empty());
        assert!(trimmed.len() < audio.len());
    }
}
