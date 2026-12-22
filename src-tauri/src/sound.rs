use crate::config::{app_data_dir, load_config};
use crate::env_check::locate_binary;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::f32::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const SAMPLE_RATE: u32 = 48_000;

pub fn sounds_dir() -> PathBuf {
    let dir = app_data_dir().join("sounds");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn write_stereo_wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    let num_samples = samples.len() as u32;
    let byte_rate = SAMPLE_RATE * 2 * 2; // 48kHz * 2ch * 16-bit
    let data_size = num_samples * 2;
    let riff_size = 36 + data_size;

    let mut out = Vec::with_capacity((44 + data_size) as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());

    for &s in samples {
        let clamped = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&clamped.to_le_bytes());
    }
    fs::write(path, out).map_err(|e| format!("Failed to write wav: {e}"))
}

fn synth_tone(freq: f32, dur_s: f32, attack_s: f32, decay_rate: f32, harmonic2: f32, gain: f32) -> Vec<f32> {
    let total = (SAMPLE_RATE as f32 * dur_s) as usize;
    let attack_samples = (SAMPLE_RATE as f32 * attack_s).max(1.0);
    let mut buf = Vec::with_capacity(total);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let env_in = ((i as f32) / attack_samples).min(1.0);
        let env_out = (-t * decay_rate).exp();
        let tail_fade = if i > total.saturating_sub(480) {
            (total - i) as f32 / 480.0
        } else {
            1.0
        };
        let wave = (2.0 * PI * freq * t).sin() + harmonic2 * (2.0 * PI * freq * 2.0 * t).sin();
        buf.push(wave * env_in * env_out * tail_fade * gain);
    }
    buf
}

fn mix_into_stereo(dest: &mut [f32], offset_s: f32, mono: &[f32], pan: f32) {
    let offset = (offset_s * SAMPLE_RATE as f32) as usize;
    let l_gain = ((1.0 - pan) * 0.5).sqrt();
    let r_gain = ((1.0 + pan) * 0.5).sqrt();
    for (i, &s) in mono.iter().enumerate() {
        let idx = (offset + i) * 2;
        if idx + 1 >= dest.len() {
            break;
        }
        dest[idx] += s * l_gain;
        dest[idx + 1] += s * r_gain;
    }
}

/// Generate the built-in WAV sound effects if missing.
pub fn ensure_builtin_sounds() {
    let dir = sounds_dir();

    // 1. "chime" — Medal-style crisp two-note ascending glass chime (E5 -> B5)
    let chime_path = dir.join("chime.wav");
    if !chime_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 45 / 100]; // 0.45s
        let n1 = synth_tone(659.25, 0.24, 0.004, 14.0, 0.28, 0.35);
        let n2 = synth_tone(987.77, 0.35, 0.004, 10.5, 0.22, 0.40);
        mix_into_stereo(&mut stereo, 0.0, &n1, -0.12);
        mix_into_stereo(&mut stereo, 0.075, &n2, 0.12);
        let _ = write_stereo_wav(&chime_path, &stereo);
    }

    // 2. "snap" — Crisp tactile camera/clip snap
    let snap_path = dir.join("snap.wav");
    if !snap_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 22 / 100]; // 0.22s
        let click = synth_tone(1318.51, 0.14, 0.001, 28.0, 0.35, 0.38);
        let body = synth_tone(523.25, 0.09, 0.001, 35.0, 0.15, 0.28);
        mix_into_stereo(&mut stereo, 0.0, &body, 0.0);
        mix_into_stereo(&mut stereo, 0.012, &click, 0.0);
        let _ = write_stereo_wav(&snap_path, &stereo);
    }

    // 3. "blip" — Clean futuristic double-tap confirmation (G5 -> D6)
    let blip_path = dir.join("blip.wav");
    if !blip_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 30 / 100]; // 0.30s
        let b1 = synth_tone(783.99, 0.10, 0.003, 24.0, 0.12, 0.34);
        let b2 = synth_tone(1174.66, 0.16, 0.003, 18.0, 0.15, 0.38);
        mix_into_stereo(&mut stereo, 0.0, &b1, -0.1);
        mix_into_stereo(&mut stereo, 0.085, &b2, 0.1);
        let _ = write_stereo_wav(&blip_path, &stereo);
    }

    // 4. "pop" — Warm soft marimba/bubble pop (A4 -> E5)
    let pop_path = dir.join("pop.wav");
    if !pop_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 26 / 100]; // 0.26s
        let p1 = synth_tone(440.0, 0.11, 0.005, 22.0, 0.08, 0.38);
        let p2 = synth_tone(659.25, 0.15, 0.005, 18.0, 0.10, 0.34);
        mix_into_stereo(&mut stereo, 0.0, &p1, 0.0);
        mix_into_stereo(&mut stereo, 0.055, &p2, 0.0);
        let _ = write_stereo_wav(&pop_path, &stereo);
    }

    // 5. "sparkle" — Bright three-note ascending shimmer (C6 -> E6 -> G6)
    let sparkle_path = dir.join("sparkle.wav");
    if !sparkle_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 48 / 100]; // 0.48s
        let s1 = synth_tone(1046.50, 0.18, 0.003, 18.0, 0.22, 0.28);
        let s2 = synth_tone(1318.51, 0.20, 0.003, 16.0, 0.22, 0.30);
        let s3 = synth_tone(1567.98, 0.30, 0.003, 11.0, 0.20, 0.34);
        mix_into_stereo(&mut stereo, 0.0, &s1, -0.22);
        mix_into_stereo(&mut stereo, 0.06, &s2, 0.0);
        mix_into_stereo(&mut stereo, 0.12, &s3, 0.22);
        let _ = write_stereo_wav(&sparkle_path, &stereo);
    }

    // 6. "ping" — Clean single crystalline bell ping (A5 + E6 harmonic)
    let ping_path = dir.join("ping.wav");
    if !ping_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 40 / 100]; // 0.40s
        let fundamental = synth_tone(880.0, 0.38, 0.002, 11.0, 0.18, 0.36);
        let overtone = synth_tone(1318.51, 0.26, 0.002, 16.0, 0.10, 0.16);
        mix_into_stereo(&mut stereo, 0.0, &fundamental, 0.0);
        mix_into_stereo(&mut stereo, 0.0, &overtone, 0.0);
        let _ = write_stereo_wav(&ping_path, &stereo);
    }

    // 7. "shutter" — Snappy mechanical camera shutter double-click
    let shutter_path = dir.join("shutter.wav");
    if !shutter_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 18 / 100]; // 0.18s
        let c1 = synth_tone(1760.0, 0.05, 0.001, 55.0, 0.45, 0.36);
        let c2 = synth_tone(1100.0, 0.07, 0.001, 42.0, 0.35, 0.38);
        mix_into_stereo(&mut stereo, 0.0, &c1, -0.08);
        mix_into_stereo(&mut stereo, 0.045, &c2, 0.08);
        let _ = write_stereo_wav(&shutter_path, &stereo);
    }

    // 8. "retro" — Classic 8-bit coin/pickup chirp (B5 -> E6)
    let retro_path = dir.join("retro.wav");
    if !retro_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 34 / 100]; // 0.34s
        let r1 = synth_tone(987.77, 0.09, 0.002, 14.0, 0.40, 0.30);
        let r2 = synth_tone(1318.51, 0.24, 0.002, 12.0, 0.35, 0.34);
        mix_into_stereo(&mut stereo, 0.0, &r1, 0.0);
        mix_into_stereo(&mut stereo, 0.075, &r2, 0.0);
        let _ = write_stereo_wav(&retro_path, &stereo);
    }

    // 9. "chord" — Warm lush major-9th chime (C5 + G5 + D6)
    let chord_path = dir.join("chord.wav");
    if !chord_path.is_file() {
        let mut stereo = vec![0.0f32; (SAMPLE_RATE as usize) * 2 * 52 / 100]; // 0.52s
        let c = synth_tone(523.25, 0.46, 0.008, 8.5, 0.12, 0.26);
        let g = synth_tone(783.99, 0.46, 0.008, 9.0, 0.10, 0.24);
        let d = synth_tone(1174.66, 0.44, 0.010, 9.5, 0.08, 0.20);
        mix_into_stereo(&mut stereo, 0.0, &c, -0.18);
        mix_into_stereo(&mut stereo, 0.015, &g, 0.0);
        mix_into_stereo(&mut stereo, 0.030, &d, 0.18);
        let _ = write_stereo_wav(&chord_path, &stereo);
    }
}

fn read_wav_f32_samples(path: &Path) -> Option<(u32, u16, Vec<f32>)> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]);
    let sample_rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
    if bits != 16 {
        return None;
    }
    // Find "data" chunk
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        pos += 8;
        if id == b"data" {
            let end = (pos + size).min(bytes.len());
            let mut samples = Vec::with_capacity((end - pos) / 2);
            for chunk in bytes[pos..end].chunks_exact(2) {
                let s = i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0;
                samples.push(s);
            }
            return Some((sample_rate, channels, samples));
        }
        pos += size;
    }
    None
}

pub fn prepare_custom_sound_wav(source_path: &Path) -> Result<PathBuf, String> {
    let dest = sounds_dir().join("custom_sound.wav");
    let cfg = load_config();
    if let Some(ffmpeg) = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref()) {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-y", "-i"])
            .arg(source_path)
            .args([
                "-t",
                "5",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-sample_fmt",
                "s16",
            ])
            .arg(&dest);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().map_err(|e| format!("Failed to convert sound: {e}"))?;
        if out.status.success() && dest.is_file() {
            return Ok(dest);
        }
    }
    // Fallback: if source is already a 16-bit WAV, copy directly
    if source_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        fs::copy(source_path, &dest).map_err(|e| format!("Failed to copy sound: {e}"))?;
        return Ok(dest);
    }
    Err("Could not load custom audio file (non-WAV formats require clip processing tools).".into())
}

fn play_wav_async(path: PathBuf) {
    thread::spawn(move || {
        let Some((src_rate, src_ch, samples)) = read_wav_f32_samples(&path) else {
            return;
        };
        if samples.is_empty() {
            return;
        }
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return;
        };
        let Ok(default_cfg) = device.default_output_config() else {
            return;
        };
        let out_rate = default_cfg.sample_rate().0;
        let out_ch = default_cfg.channels() as usize;
        let mut config: cpal::StreamConfig = default_cfg.into();
        config.channels = out_ch as u16;

        // Simple linear resample if output rate differs from 48kHz
        let frames_in = samples.len() / (src_ch as usize).max(1);
        let frames_out = ((frames_in as f64) * (out_rate as f64) / (src_rate as f64)) as usize;
        let mut resampled = Vec::with_capacity(frames_out * out_ch);
        for f in 0..frames_out {
            let pos = (f as f64) * (src_rate as f64) / (out_rate as f64);
            let i0 = (pos as usize).min(frames_in.saturating_sub(1));
            for ch in 0..out_ch {
                let src_idx = i0 * (src_ch as usize) + (ch % (src_ch as usize));
                resampled.push(samples.get(src_idx).copied().unwrap_or(0.0));
            }
        }

        let mut cursor = 0usize;
        let total_len = resampled.len();
        let dur_ms = ((frames_out as u64 * 1000) / out_rate as u64).max(150) + 120;

        let Ok(stream) = device.build_output_stream(
            &config,
            move |data: &mut [f32], _| {
                for sample in data.iter_mut() {
                    if cursor < total_len {
                        *sample = resampled[cursor];
                        cursor += 1;
                    } else {
                        *sample = 0.0;
                    }
                }
            },
            |_| {},
            None,
        ) else {
            return;
        };

        if stream.play().is_ok() {
            thread::sleep(Duration::from_millis(dur_ms));
        }
    });
}

pub fn normalize_clip_sound(sound_id: &str) -> String {
    match sound_id {
        "chime" | "snap" | "blip" | "pop" | "sparkle" | "ping" | "shutter" | "retro" | "chord"
        | "custom" => sound_id.to_string(),
        _ => "chime".to_string(),
    }
}

pub fn play_sound_by_id(sound_id: &str, custom_path: Option<&str>) {
    static SOUNDS_READY: std::sync::Once = std::sync::Once::new();
    SOUNDS_READY.call_once(|| {
        ensure_builtin_sounds();
    });
    let dir = sounds_dir();
    let wav_path = match sound_id {
        "off" => return,
        "chime" | "snap" | "blip" | "pop" | "sparkle" | "ping" | "shutter" | "retro" | "chord" => {
            dir.join(format!("{sound_id}.wav"))
        }
        "custom" => {
            let cached = dir.join("custom_sound.wav");
            if cached.is_file() {
                cached
            } else if let Some(p) = custom_path {
                PathBuf::from(p)
            } else {
                return;
            }
        }
        _ => dir.join("chime.wav"),
    };
    if wav_path.is_file() {
        play_wav_async(wav_path);
    }
}

pub fn play_configured_clip_sound() {
    let cfg = load_config();
    if !cfg.clip_sound_enabled {
        return;
    }
    play_sound_by_id(&cfg.clip_sound, cfg.custom_sound_path.as_deref());
}
