use crate::desktop_audio::PcmAudioStream;
use crate::color_convert::{FrameLayout, GpuNv12Converter};
use crate::wgc_capture::{GpuContext, WgcFrameSource};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING, Interface};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_PeakConstrainedVBR, eAVEncH264VLevel5_1, eAVEncH264VLevel5_2,
    eAVEncH264VProfile_High, ICodecAPI,
    IMFAttributes, IMFDXGIDeviceManager, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer,
    MF_SINK_WRITER_D3D_MANAGER, IMFMediaBuffer, IMFSample, IMFSinkWriter, MFAudioFormat_AAC,
    MFAudioFormat_Float, MFCreateAttributes, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFNominalRange_16_235, MFShutdown, MFStartup, MFVideoChromaSubsampling_MPEG2,
    MFVideoFormat_AV1, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
    MFVideoTransferMatrix_BT709, CODECAPI_AVEncCommonBufferSize, CODECAPI_AVEncCommonLowLatency,
    CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonQuality,
    CODECAPI_AVEncCommonQualityVsSpeed, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncH264CABACEnable, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncMPVGOPSize, MFSTARTUP_NOSOCKET, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG2_LEVEL, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE,
    MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_CHROMA_SITING, MF_MT_VIDEO_NOMINAL_RANGE,
    MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_UI4};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, AvRevertMmThreadCharacteristics, CreateWaitableTimerExW,
    GetCurrentThread, SetThreadPriority, SetWaitableTimer, WaitForSingleObject,
    THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::core::w;

/// Active recording/replay-buffer worker count so background working-set trims never page out
/// live Media Foundation / WGC / audio buffers mid-capture.
static ACTIVE_RECORDERS: AtomicUsize = AtomicUsize::new(0);

pub fn is_recording_active() -> bool {
    ACTIVE_RECORDERS.load(Ordering::Acquire) > 0
}

struct ActiveRecorderGuard;
impl ActiveRecorderGuard {
    fn enter() -> Self {
        ACTIVE_RECORDERS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for ActiveRecorderGuard {
    fn drop(&mut self) {
        ACTIVE_RECORDERS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Frame pacing without burning a CPU core (a busy spin steals CPU from the game).
/// Uses a high-resolution waitable timer (~0.5ms precision) with a tiny final spin
/// to eliminate kernel timer overshoot jitter against DWM vsync.
struct FramePacer {
    timer: Option<HANDLE>,
}
impl FramePacer {
    fn new() -> Self {
        // CREATE_WAITABLE_TIMER_HIGH_RESOLUTION = 0x2, TIMER_ALL_ACCESS = 0x1F0003
        let timer = unsafe { CreateWaitableTimerExW(None, None, 0x2, 0x1F0003) }.ok();
        Self { timer }
    }
    fn wait_until(&self, deadline: Instant, stop: &AtomicBool) {
        let now = Instant::now();
        if deadline <= now {
            return;
        }
        let rem = deadline - now;
        let slack = Duration::from_micros(300);
        if rem > slack {
            let sleep = rem - slack;
            match self.timer {
                Some(t) => unsafe {
                    let due = -((sleep.as_nanos() / 100).max(1) as i64);
                    if SetWaitableTimer(t, &due, 0, None, None, false).is_ok() {
                        WaitForSingleObject(t, 100);
                    } else {
                        thread::sleep(sleep);
                    }
                },
                None => thread::sleep(sleep),
            }
        }
        while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
            std::hint::spin_loop();
        }
    }
}

/// Computes the segment-local frame at which to start background prewarming of the next
/// `IMFSinkWriter` so rotation never stalls the pacing thread synchronously, while still waiting
/// briefly after the previous rotation so the old segment finishes `Finalize()` first.
fn segment_prewarm_frame(target_frames: i64, fps: u32) -> i64 {
    if target_frames <= 1 {
        return 0;
    }
    let lead = (fps as i64).min((target_frames * 7) / 10).max(1);
    target_frames.saturating_sub(lead)
}
impl Drop for FramePacer {
    fn drop(&mut self) {
        if let Some(t) = self.timer.take() {
            unsafe {
                let _ = CloseHandle(t);
            }
        }
    }
}

/// Pool of reusable media buffers. The previous code reused ONE buffer for every frame,
/// which can corrupt/tear frames if the sink writer / encoder still holds the previous sample.
/// A buffer is only reused once nobody else holds a reference to it.
struct BufferPool {
    size: u32,
    bufs: Vec<IMFMediaBuffer>,
}
impl BufferPool {
    fn new(size: u32) -> Self {
        Self { size, bufs: Vec::new() }
    }
    fn is_free(b: &IMFMediaBuffer) -> bool {
        unsafe {
            let raw = b.as_raw();
            let vt = Interface::vtable(b);
            let n = (vt.base__.AddRef)(raw);
            (vt.base__.Release)(raw);
            n == 2 // our pool ref + the probe
        }
    }
    fn acquire(&mut self) -> windows::core::Result<IMFMediaBuffer> {
        if let Some(b) = self.bufs.iter().find(|b| Self::is_free(b)) {
            return Ok(b.clone());
        }
        let b: IMFMediaBuffer = unsafe { MFCreateMemoryBuffer(self.size)? };
        if self.bufs.len() < 12 {
            self.bufs.push(b.clone());
        }
        Ok(b)
    }
}

fn variant_u32(val: u32) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        (*v.Anonymous.Anonymous).vt = VT_UI4;
        (*v.Anonymous.Anonymous).Anonymous.ulVal = val;
    }
    v
}

fn variant_bool(val: bool) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        (*v.Anonymous.Anonymous).vt = VT_BOOL;
        (*v.Anonymous.Anonymous).Anonymous.boolVal = if val {
            windows::Win32::Foundation::VARIANT_TRUE
        } else {
            windows::Win32::Foundation::VARIANT_FALSE
        };
    }
    v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264Hw,
    HevcHw,
    Av1Hw,
    H264Sw,
}

impl VideoCodec {
    pub fn from_encoder_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "hevc_mf" | "hevc_nvenc" | "hevc_amf" | "hevc_qsv" | "hevc" | "h265" => Self::HevcHw,
            "av1_mf" | "av1_nvenc" | "av1_amf" | "av1_qsv" | "av1" => Self::Av1Hw,
            "h264_sw" | "libx264" => Self::H264Sw,
            _ => Self::H264Hw,
        }
    }

    pub fn is_hardware(&self) -> bool {
        !matches!(self, Self::H264Sw)
    }

    fn mf_subtype(&self) -> &'static GUID {
        match self {
            Self::H264Hw | Self::H264Sw => &MFVideoFormat_H264,
            Self::HevcHw => &MFVideoFormat_HEVC,
            Self::Av1Hw => &MFVideoFormat_AV1,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EncodeQuality {
    pub bitrate_bps_override: Option<u32>,
    pub base_1080p60_bps: f64,
    pub min_bps: u32,
    pub max_bps: u32,
    pub codec_quality: u32,
    pub quality_vs_speed: u32,
    pub audio_bitrate_kbps: u32,
}

impl EncodeQuality {
    pub fn from_settings(preset: &str, custom_bitrate_mbps: u32, audio_bitrate_kbps: u32) -> Self {
        let audio = match audio_bitrate_kbps {
            128 | 192 | 256 | 320 => audio_bitrate_kbps,
            _ => 192,
        };
        match preset {
            "low" => Self {
                bitrate_bps_override: None,
                base_1080p60_bps: 14_000_000.0,
                min_bps: 6_000_000,
                max_bps: 45_000_000,
                codec_quality: 72,
                quality_vs_speed: 55,
                audio_bitrate_kbps: audio,
            },
            "medium" => Self {
                bitrate_bps_override: None,
                base_1080p60_bps: 25_000_000.0,
                min_bps: 10_000_000,
                max_bps: 70_000_000,
                codec_quality: 82,
                quality_vs_speed: 68,
                audio_bitrate_kbps: audio,
            },
            "ultra" => Self {
                bitrate_bps_override: None,
                base_1080p60_bps: 70_000_000.0,
                min_bps: 30_000_000,
                max_bps: 150_000_000,
                codec_quality: 97,
                quality_vs_speed: 92,
                audio_bitrate_kbps: audio,
            },
            "studio" => Self {
                bitrate_bps_override: None,
                base_1080p60_bps: 100_000_000.0,
                min_bps: 45_000_000,
                max_bps: 180_000_000,
                codec_quality: 100,
                quality_vs_speed: 100,
                audio_bitrate_kbps: audio,
            },
            "custom" => Self {
                bitrate_bps_override: Some(custom_bitrate_mbps.clamp(5, 150) * 1_000_000),
                base_1080p60_bps: 45_000_000.0,
                min_bps: 5_000_000,
                max_bps: 150_000_000,
                codec_quality: 95,
                quality_vs_speed: 85,
                audio_bitrate_kbps: audio,
            },
            _ => Self {
                // "high" (default)
                bitrate_bps_override: None,
                base_1080p60_bps: 45_000_000.0,
                min_bps: 20_000_000,
                max_bps: 120_000_000,
                codec_quality: 92,
                quality_vs_speed: 80,
                audio_bitrate_kbps: audio,
            },
        }
    }

    fn target_bitrate(&self, out_w: u32, out_h: u32, fps: u32) -> u32 {
        if let Some(bps) = self.bitrate_bps_override {
            return bps;
        }
        let pixels = (out_w as f64) * (out_h as f64);
        let res_scale = pixels / (1920.0 * 1080.0);
        let fps_scale = ((fps as f64) / 60.0).clamp(0.5, 2.5);
        let bps = self.base_1080p60_bps * res_scale.sqrt().max(0.55) * fps_scale.powf(0.75);
        (bps as u32).clamp(self.min_bps, self.max_bps)
    }

    /// Windows Media Foundation AAC encoder supports up to 24000 bytes/sec (192 kbps).
    fn mf_audio_bytes_per_sec(&self) -> u32 {
        match self.audio_bitrate_kbps {
            0..=128 => 16_000,
            129..=160 => 20_000,
            _ => 24_000,
        }
    }
}

impl Default for EncodeQuality {
    fn default() -> Self {
        Self::from_settings("high", 45, 192)
    }
}

struct TimerResolutionGuard(u32);
impl TimerResolutionGuard {
    fn new(ms: u32) -> Self {
        unsafe {
            timeBeginPeriod(ms);
        }
        Self(ms)
    }
}
impl Drop for TimerResolutionGuard {
    fn drop(&mut self) {
        unsafe {
            timeEndPeriod(self.0);
        }
    }
}

#[inline]
fn mf_set_u64_pair(
    attrs: &IMFAttributes,
    key: &GUID,
    hi: u32,
    lo: u32,
) -> windows::core::Result<()> {
    let packed = ((hi as u64) << 32) | (lo as u64);
    unsafe { attrs.SetUINT64(key, packed) }
}

struct WriterSession {
    writer: IMFSinkWriter,
    video_stream: u32,
    audio_streams: Vec<u32>,
}

// Sound under COINIT_MULTITHREADED (MTA COM interfaces are thread-safe).
unsafe impl Send for WriterSession {}

#[derive(Clone)]
struct GpuWriterCfg {
    mgr: IMFDXGIDeviceManager,
}
// MTA COM + multithread-protected D3D11 device: safe to share across threads.
unsafe impl Send for GpuWriterCfg {}
unsafe impl Sync for GpuWriterCfg {}

fn create_mf_writer(
    gpu: Option<&GpuWriterCfg>,
    out_path: &PathBuf,
    in_w: u32,
    in_h: u32,
    out_w: u32,
    out_h: u32,
    fps: u32,
    codec: VideoCodec,
    quality: EncodeQuality,
    audio_specs: &[(u32, u16)],
) -> windows::core::Result<WriterSession> {
    let res = create_mf_writer_inner(
        gpu,
        out_path,
        in_w,
        in_h,
        out_w,
        out_h,
        fps,
        codec,
        quality,
        audio_specs,
        true,
    );
    if res.is_err() && matches!(codec, VideoCodec::H264Hw | VideoCodec::H264Sw) {
        // Some drivers reject explicit MF_MT_MPEG2_LEVEL and prefer auto-negotiated level.
        return create_mf_writer_inner(
            gpu,
            out_path,
            in_w,
            in_h,
            out_w,
            out_h,
            fps,
            codec,
            quality,
            audio_specs,
            false,
        );
    }
    res
}

fn create_mf_writer_inner(
    gpu: Option<&GpuWriterCfg>,
    out_path: &PathBuf,
    in_w: u32,
    in_h: u32,
    out_w: u32,
    out_h: u32,
    fps: u32,
    codec: VideoCodec,
    quality: EncodeQuality,
    audio_specs: &[(u32, u16)],
    set_h264_level: bool,
) -> windows::core::Result<WriterSession> {
    unsafe {
        let _ = std::fs::remove_file(out_path);
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 3)?;
        let attrs = attrs.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        attrs.SetUINT32(
            &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            if codec.is_hardware() { 1 } else { 0 },
        )?;
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        if codec.is_hardware() {
            if let Some(g) = gpu {
                attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &g.mgr)?;
            }
        }

        let url = HSTRING::from(out_path.to_string_lossy().as_ref());
        let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(&url, None, Some(&attrs))?;

        let target_bitrate = quality.target_bitrate(out_w, out_h, fps);

        // 1. Video Output (H.264 / H.265 HEVC / AV1, BT.709, configured bitrate)
        let v_out = windows::Win32::Media::MediaFoundation::MFCreateMediaType()?;
        v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        v_out.SetGUID(&MF_MT_SUBTYPE, codec.mf_subtype())?;
        v_out.SetUINT32(&MF_MT_AVG_BITRATE, target_bitrate)?;
        v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        if matches!(codec, VideoCodec::H264Hw | VideoCodec::H264Sw) {
            v_out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            if set_h264_level {
                // Explicitly set H.264 Level 5.1 / 5.2 when pixel throughput exceeds 1080p60
                // (e.g., 1080p120, 1440p120, 1080p144) so MFTs don't reject >60fps at default L4.1/4.2.
                let mb_per_sec =
                    ((out_w as u64).div_ceil(16)) * ((out_h as u64).div_ceil(16)) * (fps as u64);
                if mb_per_sec > 983_040 {
                    let _ = v_out.SetUINT32(&MF_MT_MPEG2_LEVEL, eAVEncH264VLevel5_2.0 as u32);
                } else if mb_per_sec > 522_240 {
                    let _ = v_out.SetUINT32(&MF_MT_MPEG2_LEVEL, eAVEncH264VLevel5_1.0 as u32);
                }
            }
        }
        let _ = v_out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
        let _ = v_out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
        let _ = v_out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
        let _ = v_out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
        let _ = v_out.SetUINT32(
            &MF_MT_VIDEO_CHROMA_SITING,
            MFVideoChromaSubsampling_MPEG2.0 as u32,
        );
        mf_set_u64_pair(&v_out, &MF_MT_FRAME_SIZE, out_w, out_h)?;
        mf_set_u64_pair(&v_out, &MF_MT_FRAME_RATE, fps, 1)?;
        mf_set_u64_pair(&v_out, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1)?;
        let video_stream = writer.AddStream(&v_out)?;

        // 2. Video Input: NV12, already converted by us with BT.709 matrix + limited range,
        // so no implicit (and possibly mismatched) RGB->YUV converter is inserted by MF.
        let v_in = windows::Win32::Media::MediaFoundation::MFCreateMediaType()?;
        v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, in_w)?;
        let _ = v_in.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
        let _ = v_in.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
        let _ = v_in.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
        let _ = v_in.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
        let _ = v_in.SetUINT32(
            &MF_MT_VIDEO_CHROMA_SITING,
            MFVideoChromaSubsampling_MPEG2.0 as u32,
        );
        mf_set_u64_pair(&v_in, &MF_MT_FRAME_SIZE, in_w, in_h)?;
        mf_set_u64_pair(&v_in, &MF_MT_FRAME_RATE, fps, 1)?;
        mf_set_u64_pair(&v_in, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1)?;
        writer.SetInputMediaType(video_stream, &v_in, None)?;

        // Configure encoder rate control, generous VBV buffer, CABAC, GOP & 0 B-frames via ICodecAPI
        // so sharp high-contrast/glowing UI overlays don't macroblock on sudden scene changes.
        let mut raw_codec: *mut std::ffi::c_void = std::ptr::null_mut();
        if writer
            .GetServiceForStream(video_stream, &GUID::zeroed(), &ICodecAPI::IID, &mut raw_codec)
            .is_ok()
            && !raw_codec.is_null()
        {
            let codec_api = ICodecAPI::from_raw(raw_codec);
            let max_bitrate = (target_bitrate as u64 * 2).min(200_000_000) as u32;
            let _ = codec_api.SetValue(
                &CODECAPI_AVEncCommonRateControlMode,
                &variant_u32(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32),
            );
            let _ = codec_api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &variant_u32(target_bitrate));
            let _ = codec_api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &variant_u32(max_bitrate));
            // 1-second VBV buffer prevents hardware MFTs from starving sudden bright UI popups
            let _ = codec_api.SetValue(&CODECAPI_AVEncCommonBufferSize, &variant_u32(target_bitrate));
            let _ = codec_api.SetValue(&CODECAPI_AVEncCommonQuality, &variant_u32(quality.codec_quality));
            // At 120-144fps (6.9-8.3ms frame budget), cap QualityVsSpeed so hardware MFTs stay in
            // fast real-time encoding mode instead of multi-pass/heavy RDO that can drop frames.
            let effective_qvs = if fps >= 140 {
                quality.quality_vs_speed.min(50)
            } else if fps >= 100 {
                quality.quality_vs_speed.min(65)
            } else {
                quality.quality_vs_speed
            };
            let _ = codec_api.SetValue(
                &CODECAPI_AVEncCommonQualityVsSpeed,
                &variant_u32(effective_qvs),
            );
            if matches!(codec, VideoCodec::H264Hw | VideoCodec::H264Sw) {
                let _ = codec_api.SetValue(&CODECAPI_AVEncH264CABACEnable, &variant_bool(true));
            }
            if codec.is_hardware() {
                // Disable multi-frame lookahead buffering on NVENC/AMF/QSV so WriteSample latency
                // stays flat and 1-second segment Finalize() completes rapidly without VRAM spikes.
                let _ = codec_api.SetValue(&CODECAPI_AVEncCommonLowLatency, &variant_bool(true));
            }
            let _ = codec_api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &variant_u32(0));
            let _ = codec_api.SetValue(&CODECAPI_AVEncMPVGOPSize, &variant_u32(fps.clamp(15, 240)));
        }

        // 3. Audio Streams (AAC output, Float32 PCM input — empty in SegmentRing mode)
        let mut audio_streams = Vec::with_capacity(audio_specs.len());
        for &(sample_rate, channels) in audio_specs {
            let a_out = windows::Win32::Media::MediaFoundation::MFCreateMediaType()?;
            a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
            a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, quality.mf_audio_bytes_per_sec())?;
            a_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            let a_stream = writer.AddStream(&a_out)?;

            let ch = channels.max(1) as u32;
            let block_align = ch * 4;
            let a_in = windows::Win32::Media::MediaFoundation::MFCreateMediaType()?;
            a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
            a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)?;
            a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch)?;
            a_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align)?;
            a_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, sample_rate * block_align)?;
            writer.SetInputMediaType(a_stream, &a_in, None)?;

            audio_streams.push(a_stream);
        }

        writer.BeginWriting()?;
        Ok(WriterSession {
            writer,
            video_stream,
            audio_streams,
        })
    }
}

fn write_mf_sample_with_buffer(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    buffer: &IMFMediaBuffer,
    bytes: &[u8],
    timestamp_100ns: i64,
    duration_100ns: i64,
) -> windows::core::Result<()> {
    unsafe {
        let mut ptr: *mut u8 = std::ptr::null_mut();
        buffer.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;

        let sample: IMFSample = MFCreateSample()?;
        sample.AddBuffer(buffer)?;
        sample.SetSampleTime(timestamp_100ns)?;
        sample.SetSampleDuration(duration_100ns)?;
        writer.WriteSample(stream_idx, &sample)
    }
}

fn write_mf_audio_sample(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    bytes: &[u8],
    timestamp_100ns: i64,
    duration_100ns: i64,
) -> windows::core::Result<()> {
    unsafe {
        let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
        write_mf_sample_with_buffer(writer, stream_idx, &buffer, bytes, timestamp_100ns, duration_100ns)
    }
}

fn write_gpu_sample(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    gpu: &GpuContext,
    conv: &mut GpuNv12Converter,
    new_frame: bool,
    timestamp_100ns: i64,
    duration_100ns: i64,
) -> windows::core::Result<()> {
    let tex = match conv.convert_cached(gpu, new_frame) {
        Ok(t) => t,
        Err(first_err) => {
            // During a live display resolution / fullscreen mode switch, rebuild the D3D11
            // video processor once or fall back to the last valid NV12 frame instead of crashing.
            conv.invalidate();
            match conv.convert_cached(gpu, true) {
                Ok(t) => t,
                Err(_) => match conv.last_texture() {
                    Some(prev) => prev,
                    None => return Err(first_err),
                },
            }
        }
    };
    unsafe {
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &tex, 0, false)?;
        buffer.SetCurrentLength(conv.frame_bytes())?;
        let sample: IMFSample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(timestamp_100ns)?;
        sample.SetSampleDuration(duration_100ns)?;
        writer.WriteSample(stream_idx, &sample)
    }
}

/// Builds a D3D-aware sink writer and caches the GPU capability result per
/// `(codec, out_w, out_h, fps, gpu_index)` so starting recordings or restarting clipping
/// skips the ~150ms disk probe after the first run.
fn probe_gpu_writer(
    gpu: &Arc<GpuContext>,
    layout: &FrameLayout,
    fps: u32,
    codec: VideoCodec,
    quality: EncodeQuality,
    gpu_index: Option<u32>,
    capture_framing: &str,
) -> Option<GpuWriterCfg> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    #[derive(Hash, PartialEq, Eq, Clone, Copy)]
    struct ProbeKey {
        codec_id: u8,
        out_w: u32,
        out_h: u32,
        fps: u32,
        gpu_index: Option<u32>,
    }

    static PROBE_CACHE: OnceLock<Mutex<HashMap<ProbeKey, bool>>> = OnceLock::new();
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = ProbeKey {
        codec_id: match codec {
            VideoCodec::H264Hw => 1,
            VideoCodec::HevcHw => 2,
            VideoCodec::Av1Hw => 3,
            VideoCodec::H264Sw => 0,
        },
        out_w: layout.out_w,
        out_h: layout.out_h,
        fps,
        gpu_index,
    };

    let cached = cache.lock().ok().and_then(|g| g.get(&key).copied());
    if cached == Some(false) {
        return None;
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
            return None;
        }
        let mut result = None;
        let mut token = 0u32;
        let mut mgr: Option<IMFDXGIDeviceManager> = None;
        if MFCreateDXGIDeviceManager(&mut token, &mut mgr).is_ok() {
            if let Some(mgr) = mgr {
                if mgr.ResetDevice(&gpu.device, token).is_ok() {
                    let cfg = GpuWriterCfg { mgr: mgr.clone() };
                    if cached == Some(true) {
                        result = Some(cfg);
                    } else {
                        let out_w = layout.out_w;
                        let out_h = layout.out_h;
                        let path = std::env::temp_dir().join("moment_gpu_probe.mp4");
                        if let Ok(mut conv) = GpuNv12Converter::new(gpu, layout, fps, capture_framing) {
                            if let Ok(sess) = create_mf_writer(
                                Some(&cfg),
                                &path,
                                out_w,
                                out_h,
                                out_w,
                                out_h,
                                fps,
                                codec,
                                quality,
                                &[],
                            ) {
                                let ok = write_gpu_sample(
                                    &sess.writer,
                                    sess.video_stream,
                                    gpu,
                                    &mut conv,
                                    true,
                                    0,
                                    10_000_000 / fps as i64,
                                )
                                .is_ok();
                                let _ = sess.writer.Finalize();
                                drop(sess);
                                let _ = std::fs::remove_file(&path);
                                if ok {
                                    result = Some(cfg);
                                }
                            }
                        }
                        if let Ok(mut g) = cache.lock() {
                            g.insert(key, result.is_some());
                        }
                    }
                }
            }
        }
        let _ = MFShutdown();
        result
    }
}

#[derive(Debug, Clone)]
pub struct CompletedSegment {
    pub seq: u64,
    pub path: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
}

enum RingChunk {
    /// Run-length encoded silence (frame count). Uses 16 bytes for ANY duration of silence!
    Silence(u64),
    /// Non-silent 16-bit interleaved PCM samples with an O(1) front read `offset` (in samples,
    /// always a multiple of `channels`) so trimming old frames never memmoves the Vec.
    Pcm { samples: Vec<i16>, offset: usize },
}

impl RingChunk {
    #[inline]
    fn frames(&self, channels: usize) -> u64 {
        match self {
            RingChunk::Silence(n) => *n,
            RingChunk::Pcm { samples, offset } => {
                (samples.len().saturating_sub(*offset) / channels) as u64
            }
        }
    }
}

/// Lock-free snapshot of a single track's audio window `[start_secs, end_secs]`.
/// Extracted in <0.5ms under `audio_rings.lock()` so all WAV disk I/O runs completely
/// lock-free without ever stalling the live video/audio recording thread.
enum WavSpan {
    Silence(u64),
    Pcm(Vec<i16>),
}

struct WavTrackSnapshot {
    track_index: usize,
    sample_rate: u32,
    channels: u16,
    total_frames: u64,
    spans: Vec<WavSpan>,
}

impl WavTrackSnapshot {
    fn write_wav(&self, path: &Path) -> Result<(), String> {
        let ch = self.channels.max(1) as usize;
        let data_bytes = (self.total_frames as usize * ch * 2) as u32;
        let byte_rate = self.sample_rate * (ch as u32) * 2;
        let block_align = (ch as u16) * 2;

        let file = File::create(path).map_err(|e| format!("Failed to create audio wav: {e}"))?;
        let mut w = BufWriter::with_capacity(64 * 1024, file);
        w.write_all(b"RIFF").map_err(|e| e.to_string())?;
        w.write_all(&(36u32.saturating_add(data_bytes)).to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(b"WAVE").map_err(|e| e.to_string())?;
        w.write_all(b"fmt ").map_err(|e| e.to_string())?;
        w.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
        w.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // PCM 16-bit
        w.write_all(&(ch as u16).to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&self.sample_rate.to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&byte_rate.to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&block_align.to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?;
        w.write_all(b"data").map_err(|e| e.to_string())?;
        w.write_all(&data_bytes.to_le_bytes())
            .map_err(|e| e.to_string())?;

        let zero_buf = [0u8; 8192];
        let write_zero_bytes = |out: &mut BufWriter<File>, mut rem: usize| -> Result<(), String> {
            while rem > 0 {
                let n = rem.min(zero_buf.len());
                out.write_all(&zero_buf[..n]).map_err(|e| e.to_string())?;
                rem -= n;
            }
            Ok(())
        };

        let mut le_buf: Vec<u8> = Vec::with_capacity(8192);
        let mut written_frames = 0u64;
        for span in &self.spans {
            match span {
                WavSpan::Silence(frames) => {
                    write_zero_bytes(&mut w, (*frames as usize) * ch * 2)?;
                    written_frames += *frames;
                }
                WavSpan::Pcm(samples) => {
                    for sub in samples.chunks(4096) {
                        le_buf.clear();
                        for &s in sub {
                            le_buf.extend_from_slice(&s.to_le_bytes());
                        }
                        w.write_all(&le_buf).map_err(|e| e.to_string())?;
                    }
                    written_frames += (samples.len() / ch) as u64;
                }
            }
        }

        if written_frames < self.total_frames {
            let tail = self.total_frames - written_frames;
            write_zero_bytes(&mut w, (tail as usize) * ch * 2)?;
        }

        w.flush().map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub struct AudioRingTrack {
    pub sample_rate: u32,
    pub channels: u16,
    ring_start_frame: u64,
    total_written_frames: u64,
    max_keep_frames: u64,
    /// Sparse chunked PCM ring: silent spans take O(1) memory (~16 bytes) and active audio
    /// is stored in bounded ~1s chunks with O(1) front trimming.
    chunks: VecDeque<RingChunk>,
    queued_frames: u64,
    last_real_packet_at: Instant,
}

impl AudioRingTrack {
    fn new(sample_rate: u32, channels: u16, max_keep_seconds: u64, now: Instant) -> Self {
        let max_keep_frames = (sample_rate as u64) * max_keep_seconds;
        Self {
            sample_rate,
            channels: channels.max(1),
            ring_start_frame: 0,
            total_written_frames: 0,
            max_keep_frames,
            chunks: VecDeque::with_capacity(64),
            queued_frames: 0,
            last_real_packet_at: now,
        }
    }

    fn trim_old(&mut self) {
        let ch = self.channels as usize;
        while self.queued_frames > self.max_keep_frames {
            let excess = self.queued_frames - self.max_keep_frames;
            let Some(front) = self.chunks.front_mut() else {
                self.queued_frames = 0;
                break;
            };
            match front {
                RingChunk::Silence(n) => {
                    if *n <= excess {
                        let drop_n = *n;
                        self.chunks.pop_front();
                        self.queued_frames -= drop_n;
                        self.ring_start_frame += drop_n;
                    } else {
                        *n -= excess;
                        self.queued_frames -= excess;
                        self.ring_start_frame += excess;
                        break;
                    }
                }
                RingChunk::Pcm { samples, offset } => {
                    let c_frames = (samples.len().saturating_sub(*offset) / ch) as u64;
                    if c_frames <= excess {
                        self.chunks.pop_front();
                        self.queued_frames -= c_frames;
                        self.ring_start_frame += c_frames;
                    } else {
                        // O(1) cursor advance — zero memmove on every frame!
                        *offset += (excess as usize) * ch;
                        self.queued_frames -= excess;
                        self.ring_start_frame += excess;
                        break;
                    }
                }
            }
        }
    }

    fn push_f32_bytes(&mut self, bytes: &[u8]) {
        let ch = self.channels as usize;
        let frame_bytes = ch * 4;
        let usable_frames = (bytes.len() / frame_bytes) as u64;
        if usable_frames == 0 {
            return;
        }
        let usable_bytes = (usable_frames as usize) * frame_bytes;
        let slice = &bytes[..usable_bytes];

        // Fast silence check: digital-zero packets (e.g. silent desktop keepalive or quiet mic)
        // coalesce into O(1) Silence chunks instead of burning tens of MB of RAM.
        let mut all_silent = true;
        for c in slice.chunks_exact(4) {
            let f = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            if f.abs() >= 1e-5 {
                all_silent = false;
                break;
            }
        }
        if all_silent {
            self.push_silence_frames(usable_frames);
            return;
        }

        let sample_count = (usable_frames as usize) * ch;
        let max_chunk_samples = (self.sample_rate as usize).max(4800) * ch; // ~1s per chunk
        let append_to_tail = match self.chunks.back() {
            Some(RingChunk::Pcm { samples, offset }) => {
                *offset == 0 && samples.len() + sample_count <= max_chunk_samples
            }
            _ => false,
        };
        if append_to_tail {
            if let Some(RingChunk::Pcm { samples, .. }) = self.chunks.back_mut() {
                samples.reserve(sample_count);
                for c in slice.chunks_exact(4) {
                    let f = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                    samples.push((f.clamp(-1.0, 1.0) * 32767.0) as i16);
                }
            }
        } else {
            let mut samples = Vec::with_capacity(sample_count);
            for c in slice.chunks_exact(4) {
                let f = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                samples.push((f.clamp(-1.0, 1.0) * 32767.0) as i16);
            }
            self.chunks.push_back(RingChunk::Pcm { samples, offset: 0 });
        }
        self.queued_frames += usable_frames;
        self.total_written_frames += usable_frames;
        self.trim_old();
    }

    fn push_silence_frames(&mut self, frames: u64) {
        if frames == 0 {
            return;
        }
        if let Some(RingChunk::Silence(n)) = self.chunks.back_mut() {
            *n += frames;
        } else {
            self.chunks.push_back(RingChunk::Silence(frames));
        }
        self.queued_frames += frames;
        self.total_written_frames += frames;
        self.trim_old();
    }

    /// Returns `true` if any non-silent audio sample occurred inside `[start_secs, end_secs]`.
    pub fn has_audio_in_window(&self, start_secs: f64, end_secs: f64) -> bool {
        let ch = self.channels.max(1) as usize;
        let sr = self.sample_rate as f64;
        let start_frame = ((start_secs.max(0.0)) * sr).round() as u64;
        let end_frame = ((end_secs.max(start_secs)) * sr).round() as u64;
        let real_start = start_frame.max(self.ring_start_frame);
        let real_end = end_frame.min(self.total_written_frames);
        if real_end <= real_start {
            return false;
        }
        let mut cursor = self.ring_start_frame;
        for chunk in &self.chunks {
            let c_frames = chunk.frames(ch);
            let c_end = cursor + c_frames;
            if c_end <= real_start {
                cursor = c_end;
                continue;
            }
            if cursor >= real_end {
                break;
            }
            if let RingChunk::Pcm { samples, offset } = chunk {
                let lo = real_start.max(cursor);
                let hi = real_end.min(c_end);
                let s_lo = *offset + ((lo - cursor) as usize) * ch;
                let s_hi = *offset + ((hi - cursor) as usize) * ch;
                if samples[s_lo..s_hi].iter().any(|&s| s.unsigned_abs() >= 3) {
                    return true;
                }
            }
            cursor = c_end;
        }
        false
    }

    /// Snapshots the `[start_secs, end_secs]` audio window into owned memory spans so disk I/O
    /// can proceed completely outside the `audio_rings` mutex.
    fn snapshot_wav_window(
        &self,
        track_index: usize,
        start_secs: f64,
        end_secs: f64,
    ) -> WavTrackSnapshot {
        let ch = self.channels.max(1) as usize;
        let sr = self.sample_rate as f64;
        let start_frame = ((start_secs.max(0.0)) * sr).round() as u64;
        let end_frame = ((end_secs.max(start_secs)) * sr).round() as u64;
        let total_frames = end_frame.saturating_sub(start_frame).max(1);

        let mut spans = Vec::new();
        let mut written_frames = 0u64;
        let lead = self
            .ring_start_frame
            .saturating_sub(start_frame)
            .min(total_frames);
        if lead > 0 {
            spans.push(WavSpan::Silence(lead));
            written_frames += lead;
        }

        let real_start = start_frame.max(self.ring_start_frame);
        let real_end = end_frame.min(self.total_written_frames);
        if real_end > real_start {
            let mut cursor = self.ring_start_frame;
            for chunk in &self.chunks {
                let c_frames = chunk.frames(ch);
                let c_end = cursor + c_frames;
                if c_end <= real_start {
                    cursor = c_end;
                    continue;
                }
                if cursor >= real_end {
                    break;
                }
                let lo = real_start.max(cursor);
                let hi = real_end.min(c_end);
                let span_frames = hi - lo;
                if span_frames > 0 {
                    match chunk {
                        RingChunk::Silence(_) => {
                            if let Some(WavSpan::Silence(prev)) = spans.last_mut() {
                                *prev += span_frames;
                            } else {
                                spans.push(WavSpan::Silence(span_frames));
                            }
                        }
                        RingChunk::Pcm { samples, offset } => {
                            let s_lo = *offset + ((lo - cursor) as usize) * ch;
                            let s_hi = *offset + ((hi - cursor) as usize) * ch;
                            spans.push(WavSpan::Pcm(samples[s_lo..s_hi].to_vec()));
                        }
                    }
                    written_frames += span_frames;
                }
                cursor = c_end;
            }
        }

        if written_frames < total_frames {
            let tail = total_frames - written_frames;
            if let Some(WavSpan::Silence(prev)) = spans.last_mut() {
                *prev += tail;
            } else {
                spans.push(WavSpan::Silence(tail));
            }
        }

        WavTrackSnapshot {
            track_index,
            sample_rate: self.sample_rate,
            channels: self.channels,
            total_frames,
            spans,
        }
    }

    #[cfg(test)]
    fn write_wav_window(&self, start_secs: f64, end_secs: f64, path: &Path) -> Result<(), String> {
        self.snapshot_wav_window(0, start_secs, end_secs).write_wav(path)
    }
}

pub enum OutputTarget {
    SingleFile(PathBuf),
    SegmentRing {
        dir: PathBuf,
        segment_seconds: u32,
        wrap_count: usize,
    },
}

pub struct NativeRecorderHandle {
    stop: Arc<AtomicBool>,
    pub rotate_now: Arc<AtomicBool>,
    pub active_seg_seq: Arc<AtomicU64>,
    pub current_seg_frames: Arc<AtomicU64>,
    pub video_time_ms: Arc<AtomicU64>,
    pub completed_segments: Arc<Mutex<VecDeque<CompletedSegment>>>,
    pub audio_rings: Arc<Mutex<Vec<AudioRingTrack>>>,
    /// Per-track flag set to `true` if any non-silent audio was recorded during a SingleFile session.
    pub single_track_had_audio: Arc<Mutex<Vec<bool>>>,
    worker: Option<JoinHandle<()>>,
    pub last_error: Arc<Mutex<Option<String>>>,
}

/// Write WAV files strictly for tracks that had actual non-silent audio during `[start_secs, end_secs]`.
/// Snapshots memory under the lock in <1ms and performs all disk I/O completely lock-free so saving
/// a clip never stalls the live video/audio recording thread.
/// Returns `(original_track_index, wav_path)` pairs so silent/closed-app tracks are omitted completely.
pub fn write_audio_wav_tracks(
    audio_rings: &Arc<Mutex<Vec<AudioRingTrack>>>,
    start_secs: f64,
    end_secs: f64,
    out_dir: &Path,
    prefix: &str,
) -> Result<Vec<(usize, PathBuf)>, String> {
    let snapshots: Vec<WavTrackSnapshot> = {
        let rings = audio_rings
            .lock()
            .map_err(|_| "Audio ring lock poisoned".to_string())?;
        let mut out = Vec::with_capacity(rings.len());
        for (i, ring) in rings.iter().enumerate() {
            if !ring.has_audio_in_window(start_secs, end_secs) {
                continue;
            }
            out.push(ring.snapshot_wav_window(i, start_secs, end_secs));
        }
        out
    };

    let mut paths = Vec::with_capacity(snapshots.len());
    for snap in snapshots {
        let wav_path = out_dir.join(format!("{prefix}_track_{}.wav", snap.track_index));
        snap.write_wav(&wav_path)?;
        paths.push((snap.track_index, wav_path));
    }
    Ok(paths)
}

impl NativeRecorderHandle {
    pub fn start(
        target: OutputTarget,
        fps: u32,
        resolution: Option<u32>,
        capture_framing: &str,
        codec: VideoCodec,
        quality: EncodeQuality,
        audio_streams: Vec<PcmAudioStream>,
        monitor_index: Option<usize>,
        gpu_index: Option<u32>,
    ) -> Result<Self, String> {
        let clamped_fps = fps.clamp(15, 240);
        let mut wgc = WgcFrameSource::start(codec.is_hardware(), monitor_index, gpu_index)?;
        let src_w = wgc.width & !1;
        let src_h = wgc.height & !1;

        let frame_layout = FrameLayout::compute(src_w, src_h, resolution, capture_framing);
        let out_w = frame_layout.out_w;
        let out_h = frame_layout.out_h;

        // Zero-copy GPU path (frames stay in VRAM -> hardware encoder). If the probe fails on this
        // machine, transparently fall back to the CPU readback path.
        let capture_framing_owned = capture_framing.to_string();
        let mut gpu_ctx: Option<Arc<GpuContext>> = wgc.gpu.clone();
        let mut gpu_cfg: Option<GpuWriterCfg> = None;
        if codec.is_hardware() {
            if let Some(g) = gpu_ctx.as_ref() {
                gpu_cfg = probe_gpu_writer(
                    g,
                    &frame_layout,
                    clamped_fps,
                    codec,
                    quality,
                    gpu_index,
                    capture_framing,
                );
            }
        }
        if gpu_cfg.is_none() && gpu_ctx.is_some() {
            wgc.stop();
            drop(wgc);
            wgc = WgcFrameSource::start(false, monitor_index, gpu_index)?;
            gpu_ctx = None;
        }
        let cpu_custom_framing = gpu_cfg.is_none() && !frame_layout.is_identity_crop_and_fit(src_w, src_h);
        // GPU path (or CPU custom framing): we emit NV12 directly at output size.
        // CPU identity path: we convert at source size and let MF scale NV12 if needed.
        let (in_w, in_h) = if gpu_cfg.is_some() || cpu_custom_framing {
            (out_w, out_h)
        } else {
            (src_w, src_h)
        };
        let is_ring = matches!(&target, OutputTarget::SegmentRing { .. });
        let ring_keep_secs: u64 = match &target {
            OutputTarget::SegmentRing {
                segment_seconds,
                wrap_count,
                ..
            } => ((*segment_seconds as u64) * (*wrap_count as u64)).max(45) + 15,
            OutputTarget::SingleFile(_) => 10,
        };

        let now_init = Instant::now();
        let initial_rings: Vec<AudioRingTrack> = audio_streams
            .iter()
            .map(|a| AudioRingTrack::new(a.sample_rate, a.channels, ring_keep_secs, now_init))
            .collect();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let rotate_now = Arc::new(AtomicBool::new(false));
        let rotate_worker = Arc::clone(&rotate_now);
        let active_seg_seq = Arc::new(AtomicU64::new(1));
        let seq_worker = Arc::clone(&active_seg_seq);
        let current_seg_frames = Arc::new(AtomicU64::new(0));
        let seg_frames_worker = Arc::clone(&current_seg_frames);
        let video_time_ms = Arc::new(AtomicU64::new(0));
        let video_time_worker = Arc::clone(&video_time_ms);
        let completed_segments = Arc::new(Mutex::new(VecDeque::<CompletedSegment>::new()));
        let completed_worker = Arc::clone(&completed_segments);
        let audio_rings = Arc::new(Mutex::new(initial_rings));
        let rings_worker = Arc::clone(&audio_rings);
        let single_track_had_audio = Arc::new(Mutex::new(vec![false; audio_streams.len()]));
        let had_audio_worker = Arc::clone(&single_track_had_audio);
        let last_error = Arc::new(Mutex::new(None));
        let err_worker = Arc::clone(&last_error);

        let worker = thread::spawn(move || {
            let _active_guard = ActiveRecorderGuard::enter();
            let _timer_guard = TimerResolutionGuard::new(1);
            let pacer = FramePacer::new();
            // Keep the pacing thread scheduled reliably even when a game saturates the CPU/GPU.
            let mut mmcss_task = 0u32;
            let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Capture"), &mut mmcss_task) }.ok();
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            }

            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                    if let Ok(mut g) = err_worker.lock() {
                        *g = Some(format!("MFStartup failed: {e}"));
                    }
                    wgc.stop();
                    CoUninitialize();
                    return;
                }
            }

            let audio_specs: Vec<(u32, u16)> = if is_ring {
                // In SegmentRing mode, audio stays in continuous PCM ring buffers (zero AAC segment splices!)
                Vec::new()
            } else {
                audio_streams
                    .iter()
                    .map(|a| (a.sample_rate, a.channels))
                    .collect()
            };

            let make_seg_path = |seq: u64| -> PathBuf {
                match &target {
                    OutputTarget::SingleFile(p) => p.clone(),
                    OutputTarget::SegmentRing { dir, .. } => dir.join(format!("seg_{seq:06}.mp4")),
                }
            };

            let mut cur_seg_seq: u64 = 1;
            let first_path = make_seg_path(cur_seg_seq);
            let mut session = Some(match create_mf_writer(
                gpu_cfg.as_ref(),
                &first_path,
                in_w,
                in_h,
                out_w,
                out_h,
                clamped_fps,
                codec,
                quality,
                &audio_specs,
            ) {
                Ok(s) => s,
                Err(e) => {
                    if let Ok(mut g) = err_worker.lock() {
                        *g = Some(format!("Media Foundation writer failed: {e}"));
                    }
                    wgc.stop();
                    unsafe {
                        let _ = MFShutdown();
                        CoUninitialize();
                    }
                    return;
                }
            });

            // Persistent COM/MF-initialized background workers for SegmentRing mode:
            // eliminates per-second OS thread spawn + COM init/uninit churn and serializes
            // Finalize() in FIFO order so slow disks/GPUs can never pile up competing encoders.
            struct PrewarmJob {
                path: PathBuf,
                reply: mpsc::SyncSender<Result<WriterSession, String>>,
            }
            struct FinalizeJob {
                session: WriterSession,
                done_seq: u64,
                done_path: PathBuf,
                seg_start_secs: f64,
                seg_end_secs: f64,
                max_keep: usize,
            }

            let prewarm_worker_tx: Option<mpsc::SyncSender<PrewarmJob>> = if is_ring {
                let (req_tx, req_rx) = mpsc::sync_channel::<PrewarmJob>(2);
                let specs_pw = audio_specs.clone();
                let gpu_cfg_pw = gpu_cfg.clone();
                thread::spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
                            CoUninitialize();
                            return;
                        }
                    }
                    while let Ok(job) = req_rx.recv() {
                        let res = create_mf_writer(
                            gpu_cfg_pw.as_ref(),
                            &job.path,
                            in_w,
                            in_h,
                            out_w,
                            out_h,
                            clamped_fps,
                            codec,
                            quality,
                            &specs_pw,
                        )
                        .map_err(|e| format!("Prewarm writer failed: {e}"));
                        let _ = job.reply.send(res);
                    }
                    unsafe {
                        let _ = MFShutdown();
                        CoUninitialize();
                    }
                });
                Some(req_tx)
            } else {
                None
            };

            let finalize_worker_tx: Option<mpsc::SyncSender<FinalizeJob>> = if is_ring {
                let (fin_tx, fin_rx) = mpsc::sync_channel::<FinalizeJob>(8);
                let completed_ref = Arc::clone(&completed_worker);
                thread::spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
                            CoUninitialize();
                            return;
                        }
                    }
                    while let Ok(job) = fin_rx.recv() {
                        let fin_ok = unsafe { job.session.writer.Finalize().is_ok() };
                        drop(job.session);
                        if fin_ok {
                            if let Ok(mut q) = completed_ref.lock() {
                                let pos = q
                                    .iter()
                                    .position(|s| s.seq > job.done_seq)
                                    .unwrap_or(q.len());
                                q.insert(
                                    pos,
                                    CompletedSegment {
                                        seq: job.done_seq,
                                        path: job.done_path,
                                        start_secs: job.seg_start_secs,
                                        end_secs: job.seg_end_secs,
                                    },
                                );
                                while q.len() > job.max_keep {
                                    if let Some(evicted) = q.pop_front() {
                                        let _ = std::fs::remove_file(&evicted.path);
                                    }
                                }
                            }
                        }
                    }
                    unsafe {
                        let _ = MFShutdown();
                        CoUninitialize();
                    }
                });
                Some(fin_tx)
            } else {
                None
            };

            let mut prewarm_rx: Option<mpsc::Receiver<Result<WriterSession, String>>> = None;
            let request_prewarm = |next_seq: u64| -> Option<mpsc::Receiver<Result<WriterSession, String>>> {
                let tx = prewarm_worker_tx.as_ref()?;
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                let job = PrewarmJob {
                    path: make_seg_path(next_seq),
                    reply: reply_tx,
                };
                if tx.try_send(job).is_ok() {
                    Some(reply_rx)
                } else {
                    None
                }
            };

            let expected_bytes = (wgc.width as usize) * (wgc.height as usize) * 4;
            let using_gpu_path = gpu_ctx.is_some();
            // CPU-path-only buffers: skip these multi-MB allocations entirely on the GPU path.
            let nv12_bytes = (in_w as usize) * (in_h as usize) * 3 / 2;
            let mut nv12_frame = if using_gpu_path { Vec::new() } else { vec![0u8; nv12_bytes] };
            let mut video_pool = BufferPool::new(nv12_bytes as u32);
            let mut gpu_conv: Option<GpuNv12Converter> = None;
            if let Some(g) = gpu_ctx.as_ref() {
                match GpuNv12Converter::new(g, &frame_layout, clamped_fps, &capture_framing_owned) {
                    Ok(c) => gpu_conv = Some(c),
                    Err(e) => {
                        if let Ok(mut gerr) = err_worker.lock() {
                            *gerr = Some(format!("GPU colour converter failed: {e}"));
                        }
                        wgc.stop();
                        unsafe {
                            let _ = MFShutdown();
                            CoUninitialize();
                        }
                        return;
                    }
                }
            }

            let frame_interval = Duration::from_secs_f64(1.0 / (clamped_fps as f64));
            // Scale the brief WGC phase-alignment wait to the frame budget so 120/144fps ticks
            // (6.9-8.3ms) never waste 30% of their frame time waiting on static frames.
            let phase_wait = Duration::from_micros(
                ((frame_interval.as_micros() as u64) / 8).clamp(400, 2000),
            );

            // Wait briefly for the first WGC frame
            let wait_deadline = Instant::now() + Duration::from_millis(1200);
            while !stop_worker.load(Ordering::Relaxed) {
                if wgc.frame_seq.load(Ordering::Acquire) > 0 || Instant::now() > wait_deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(4));
            }

            let mut local_video_frame = if using_gpu_path { Vec::new() } else { vec![0u8; expected_bytes] };
            let mut local_frame_w = wgc.width;
            let mut local_frame_h = wgc.height;
            let mut last_copied_seq = 0u64;
            let mut consecutive_video_errs: u32 = 0;

            // Drain any stale audio buffered during MFStartup / writer creation / WGC warmup
            // so video frame 0 and audio sample 0 start at the exact same wall-clock instant.
            for a_stream in &audio_streams {
                while a_stream.rx.try_recv().is_ok() {}
            }

            let capture_started = Instant::now();
            if let Ok(mut rings) = rings_worker.lock() {
                for r in rings.iter_mut() {
                    r.last_real_packet_at = capture_started;
                }
            }
            let mut seg_started = capture_started;
            let mut master_tick: u64 = 0;
            let mut seg_local_frame: i64 = 0;
            let mut cumulative_video_secs: f64 = 0.0;

            // SingleFile audio tracking (lossless sample-counter timing)
            let mut single_audio_frames: Vec<u64> = vec![0; audio_streams.len()];
            let mut single_last_pkt: Vec<Instant> = vec![capture_started; audio_streams.len()];
            let mut single_had_audio_local: Vec<bool> = vec![false; audio_streams.len()];
            // Reused scratch Vec across frames so audio draining does zero per-frame Vec allocations.
            let mut pending_chunks: Vec<Vec<u8>> = Vec::with_capacity(16);

            while !stop_worker.load(Ordering::Relaxed) {
                // Briefly wait if a fresh WGC frame is about to arrive on DWM refresh,
                // only when we still have comfortable headroom before the next tick deadline.
                let tick_deadline = capture_started
                    + Duration::from_secs_f64(((master_tick + 1) as f64) / (clamped_fps as f64));
                if wgc.frame_seq.load(Ordering::Acquire) == last_copied_seq
                    && Instant::now() + phase_wait + Duration::from_millis(1) < tick_deadline
                {
                    wgc.wait_for_next_frame(last_copied_seq, phase_wait);
                }

                // 1. Grab latest WGC frame using O(1) pointer swap
                let cur_seq = wgc.frame_seq.load(Ordering::Acquire);
                let mut new_frame = false;
                if gpu_ctx.is_some() {
                    new_frame = cur_seq != last_copied_seq;
                    last_copied_seq = cur_seq;
                } else if cur_seq != last_copied_seq {
                    if let Ok(mut guard) = wgc.slot.lock() {
                        std::mem::swap(&mut local_video_frame, &mut guard.front);
                        local_frame_w = guard.width;
                        local_frame_h = guard.height;
                        last_copied_seq = guard.seq;
                    }
                    // Convert only when a new frame arrived; duplicated frames reuse the last NV12.
                    let local_stride = (local_frame_w as usize) * 4;
                    let local_needed = local_stride * (local_frame_h as usize);
                    if local_frame_w >= 2
                        && local_frame_h >= 2
                        && local_video_frame.len() >= local_needed
                    {
                        let same_native =
                            (local_frame_w & !1) == in_w && (local_frame_h & !1) == in_h;
                        if !cpu_custom_framing && same_native {
                            crate::color_convert::bgra_to_nv12_bt709(
                                &local_video_frame[..local_needed],
                                local_stride,
                                in_w as usize,
                                in_h as usize,
                                &mut nv12_frame,
                            );
                        } else {
                            // Dynamically rescale any mid-clip display resolution change into the
                            // fixed encoder dimensions so the clip keeps displaying uninterrupted.
                            let dyn_layout = FrameLayout::for_fixed_output(
                                local_frame_w,
                                local_frame_h,
                                in_w,
                                in_h,
                                &capture_framing_owned,
                            );
                            crate::color_convert::bgra_to_nv12_bt709_framed(
                                &local_video_frame[..local_needed],
                                local_stride,
                                &dyn_layout,
                                &mut nv12_frame,
                            );
                        }
                    }
                }

                // Exact CFR timestamps within current writer session
                let ts_100ns = (seg_local_frame * 10_000_000i64) / (clamped_fps as i64);
                let next_ts_100ns = ((seg_local_frame + 1) * 10_000_000i64) / (clamped_fps as i64);
                let frame_dur_100ns = (next_ts_100ns - ts_100ns).max(1);

                let Some(sess) = session.as_ref() else {
                    break;
                };

                let write_res = if let (Some(g), Some(conv)) = (gpu_ctx.as_ref(), gpu_conv.as_mut()) {
                    write_gpu_sample(
                        &sess.writer,
                        sess.video_stream,
                        g,
                        conv,
                        new_frame,
                        ts_100ns,
                        frame_dur_100ns,
                    )
                } else {
                    let video_mf_buf = match video_pool.acquire() {
                        Ok(b) => b,
                        Err(e) => {
                            if let Ok(mut g) = err_worker.lock() {
                                *g = Some(format!("Failed to allocate video buffer: {e}"));
                            }
                            break;
                        }
                    };
                    write_mf_sample_with_buffer(
                        &sess.writer,
                        sess.video_stream,
                        &video_mf_buf,
                        &nv12_frame,
                        ts_100ns,
                        frame_dur_100ns,
                    )
                };
                if let Err(e) = write_res {
                    consecutive_video_errs += 1;
                    if consecutive_video_errs >= 30 {
                        if let Ok(mut g) = err_worker.lock() {
                            *g = Some(format!("Write video sample failed: {e}"));
                        }
                        break;
                    }
                } else {
                    consecutive_video_errs = 0;
                }
                seg_local_frame += 1;
                seg_frames_worker.store(seg_local_frame as u64, Ordering::Release);

                // 2. Drain audio cleanly into either AudioRingTracks (SegmentRing) or IMFSinkWriter (SingleFile)
                let now_audio = Instant::now();
                let global_video_secs =
                    cumulative_video_secs + (seg_local_frame as f64) / (clamped_fps as f64);
                video_time_worker.store((global_video_secs * 1000.0).round() as u64, Ordering::Release);

                if is_ring {
                    if let Ok(mut rings) = rings_worker.lock() {
                        for (i, a_stream) in audio_streams.iter().enumerate() {
                            let ring = &mut rings[i];
                            let sr = ring.sample_rate as f64;
                            let ch = ring.channels as usize;
                            let frame_bytes = ch * 4;
                            let expected_frames_now = (global_video_secs * sr).round() as u64;

                            pending_chunks.clear();
                            let mut pending_frames: u64 = 0;
                            while let Ok(chunk) = a_stream.rx.try_recv() {
                                let usable = (chunk.len() / frame_bytes) as u64;
                                if usable > 0 {
                                    pending_frames += usable;
                                    pending_chunks.push(chunk);
                                }
                            }

                            if pending_frames > 0 {
                                let max_ahead = (sr * 0.090) as u64;
                                let resumed_or_first = ring.total_written_frames == 0
                                    || now_audio.duration_since(ring.last_real_packet_at)
                                        > Duration::from_millis(80);

                                // Align silent gaps or initial startup offset to end right at expected_frames_now
                                if resumed_or_first
                                    || ring.total_written_frames + pending_frames + max_ahead
                                        < expected_frames_now
                                {
                                    let target_start =
                                        expected_frames_now.saturating_sub(pending_frames);
                                    if target_start > ring.total_written_frames {
                                        ring.push_silence_frames(
                                            target_start - ring.total_written_frames,
                                        );
                                    }
                                }

                                // Guard against stale backlog pushing audio >90ms ahead of video
                                let mut to_skip_frames = if ring.total_written_frames
                                    + pending_frames
                                    > expected_frames_now + max_ahead
                                {
                                    (ring.total_written_frames + pending_frames)
                                        - (expected_frames_now + max_ahead)
                                } else {
                                    0
                                };

                                for chunk in pending_chunks.drain(..) {
                                    let usable = (chunk.len() / frame_bytes) as u64;
                                    if to_skip_frames >= usable {
                                        to_skip_frames -= usable;
                                        continue;
                                    }
                                    let start_off = (to_skip_frames as usize) * frame_bytes;
                                    to_skip_frames = 0;
                                    ring.push_f32_bytes(&chunk[start_off..]);
                                }
                                ring.last_real_packet_at = now_audio;
                            } else if now_audio.duration_since(ring.last_real_packet_at)
                                > Duration::from_millis(250)
                            {
                                let guard_frames = (ring.sample_rate as u64 / 25).max(1); // ~40ms
                                let target_fill = expected_frames_now.saturating_sub(guard_frames);
                                if target_fill >= ring.total_written_frames + (ring.sample_rate as u64 / 4) {
                                    ring.push_silence_frames(target_fill - ring.total_written_frames);
                                }
                            }
                        }
                    }
                } else {
                    for (i, a_stream) in audio_streams.iter().enumerate() {
                        let sr_f = a_stream.sample_rate as f64;
                        let sr = a_stream.sample_rate as u128;
                        let ch = a_stream.channels.max(1) as usize;
                        let frame_bytes = ch * 4;
                        let expected_frames_now = (global_video_secs * sr_f).round() as u64;

                        pending_chunks.clear();
                        let mut pending_frames: u64 = 0;
                        while let Ok(chunk) = a_stream.rx.try_recv() {
                            let usable = (chunk.len() / frame_bytes) as u64;
                            if usable > 0 {
                                pending_frames += usable;
                                pending_chunks.push(chunk);
                            }
                        }

                        if pending_frames > 0 {
                            let max_ahead = (sr_f * 0.090) as u64;
                            let resumed_or_first = single_audio_frames[i] == 0
                                || now_audio.duration_since(single_last_pkt[i])
                                    > Duration::from_millis(80);

                            if resumed_or_first
                                || single_audio_frames[i] + pending_frames + max_ahead
                                    < expected_frames_now
                            {
                                let target_start =
                                    expected_frames_now.saturating_sub(pending_frames);
                                if target_start > single_audio_frames[i] {
                                    let gap_f =
                                        (target_start - single_audio_frames[i]).min(sr as u64);
                                    let pad = vec![0u8; (gap_f as usize) * frame_bytes];
                                    let ts =
                                        ((single_audio_frames[i] as u128 * 10_000_000) / sr) as i64;
                                    let next_ts = (((single_audio_frames[i] + gap_f) as u128
                                        * 10_000_000)
                                        / sr)
                                        as i64;
                                    let _ = write_mf_audio_sample(
                                        &sess.writer,
                                        sess.audio_streams[i],
                                        &pad,
                                        ts,
                                        (next_ts - ts).max(1),
                                    );
                                    single_audio_frames[i] += gap_f;
                                }
                            }

                            let mut to_skip_frames = if single_audio_frames[i] + pending_frames
                                > expected_frames_now + max_ahead
                            {
                                (single_audio_frames[i] + pending_frames)
                                    - (expected_frames_now + max_ahead)
                            } else {
                                0
                            };

                            for chunk in pending_chunks.drain(..) {
                                let usable = (chunk.len() / frame_bytes) as u64;
                                if to_skip_frames >= usable {
                                    to_skip_frames -= usable;
                                    continue;
                                }
                                let start_off = (to_skip_frames as usize) * frame_bytes;
                                let write_frames = usable - to_skip_frames;
                                to_skip_frames = 0;

                                let ts =
                                    ((single_audio_frames[i] as u128 * 10_000_000) / sr) as i64;
                                let next_ts = (((single_audio_frames[i] + write_frames) as u128
                                    * 10_000_000)
                                    / sr) as i64;
                                let end_off = start_off + (write_frames as usize) * frame_bytes;
                                let pkt_slice = &chunk[start_off..end_off];
                                if !single_had_audio_local[i] {
                                    if pkt_slice.chunks_exact(4).any(|c| {
                                        f32::from_le_bytes([c[0], c[1], c[2], c[3]]).abs() >= 1e-4
                                    }) {
                                        single_had_audio_local[i] = true;
                                    }
                                }
                                let _ = write_mf_audio_sample(
                                    &sess.writer,
                                    sess.audio_streams[i],
                                    pkt_slice,
                                    ts,
                                    (next_ts - ts).max(1),
                                );
                                single_audio_frames[i] += write_frames;
                            }
                            single_last_pkt[i] = now_audio;
                        } else if now_audio.duration_since(single_last_pkt[i])
                            > Duration::from_millis(120)
                        {
                            let guard_frames = (a_stream.sample_rate as u64 / 25).max(1);
                            let target_fill = expected_frames_now.saturating_sub(guard_frames);
                            if target_fill > single_audio_frames[i] {
                                let gap_f = (target_fill - single_audio_frames[i]).min(sr as u64);
                                let pad = vec![0u8; (gap_f as usize) * frame_bytes];
                                let ts =
                                    ((single_audio_frames[i] as u128 * 10_000_000) / sr) as i64;
                                let next_ts = (((single_audio_frames[i] + gap_f) as u128
                                    * 10_000_000)
                                    / sr) as i64;
                                let _ = write_mf_audio_sample(
                                    &sess.writer,
                                    sess.audio_streams[i],
                                    &pad,
                                    ts,
                                    (next_ts - ts).max(1),
                                );
                                single_audio_frames[i] += gap_f;
                            }
                        }
                    }
                }

                // 3. Prewarm next segment cleanly in the background before rotation, then rotate at end of tick
                if let OutputTarget::SegmentRing {
                    segment_seconds,
                    wrap_count,
                    ..
                } = &target
                {
                    let forced = seg_local_frame >= 1 && rotate_worker.swap(false, Ordering::AcqRel);
                    let target_frames = (*segment_seconds as i64) * (clamped_fps as i64);
                    let prewarm_at = segment_prewarm_frame(target_frames, clamped_fps);
                    if prewarm_rx.is_none() && !forced && seg_local_frame >= prewarm_at {
                        prewarm_rx = request_prewarm(cur_seg_seq + 1);
                    }
                    if forced || seg_local_frame >= target_frames {
                        let done_seq = cur_seg_seq;
                        let done_path = make_seg_path(done_seq);
                        let done_frames = seg_local_frame.max(1) as u64;
                        let seg_dur_secs = (done_frames as f64) / (clamped_fps as f64);
                        let seg_start_secs = cumulative_video_secs;
                        let seg_end_secs = seg_start_secs + seg_dur_secs;
                        cumulative_video_secs = seg_end_secs;

                        let max_keep = (*wrap_count).max(8);

                        if let Some(old_session) = session.take() {
                            let job = FinalizeJob {
                                session: old_session,
                                done_seq,
                                done_path,
                                seg_start_secs,
                                seg_end_secs,
                                max_keep,
                            };
                            if let Some(fin_tx) = finalize_worker_tx.as_ref() {
                                let _ = fin_tx.send(job);
                            }
                        }

                        cur_seg_seq += 1;
                        let next_path = make_seg_path(cur_seg_seq);
                        let prewarmed = prewarm_rx.take().and_then(|rx| rx.recv().ok());
                        let next_sess_res = match prewarmed {
                            Some(Ok(s)) => Ok(s),
                            _ => {
                                // Either forced early rotation or transient prewarm error: create
                                // directly with one retry so a momentary driver/disk hiccup never
                                // kills background clipping.
                                create_mf_writer(
                                    gpu_cfg.as_ref(),
                                    &next_path,
                                    in_w,
                                    in_h,
                                    out_w,
                                    out_h,
                                    clamped_fps,
                                    codec,
                                    quality,
                                    &audio_specs,
                                )
                                .or_else(|_| {
                                    thread::sleep(Duration::from_millis(20));
                                    create_mf_writer(
                                        gpu_cfg.as_ref(),
                                        &next_path,
                                        in_w,
                                        in_h,
                                        out_w,
                                        out_h,
                                        clamped_fps,
                                        codec,
                                        quality,
                                        &audio_specs,
                                    )
                                })
                                .map_err(|e| format!("Segment writer failed: {e}"))
                            }
                        };

                        match next_sess_res {
                            Ok(new_sess) => {
                                session = Some(new_sess);
                                seg_started = Instant::now();
                                seg_local_frame = 0;
                                seg_frames_worker.store(0, Ordering::Release);
                                seq_worker.store(cur_seg_seq, Ordering::Release);
                            }
                            Err(e) => {
                                if let Ok(mut g) = err_worker.lock() {
                                    *g = Some(e);
                                }
                                break;
                            }
                        }
                    }
                }

                // Master continuous CFR pacing (never jump silently on brief stalls so video_secs == wall_secs!)
                master_tick += 1;
                let next_tick = capture_started
                    + Duration::from_secs_f64((master_tick as f64) / (clamped_fps as f64));
                let now = Instant::now();
                if next_tick > now {
                    pacer.wait_until(next_tick, &stop_worker);
                } else if now - next_tick > Duration::from_millis(1000) && frame_interval.as_nanos() > 0 {
                    // Only jump master_tick after an extreme >1s OS suspend/freeze
                    let elapsed_ticks =
                        ((now - capture_started).as_secs_f64() * (clamped_fps as f64)).floor()
                            as u64;
                    master_tick = master_tick.max(elapsed_ticks);
                }
            }

            if let Ok(mut g) = had_audio_worker.lock() {
                *g = single_had_audio_local;
            }
            let _ = seg_started;
            // Signal all audio capture threads to stop in parallel before joining anything.
            for a in &audio_streams {
                a.signal_stop();
            }
            // Drop persistent worker channels cleanly without blocking shutdown on pending writes.
            drop(prewarm_rx.take());
            drop(prewarm_worker_tx);
            drop(finalize_worker_tx);
            if let Some(sess) = session.take() {
                if !is_ring {
                    unsafe {
                        let _ = sess.writer.Finalize();
                    }
                }
            }
            wgc.stop();
            for mut a in audio_streams {
                a.stop();
            }
            if let Some(h) = mmcss {
                unsafe {
                    let _ = AvRevertMmThreadCharacteristics(h);
                }
            }
            unsafe {
                let _ = MFShutdown();
                CoUninitialize();
            }
        });

        Ok(Self {
            stop,
            rotate_now,
            active_seg_seq,
            current_seg_frames,
            video_time_ms,
            completed_segments,
            audio_rings,
            single_track_had_audio,
            worker: Some(worker),
            last_error,
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for NativeRecorderHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::{segment_prewarm_frame, AudioRingTrack, RingChunk};
    use std::time::Instant;

    #[test]
    fn segment_prewarm_always_fires_before_rotation_including_1s_segments() {
        for fps in [30u32, 60, 120, 144] {
            for seg_secs in [1i64, 2, 3] {
                let target = seg_secs * (fps as i64);
                let at = segment_prewarm_frame(target, fps);
                // Must trigger strictly before rotation with >= 650ms of background headroom.
                assert!(at > 0 && at < target, "fps={fps} seg={seg_secs} at={at} target={target}");
                let headroom_ms = ((target - at) as f64 / (fps as f64)) * 1000.0;
                assert!(
                    headroom_ms >= 650.0,
                    "fps={fps} seg={seg_secs} headroom_ms={headroom_ms}"
                );
            }
        }
    }

    #[test]
    fn sparse_audio_ring_coalesces_silence_and_writes_exact_wav() {
        let mut ring = AudioRingTrack::new(1000, 2, 5, Instant::now());
        // 2 seconds of silence -> single coalesced Silence chunk (zero PCM allocation)
        ring.push_silence_frames(1000);
        ring.push_silence_frames(1000);
        assert_eq!(ring.chunks.len(), 1);
        assert!(matches!(ring.chunks[0], RingChunk::Silence(2000)));

        // Push 1000 frames of digital-zero f32 bytes -> also coalesces into Silence!
        let zero_f32 = vec![0u8; 1000 * 2 * 4];
        ring.push_f32_bytes(&zero_f32);
        assert_eq!(ring.chunks.len(), 1);
        assert!(matches!(ring.chunks[0], RingChunk::Silence(3000)));

        // Push 500 frames of real non-zero audio (+0.5 on L, -0.5 on R)
        let mut tone = Vec::with_capacity(500 * 2 * 4);
        for _ in 0..500 {
            tone.extend_from_slice(&0.5f32.to_le_bytes());
            tone.extend_from_slice(&(-0.5f32).to_le_bytes());
        }
        ring.push_f32_bytes(&tone);
        assert_eq!(ring.chunks.len(), 2);
        assert_eq!(ring.queued_frames, 3500);

        // Push 3 more seconds of silence -> trims oldest 1500 frames (max_keep = 5000)
        ring.push_silence_frames(3000);
        assert_eq!(ring.queued_frames, 5000);
        assert_eq!(ring.ring_start_frame, 1500);
        assert_eq!(ring.total_written_frames, 6500);

        // Window [0.0, 2.5) is pure silence; window [2.5, 5.0) contains the tone
        assert!(!ring.has_audio_in_window(1.5, 2.5));
        assert!(ring.has_audio_in_window(2.5, 5.0));
        assert!(!ring.has_audio_in_window(3.6, 5.0));

        // Write a 2.5s window from t=2.5s..5.0s (covers 500 silent + 500 tone + 1500 silent)
        let tmp = std::env::temp_dir().join("moment_test_sparse_ring.wav");
        ring.write_wav_window(2.5, 5.0, &tmp).expect("write wav");
        let wav = std::fs::read(&tmp).expect("read wav");
        let _ = std::fs::remove_file(&tmp);

        // 44 byte WAV header + 2500 frames * 2 channels * 2 bytes = 10044 bytes
        assert_eq!(wav.len(), 44 + 2500 * 4);
        let pcm = &wav[44..];
        // Frame 499 is silent
        assert_eq!(i16::from_le_bytes([pcm[499 * 4], pcm[499 * 4 + 1]]), 0);
        // Frame 500 is tone (+16383, -16383)
        let l = i16::from_le_bytes([pcm[500 * 4], pcm[500 * 4 + 1]]);
        let r = i16::from_le_bytes([pcm[500 * 4 + 2], pcm[500 * 4 + 3]]);
        assert!((l - 16383).abs() <= 1);
        assert!((r + 16383).abs() <= 1);
        // Frame 1000 is silent again
        assert_eq!(i16::from_le_bytes([pcm[1000 * 4], pcm[1000 * 4 + 1]]), 0);
    }

    #[test]
    fn sparse_audio_ring_o1_cursor_trim_preserves_exact_samples() {
        let mut ring = AudioRingTrack::new(1000, 2, 2, Instant::now()); // keeps 2000 frames
        // Push 3000 frames of monotonically ramping samples so trimming advances `offset` mid-chunk.
        let mut ramp = Vec::with_capacity(3000 * 2 * 4);
        for i in 0..3000u32 {
            let v = (i as f32) / 3000.0;
            ramp.extend_from_slice(&v.to_le_bytes());
            ramp.extend_from_slice(&(-v).to_le_bytes());
        }
        ring.push_f32_bytes(&ramp);
        assert_eq!(ring.ring_start_frame, 1000);
        assert_eq!(ring.queued_frames, 2000);
        assert_eq!(ring.total_written_frames, 3000);
        // Verify front chunk trimmed via O(1) offset rather than realloc/memmove
        assert!(matches!(ring.chunks.front(), Some(RingChunk::Pcm { offset, .. }) if *offset == 2000));

        // Window [1.0, 2.0) must read frames 1000..2000 accurately.
        let tmp = std::env::temp_dir().join("moment_test_o1_cursor_ring.wav");
        ring.write_wav_window(1.0, 2.0, &tmp).expect("write wav");
        let wav = std::fs::read(&tmp).expect("read wav");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(wav.len(), 44 + 1000 * 4);
        let pcm = &wav[44..];
        let expected_first = ((1000.0f32 / 3000.0) * 32767.0) as i16;
        let expected_last = ((1999.0f32 / 3000.0) * 32767.0) as i16;
        let first_l = i16::from_le_bytes([pcm[0], pcm[1]]);
        let last_l = i16::from_le_bytes([pcm[999 * 4], pcm[999 * 4 + 1]]);
        assert!((first_l - expected_first).abs() <= 1, "first_l={first_l} expected={expected_first}");
        assert!((last_l - expected_last).abs() <= 1, "last_l={last_l} expected={expected_last}");
    }
}
