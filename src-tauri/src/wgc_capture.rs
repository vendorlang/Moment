use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{w, Interface};
use windows::Win32::Foundation::{HANDLE, HMODULE, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIDevice1, IDXGIFactory1, IDXGIKeyedMutex,
    IDXGIResource, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThread,
    SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

/// Ping-pong double-buffered keyed-mutex BGRA textures owned by `GpuContext`.
/// WGC always copies into the back slot (`1 - latest_idx`) while the encoder's VideoProcessor
/// reads from `latest_idx`, eliminating cross-device keyed-mutex contention at 144Hz-360Hz and
/// under 99% GPU game load. Dynamically resized whenever display resolution changes mid-clip.
pub struct SharedGpuTexture {
    pub shared: [ID3D11Texture2D; 2],
    pub keyed: [IDXGIKeyedMutex; 2],
    pub handles: [usize; 2],
    pub width: u32,
    pub height: u32,
    pub generation: u64,
}
unsafe impl Send for SharedGpuTexture {}

/// Zero-copy GPU capture context: frames stay in VRAM and go straight to the hardware encoder.
/// The WGC device copies each frame into the back keyed-mutex shared texture owned by this
/// (video-capable) device; the recorder's D3D11 VideoProcessor converts & scales the front slot into NV12.
pub struct GpuContext {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub shared_slot: Mutex<SharedGpuTexture>,
    pub latest_idx: AtomicUsize,
}
unsafe impl Send for GpuContext {}
unsafe impl Sync for GpuContext {}

fn make_shared_pair(
    device: &ID3D11Device,
    w: u32,
    h: u32,
) -> windows::core::Result<([ID3D11Texture2D; 2], [IDXGIKeyedMutex; 2], [usize; 2])> {
    let s0 = make_texture(device, w, h, true)?;
    let k0: IDXGIKeyedMutex = s0.cast()?;
    let r0: IDXGIResource = s0.cast()?;
    let h0 = unsafe { r0.GetSharedHandle()? }.0 as usize;

    let s1 = make_texture(device, w, h, true)?;
    let k1: IDXGIKeyedMutex = s1.cast()?;
    let r1: IDXGIResource = s1.cast()?;
    let h1 = unsafe { r1.GetSharedHandle()? }.0 as usize;

    Ok(([s0, s1], [k0, k1], [h0, h1]))
}

impl GpuContext {
    /// Ensures both shared VRAM textures match `(w, h)`. If the display resolution changed
    /// mid-capture, allocates a new ping-pong pair and increments `generation`.
    pub fn ensure_shared_size(&self, w: u32, h: u32) -> windows::core::Result<([usize; 2], u64)> {
        let w = w.max(2);
        let h = h.max(2);
        let mut slot = self.shared_slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.width == w && slot.height == h {
            return Ok((slot.handles, slot.generation));
        }
        let (shared, keyed, handles) = make_shared_pair(&self.device, w, h)?;
        slot.shared = shared;
        slot.keyed = keyed;
        slot.handles = handles;
        slot.width = w;
        slot.height = h;
        slot.generation += 1;
        self.latest_idx.store(0, Ordering::Release);
        Ok((handles, slot.generation))
    }

    pub fn snapshot_shared(
        &self,
    ) -> (
        [ID3D11Texture2D; 2],
        [IDXGIKeyedMutex; 2],
        usize,
        u32,
        u32,
        u64,
    ) {
        let slot = self.shared_slot.lock().unwrap_or_else(|e| e.into_inner());
        let latest = self.latest_idx.load(Ordering::Acquire) & 1;
        (
            [slot.shared[0].clone(), slot.shared[1].clone()],
            [slot.keyed[0].clone(), slot.keyed[1].clone()],
            latest,
            slot.width,
            slot.height,
            slot.generation,
        )
    }
}

fn make_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    shared: bool,
) -> windows::core::Result<ID3D11Texture2D> {
    {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32 } else { 0 },
        };
        let mut tex = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex))? };
        tex.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    }
}

pub fn list_capture_gpus() -> Vec<(u32, String, u64)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return out;
        };
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            if let Ok(desc) = adapter.GetDesc1() {
                if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) == 0 {
                    let end = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..end])
                        .trim()
                        .to_string();
                    let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
                    if !name.is_empty() {
                        out.push((idx, name, vram_mb));
                    }
                }
            }
            idx += 1;
        }
    }
    out
}

pub fn list_capture_monitors() -> Vec<(usize, String, u32, u32, u32)> {
    let Ok(monitors) = Monitor::enumerate() else {
        return Vec::new();
    };
    monitors
        .into_iter()
        .enumerate()
        .map(|(fallback_idx, m)| {
            let idx = m.index().unwrap_or(fallback_idx + 1);
            let name = m
                .device_string()
                .ok()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| m.name().ok())
                .unwrap_or_else(|| format!("Display {idx}"));
            let w = m.width().unwrap_or(0);
            let h = m.height().unwrap_or(0);
            let hz = m.refresh_rate().unwrap_or(60);
            (idx, name, w, h, hz)
        })
        .collect()
}

fn create_gpu(
    width: u32,
    height: u32,
    gpu_index: Option<u32>,
) -> windows::core::Result<GpuContext> {
        unsafe {
            let chosen_adapter: Option<IDXGIAdapter> = gpu_index.and_then(|idx| {
                CreateDXGIFactory1::<IDXGIFactory1>()
                    .ok()
                    .and_then(|f| f.EnumAdapters1(idx).ok())
                    .and_then(|a| a.cast::<IDXGIAdapter>().ok())
            });
            let driver_type = if chosen_adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            };

            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                chosen_adapter.as_ref(),
                driver_type,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let context = context.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let mt: ID3D11Multithread = device.cast()?;
            let _ = mt.SetMultithreadProtected(true);
            // Elevate WDDM GPU scheduling priority (like OBS) so our lightweight NV12 blit and
            // hardware encode aren't starved when a game runs at 99-100% GPU utilization.
            if let Ok(dxgi_dev) = device.cast::<IDXGIDevice>() {
                if dxgi_dev.SetGPUThreadPriority(5).is_err() {
                    let _ = dxgi_dev.SetGPUThreadPriority(1);
                }
            }
            if let Ok(dxgi_dev1) = device.cast::<IDXGIDevice1>() {
                let _ = dxgi_dev1.SetMaximumFrameLatency(1);
            }
            let (shared, keyed, handles) = make_shared_pair(&device, width, height)?;
            let shared_slot = Mutex::new(SharedGpuTexture {
                shared,
                keyed,
                handles,
                width,
                height,
                generation: 1,
            });
            Ok(GpuContext {
                device,
                context,
                shared_slot,
                latest_idx: AtomicUsize::new(0),
            })
        }
}

pub struct SharedFrameSlot {
    pub front: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
}

struct HandlerFlags {
    slot: Arc<Mutex<SharedFrameSlot>>,
    frame_seq: Arc<AtomicU64>,
    frame_ready: Arc<(Mutex<u64>, Condvar)>,
    stop: Arc<AtomicBool>,
    expected_bytes: usize,
    gpu_ctx: Option<Arc<GpuContext>>,
}

struct WgcGpuTarget {
    ctx: ID3D11DeviceContext,
    shared: [ID3D11Texture2D; 2],
    keyed: [IDXGIKeyedMutex; 2],
    width: u32,
    height: u32,
    generation: u64,
}

struct WgcHandler {
    slot: Arc<Mutex<SharedFrameSlot>>,
    frame_seq: Arc<AtomicU64>,
    frame_ready: Arc<(Mutex<u64>, Condvar)>,
    stop: Arc<AtomicBool>,
    scratch: Vec<u8>,
    gpu_ctx: Option<Arc<GpuContext>>,
    gpu_state: Option<WgcGpuTarget>,
}

impl GraphicsCaptureApiHandler for WgcHandler {
    type Flags = HandlerFlags;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let expected = ctx.flags.expected_bytes;
        Ok(Self {
            slot: ctx.flags.slot,
            frame_seq: ctx.flags.frame_seq,
            frame_ready: ctx.flags.frame_ready,
            stop: ctx.flags.stop,
            scratch: if ctx.flags.gpu_ctx.is_some() {
                Vec::new()
            } else {
                vec![0u8; expected]
            },
            gpu_ctx: ctx.flags.gpu_ctx,
            gpu_state: None,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.stop.load(Ordering::Relaxed) {
            capture_control.stop();
            return Ok(());
        }

        if let Some(gpu_ctx) = self.gpu_ctx.as_ref() {
            let src = unsafe { frame.as_raw_texture() };
            let mut src_desc = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                src.GetDesc(&mut src_desc);
            }
            if src_desc.Width < 2 || src_desc.Height < 2 {
                return Ok(());
            }

            let needs_reopen = match self.gpu_state.as_ref() {
                Some(st) => st.width != src_desc.Width || st.height != src_desc.Height,
                None => true,
            };

            if needs_reopen {
                // Display resolution changed mid-capture (e.g. stretched fullscreen game or
                // Windows display settings change): resize both shared VRAM textures so we keep
                // capturing live frames instead of dropping or faulting D3D11.
                self.gpu_state = None;
                let Ok((handles, generation)) =
                    gpu_ctx.ensure_shared_size(src_desc.Width, src_desc.Height)
                else {
                    return Ok(());
                };
                let open_res = (|| -> windows::core::Result<WgcGpuTarget> {
                    let dev = unsafe { src.GetDevice()? };
                    let ctx = unsafe { dev.GetImmediateContext()? };
                    let open_one = |h: usize| -> windows::core::Result<(ID3D11Texture2D, IDXGIKeyedMutex)> {
                        let mut opened: Option<ID3D11Texture2D> = None;
                        unsafe {
                            dev.OpenSharedResource(
                                HANDLE(h as *mut std::ffi::c_void),
                                &mut opened,
                            )?;
                        }
                        let shared = opened.ok_or_else(|| {
                            windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
                        })?;
                        let keyed: IDXGIKeyedMutex = shared.cast()?;
                        Ok((shared, keyed))
                    };
                    let (s0, k0) = open_one(handles[0])?;
                    let (s1, k1) = open_one(handles[1])?;
                    Ok(WgcGpuTarget {
                        ctx,
                        shared: [s0, s1],
                        keyed: [k0, k1],
                        width: src_desc.Width,
                        height: src_desc.Height,
                        generation,
                    })
                })();
                match open_res {
                    Ok(target) => self.gpu_state = Some(target),
                    Err(_) => return Ok(()),
                }
            }

            if let Some(target) = self.gpu_state.as_ref() {
                let _ = target.generation;
                // Write into the back slot so the encoder reading `latest_idx` never stalls us.
                let write_idx = 1 - (gpu_ctx.latest_idx.load(Ordering::Acquire) & 1);
                let copy_res = unsafe {
                    match target.keyed[write_idx].AcquireSync(0, 20) {
                        Ok(()) => {
                            target.ctx.CopyResource(&target.shared[write_idx], src);
                            let _ = target.keyed[write_idx].ReleaseSync(0);
                            target.ctx.Flush();
                            gpu_ctx.latest_idx.store(write_idx, Ordering::Release);
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                };
                if let Err(e) = copy_res {
                    // On non-timeout D3D11 errors (e.g. driver reset / invalidated shared handle),
                    // drop our opened handles so the next frame automatically re-opens cleanly.
                    let code = e.code();
                    let is_timeout = code == windows::core::HRESULT(WAIT_TIMEOUT.0 as i32)
                        || code == windows::core::HRESULT::from_win32(WAIT_TIMEOUT.0);
                    if !is_timeout {
                        self.gpu_state = None;
                    }
                    return Ok(());
                }
            }

            let seq = self.frame_seq.fetch_add(1, Ordering::AcqRel) + 1;
            if let Ok(mut ready_seq) = self.frame_ready.0.lock() {
                *ready_seq = seq;
                self.frame_ready.1.notify_all();
            }
            return Ok(());
        }

        let fw = frame.width();
        let fh = frame.height();
        if fw < 2 || fh < 2 {
            return Ok(());
        }
        let row_bytes = (fw as usize) * 4;
        let expected_bytes = row_bytes * (fh as usize);
        if self.scratch.len() != expected_bytes {
            self.scratch.resize(expected_bytes, 0);
        }

        let Ok(mut frame_buf) = frame.buffer() else {
            return Ok(());
        };
        let has_padding = frame_buf.has_padding();
        let raw = frame_buf.as_raw_buffer();

        if !has_padding && raw.len() >= expected_bytes {
            self.scratch[..expected_bytes].copy_from_slice(&raw[..expected_bytes]);
        } else {
            let stride = raw.len() / (fh as usize);
            if stride >= row_bytes {
                for y in 0..(fh as usize) {
                    let src_off = y * stride;
                    let dst_off = y * row_bytes;
                    if src_off + row_bytes > raw.len() || dst_off + row_bytes > self.scratch.len() {
                        return Ok(());
                    }
                    self.scratch[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&raw[src_off..src_off + row_bytes]);
                }
            } else {
                return Ok(());
            }
        }

        // O(1) pointer swap under lock (no multi-MB memcpy under mutex!)
        let new_seq = if let Ok(mut guard) = self.slot.lock() {
            std::mem::swap(&mut self.scratch, &mut guard.front);
            guard.width = fw;
            guard.height = fh;
            guard.seq += 1;
            self.frame_seq.store(guard.seq, Ordering::Release);
            Some(guard.seq)
        } else {
            None
        };
        if let Some(seq) = new_seq {
            if let Ok(mut ready_seq) = self.frame_ready.0.lock() {
                *ready_seq = seq;
                self.frame_ready.1.notify_all();
            }
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        // Do NOT set `self.stop = true`: if Windows closes the WGC item during a resolution
        // or fullscreen mode switch, the capture thread loop will automatically re-attach.
        self.frame_ready.1.notify_all();
        Ok(())
    }
}

pub struct WgcFrameSource {
    pub width: u32,
    pub height: u32,
    pub slot: Arc<Mutex<SharedFrameSlot>>,
    pub gpu: Option<Arc<GpuContext>>,
    pub frame_seq: Arc<AtomicU64>,
    frame_ready: Arc<(Mutex<u64>, Condvar)>,
    stop: Arc<AtomicBool>,
    capture_thread: Option<JoinHandle<()>>,
}

impl WgcFrameSource {
    /// Wait briefly if a new compositor frame is about to arrive, avoiding duplicate-frame phase jitter.
    pub fn wait_for_next_frame(&self, last_seq: u64, max_wait: Duration) {
        if self.frame_seq.load(Ordering::Acquire) != last_seq {
            return;
        }
        if let Ok(guard) = self.frame_ready.0.lock() {
            if *guard != last_seq {
                return;
            }
            let _ = self.frame_ready.1.wait_timeout(guard, max_wait);
        }
    }
    pub fn start(
        want_gpu: bool,
        monitor_index: Option<usize>,
        gpu_index: Option<u32>,
    ) -> Result<Self, String> {
        let monitor = monitor_index
            .and_then(|idx| Monitor::from_index(idx).ok())
            .or_else(|| Monitor::primary().ok())
            .ok_or_else(|| "Failed to locate monitor for WGC.".to_string())?;
        let width = monitor
            .width()
            .map_err(|e| format!("Failed to read monitor width: {e}"))?;
        let height = monitor
            .height()
            .map_err(|e| format!("Failed to read monitor height: {e}"))?;

        if width == 0 || height == 0 {
            return Err("Selected monitor reported zero dimensions.".into());
        }

        let gpu = if want_gpu && width % 2 == 0 && height % 2 == 0 {
            create_gpu(width, height, gpu_index).ok().map(Arc::new)
        } else {
            None
        };

        let row_bytes = (width as usize) * 4;
        let expected_bytes = row_bytes * (height as usize);
        let slot = Arc::new(Mutex::new(SharedFrameSlot {
            front: if gpu.is_some() {
                Vec::new()
            } else {
                vec![0u8; expected_bytes]
            },
            width,
            height,
            seq: 0,
        }));
        let frame_seq = Arc::new(AtomicU64::new(0));
        let frame_ready = Arc::new((Mutex::new(0u64), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let slot_cap = Arc::clone(&slot);
        let seq_cap = Arc::clone(&frame_seq);
        let ready_cap = Arc::clone(&frame_ready);
        let stop_cap = Arc::clone(&stop);
        let gpu_cap = gpu.clone();
        let mut initial_monitor = Some(monitor);

        let capture_thread = thread::spawn(move || {
            // Prioritize the WGC capture loop with MMCSS so CPU-heavy games never delay frames.
            let mut mmcss_task = 0u32;
            let mmcss = unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                AvSetMmThreadCharacteristicsW(w!("Capture"), &mut mmcss_task).ok()
            };
            while !stop_cap.load(Ordering::Relaxed) {
                let mon = initial_monitor.take().or_else(|| {
                    monitor_index
                        .and_then(|idx| Monitor::from_index(idx).ok())
                        .or_else(|| Monitor::primary().ok())
                });
                let Some(mon) = mon else {
                    thread::sleep(Duration::from_millis(150));
                    continue;
                };

                let flags = HandlerFlags {
                    slot: Arc::clone(&slot_cap),
                    frame_seq: Arc::clone(&seq_cap),
                    frame_ready: Arc::clone(&ready_cap),
                    stop: Arc::clone(&stop_cap),
                    expected_bytes,
                    gpu_ctx: gpu_cap.clone(),
                };

                // Never set a custom MinUpdateInterval near 1/target_fps: DWM quantizes capture
                // ticks to integer monitor refreshes (e.g. on 144Hz @ 60fps, 2 refreshes = 13.89ms
                // gets skipped to 3 refreshes = 20.83ms = 48fps!), causing constant micro-stutters
                // on 144Hz/165Hz/VRR displays. Default delivers every dirty frame with zero cadence
                // aliasing and 0 callbacks/sec on a static screen.
                let settings = Settings::new(
                    mon,
                    CursorCaptureSettings::Default,
                    DrawBorderSettings::WithoutBorder,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Default,
                    DirtyRegionSettings::Default,
                    ColorFormat::Bgra8,
                    flags,
                );

                // If Windows invalidates/closes WGC during a display resolution or fullscreen
                // mode switch, wait briefly for DWM to settle and automatically re-attach.
                let _ = WgcHandler::start(settings);
                if !stop_cap.load(Ordering::Relaxed) {
                    for _ in 0..12 {
                        if stop_cap.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(12));
                    }
                }
            }
            if let Some(h) = mmcss {
                unsafe {
                    let _ = AvRevertMmThreadCharacteristics(h);
                }
            }
        });

        Ok(Self {
            width,
            height,
            slot,
            gpu,
            frame_seq,
            frame_ready,
            stop,
            capture_thread: Some(capture_thread),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.frame_ready.1.notify_all();
        if let Some(h) = self.capture_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WgcFrameSource {
    fn drop(&mut self) {
        self.stop();
    }
}
