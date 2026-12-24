//! Explicit BGRA (full-range sRGB/BT.709) -> NV12 (BT.709, limited/studio range) conversion.
//!
//! Previously the encoder was fed RGB and Media Foundation silently inserted its own colour
//! converter, whose matrix / range choice did not always match the BT.709 tags written into the
//! file. That mismatch shifts colours on playback (whites/greys picking up a warm, yellowish cast).
//! Doing the conversion ourselves guarantees the pixels match the signalled colour space exactly.

use crate::wgc_capture::GpuContext;
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor,
    ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_TEX2D_VPIV,
    D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_PROCESSOR_FILTER_EDGE_ENHANCEMENT, D3D11_VIDEO_PROCESSOR_FILTER_NOISE_REDUCTION,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_QUALITY, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

// ---------------------------------------------------------------------------------------------
// CPU path
// ---------------------------------------------------------------------------------------------

// BT.709 limited range, 16.16 fixed point (coefficients pre-scaled by 219/255 and 224/255).
// Rows sum exactly to 0 for chroma, so neutral greys/whites stay perfectly neutral (Cb=Cr=128).
const YR: i32 = 11966;
const YG: i32 = 40254;
const YB: i32 = 4064;
const UR: i32 = -6596;
const UG: i32 = -22188;
const UB: i32 = 28784;
const VR: i32 = 28784;
const VG: i32 = -26145;
const VB: i32 = -2639;

#[inline(always)]
fn y_of(r: i32, g: i32, b: i32) -> u8 {
    (((YR * r + YG * g + YB * b + 32768) >> 16) + 16).clamp(16, 235) as u8
}

/// Converts a top-down BGRA frame into a contiguous NV12 buffer (`w*h` luma + `w*h/2` chroma).
/// `w` and `h` must be even. `src_stride` is the BGRA row pitch in bytes.
pub fn bgra_to_nv12_bt709(src: &[u8], src_stride: usize, w: usize, h: usize, dst: &mut [u8]) {
    let (y_plane, uv_plane) = dst.split_at_mut(w * h);
    let rows_per_job = 64usize; // must be even
    let jobs = h.div_ceil(rows_per_job);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
        .min(jobs.max(1));

    // Split planes into per-thread row bands so each thread owns disjoint output slices.
    let band_rows = (h.div_ceil(threads) + 1) & !1;
    let mut y_rest = y_plane;
    let mut uv_rest = uv_plane;
    std::thread::scope(|s| {
        let mut row0 = 0usize;
        while row0 < h {
            let rows = band_rows.min(h - row0);
            let (y_band, y_next) = std::mem::take(&mut y_rest).split_at_mut(rows * w);
            let (uv_band, uv_next) = std::mem::take(&mut uv_rest).split_at_mut((rows / 2) * w);
            y_rest = y_next;
            uv_rest = uv_next;
            let start = row0;
            s.spawn(move || convert_band(src, src_stride, w, start, rows, y_band, uv_band));
            row0 += rows;
        }
    });
}

fn convert_band(
    src: &[u8],
    src_stride: usize,
    w: usize,
    row0: usize,
    rows: usize,
    y_out: &mut [u8],
    uv_out: &mut [u8],
) {
    for pair in 0..rows / 2 {
        let r_top = row0 + pair * 2;
        let s0 = &src[r_top * src_stride..r_top * src_stride + w * 4];
        let s1 = &src[(r_top + 1) * src_stride..(r_top + 1) * src_stride + w * 4];
        let (y0, y1) = y_out[pair * 2 * w..(pair * 2 + 2) * w].split_at_mut(w);
        let uv = &mut uv_out[pair * w..(pair + 1) * w];

        for x in (0..w).step_by(2) {
            let i = x * 4;
            let (b00, g00, r00) = (s0[i] as i32, s0[i + 1] as i32, s0[i + 2] as i32);
            let (b01, g01, r01) = (s0[i + 4] as i32, s0[i + 5] as i32, s0[i + 6] as i32);
            let (b10, g10, r10) = (s1[i] as i32, s1[i + 1] as i32, s1[i + 2] as i32);
            let (b11, g11, r11) = (s1[i + 4] as i32, s1[i + 5] as i32, s1[i + 6] as i32);

            y0[x] = y_of(r00, g00, b00);
            y0[x + 1] = y_of(r01, g01, b01);
            y1[x] = y_of(r10, g10, b10);
            y1[x + 1] = y_of(r11, g11, b11);

            // 2x2 box average for chroma (sum of 4 -> fold the /4 into the shift).
            let r = r00 + r01 + r10 + r11;
            let g = g00 + g01 + g10 + g11;
            let b = b00 + b01 + b10 + b11;
            let u = ((UR * r + UG * g + UB * b + (1 << 17)) >> 18) + 128;
            let v = ((VR * r + VG * g + VB * b + (1 << 17)) >> 18) + 128;
            uv[x] = u.clamp(16, 240) as u8;
            uv[x + 1] = v.clamp(16, 240) as u8;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// GPU path (D3D11 video processor with explicit colour spaces; also performs any downscale)
// ---------------------------------------------------------------------------------------------

pub struct GpuNv12Converter {
    video_ctx: ID3D11VideoContext1,
    processor: ID3D11VideoProcessor,
    input_views: [ID3D11VideoProcessorInputView; 2],
    video_device: ID3D11VideoDevice,
    enumerator: ID3D11VideoProcessorEnumerator,
    pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    /// Most recent converted frame; re-submitted as-is when the compositor delivered no new
    /// frame (static screen / game below capture FPS), saving a full GPU blit per duplicate.
    last: Option<ID3D11Texture2D>,
    in_gen: u64,
    fps: u32,
    framing: String,
    out_w: u32,
    out_h: u32,
}

// Used from MTA worker threads on a multithread-protected device.
unsafe impl Send for GpuNv12Converter {}

/// Source/destination framing geometry computed from a capture framing mode.
#[derive(Debug, Clone, Copy)]
pub struct FrameLayout {
    pub out_w: u32,
    pub out_h: u32,
    pub src_x: u32,
    pub src_y: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub dst_x: u32,
    pub dst_y: u32,
    pub dst_w: u32,
    pub dst_h: u32,
}

impl FrameLayout {
    pub fn compute(src_w: u32, src_h: u32, resolution: Option<u32>, framing: &str) -> Self {
        let even = |v: f64| -> u32 { ((v.round() as u32).max(2)) & !1 };
        let base_h = resolution
            .filter(|&h| h > 0 && h < src_h)
            .unwrap_or(src_h)
            & !1;

        let spec: Option<(u32, u32, &str)> = match framing.trim() {
            "16:9_stretch" => Some((16, 9, "stretch")),
            "16:9_crop" => Some((16, 9, "crop")),
            "16:9_fit" => Some((16, 9, "fit")),
            "9:16_crop" => Some((9, 16, "crop")),
            "9:16_stretch" => Some((9, 16, "stretch")),
            "9:16_fit" => Some((9, 16, "fit")),
            "4:3_stretch" => Some((4, 3, "stretch")),
            "4:3_crop" => Some((4, 3, "crop")),
            "1:1_crop" => Some((1, 1, "crop")),
            "1:1_stretch" => Some((1, 1, "stretch")),
            "21:9_crop" => Some((21, 9, "crop")),
            _ => None,
        };

        let Some((ar_num, ar_den, fit_kind)) = spec else {
            let out_w = if base_h < src_h {
                even((src_w as f64) * (base_h as f64) / (src_h.max(1) as f64))
            } else {
                src_w & !1
            };
            let out_h = base_h.max(2);
            return Self {
                out_w,
                out_h,
                src_x: 0,
                src_y: 0,
                src_w,
                src_h,
                dst_x: 0,
                dst_y: 0,
                dst_w: out_w,
                dst_h: out_h,
            };
        };

        let (out_w, out_h) = if ar_num < ar_den {
            // Portrait (e.g. 9:16): keep short side = base_h (capped so long side <= 2560)
            let w = base_h.min(1440) & !1;
            let h = even((w as f64) * (ar_den as f64) / (ar_num as f64)).min(2560) & !1;
            (w.max(2), h.max(2))
        } else {
            let h = base_h.max(2) & !1;
            let w = even((h as f64) * (ar_num as f64) / (ar_den as f64)).min(3840) & !1;
            (w.max(2), h.max(2))
        };

        match fit_kind {
            "crop" => {
                let src_ar = (src_w as f64) / (src_h.max(1) as f64);
                let out_ar = (out_w as f64) / (out_h.max(1) as f64);
                let (cx, cy, cw, ch) = if src_ar > out_ar {
                    let cw = even((src_h as f64) * out_ar).min(src_w);
                    (((src_w - cw) / 2) & !1, 0, cw, src_h)
                } else {
                    let ch = even((src_w as f64) / out_ar).min(src_h);
                    (0, ((src_h - ch) / 2) & !1, src_w, ch)
                };
                Self {
                    out_w,
                    out_h,
                    src_x: cx,
                    src_y: cy,
                    src_w: cw.max(2),
                    src_h: ch.max(2),
                    dst_x: 0,
                    dst_y: 0,
                    dst_w: out_w,
                    dst_h: out_h,
                }
            }
            "fit" => {
                let scale = ((out_w as f64) / (src_w.max(1) as f64))
                    .min((out_h as f64) / (src_h.max(1) as f64));
                let dw = even((src_w as f64) * scale).min(out_w);
                let dh = even((src_h as f64) * scale).min(out_h);
                let dx = ((out_w - dw) / 2) & !1;
                let dy = ((out_h - dh) / 2) & !1;
                Self {
                    out_w,
                    out_h,
                    src_x: 0,
                    src_y: 0,
                    src_w,
                    src_h,
                    dst_x: dx,
                    dst_y: dy,
                    dst_w: dw.max(2),
                    dst_h: dh.max(2),
                }
            }
            _ => Self {
                // "stretch"
                out_w,
                out_h,
                src_x: 0,
                src_y: 0,
                src_w,
                src_h,
                dst_x: 0,
                dst_y: 0,
                dst_w: out_w,
                dst_h: out_h,
            },
        }
    }

    /// Recompute source/destination rects for a new dynamic capture resolution `(src_w, src_h)`
    /// while keeping the encoder's output resolution `(out_w, out_h)` fixed so replay segments
    /// stay stream-compatible across mid-clip resolution switches.
    pub fn for_fixed_output(
        src_w: u32,
        src_h: u32,
        out_w: u32,
        out_h: u32,
        framing: &str,
    ) -> Self {
        let src_w = src_w.max(2);
        let src_h = src_h.max(2);
        let out_w = (out_w.max(2)) & !1;
        let out_h = (out_h.max(2)) & !1;
        let even = |v: f64| -> u32 { ((v.round() as u32).max(2)) & !1 };

        let fit_kind = match framing.trim() {
            "16:9_crop" | "9:16_crop" | "4:3_crop" | "1:1_crop" | "21:9_crop" => "crop",
            "16:9_fit" | "9:16_fit" => "fit",
            _ => "stretch",
        };

        match fit_kind {
            "crop" => {
                let src_ar = (src_w as f64) / (src_h as f64);
                let out_ar = (out_w as f64) / (out_h as f64);
                let (cx, cy, cw, ch) = if src_ar > out_ar {
                    let cw = even((src_h as f64) * out_ar).min(src_w);
                    (((src_w - cw) / 2) & !1, 0, cw, src_h)
                } else {
                    let ch = even((src_w as f64) / out_ar).min(src_h);
                    (0, ((src_h - ch) / 2) & !1, src_w, ch)
                };
                Self {
                    out_w,
                    out_h,
                    src_x: cx,
                    src_y: cy,
                    src_w: cw.max(2),
                    src_h: ch.max(2),
                    dst_x: 0,
                    dst_y: 0,
                    dst_w: out_w,
                    dst_h: out_h,
                }
            }
            "fit" => {
                let scale = ((out_w as f64) / (src_w as f64)).min((out_h as f64) / (src_h as f64));
                let dw = even((src_w as f64) * scale).min(out_w);
                let dh = even((src_h as f64) * scale).min(out_h);
                let dx = ((out_w - dw) / 2) & !1;
                let dy = ((out_h - dh) / 2) & !1;
                Self {
                    out_w,
                    out_h,
                    src_x: 0,
                    src_y: 0,
                    src_w,
                    src_h,
                    dst_x: dx,
                    dst_y: dy,
                    dst_w: dw.max(2),
                    dst_h: dh.max(2),
                }
            }
            _ => Self {
                out_w,
                out_h,
                src_x: 0,
                src_y: 0,
                src_w,
                src_h,
                dst_x: 0,
                dst_y: 0,
                dst_w: out_w,
                dst_h: out_h,
            },
        }
    }

    pub fn is_identity_crop_and_fit(&self, cap_w: u32, cap_h: u32) -> bool {
        self.src_x == 0
            && self.src_y == 0
            && self.src_w == cap_w
            && self.src_h == cap_h
            && self.dst_x == 0
            && self.dst_y == 0
            && self.dst_w == self.out_w
            && self.dst_h == self.out_h
    }
}

/// CPU fallback converter with arbitrary crop/stretch/letterbox framing -> NV12 BT.709.
pub fn bgra_to_nv12_bt709_framed(
    src: &[u8],
    src_stride: usize,
    layout: &FrameLayout,
    dst: &mut [u8],
) {
    let out_w = layout.out_w as usize;
    let out_h = layout.out_h as usize;
    let (y_plane, uv_plane) = dst.split_at_mut(out_w * out_h);
    // Fill letterbox bars with BT.709 studio black (Y=16, U=128, V=128)
    y_plane.fill(16);
    uv_plane.fill(128);

    let dx0 = layout.dst_x as usize;
    let dy0 = layout.dst_y as usize;
    let dw = (layout.dst_w as usize).min(out_w.saturating_sub(dx0)) & !1;
    let dh = (layout.dst_h as usize).min(out_h.saturating_sub(dy0)) & !1;
    if dw == 0 || dh == 0 {
        return;
    }

    let sx0 = layout.src_x as usize;
    let sy0 = layout.src_y as usize;
    let sw = layout.src_w as usize;
    let sh = layout.src_h as usize;

    #[inline(always)]
    fn sample_bgra_bilinear(
        src: &[u8],
        src_stride: usize,
        sx0: usize,
        sy0: usize,
        sw: usize,
        sh: usize,
        fx_256: usize,
        fy_256: usize,
    ) -> (i32, i32, i32) {
        let x0 = (fx_256 >> 8).min(sw.saturating_sub(1));
        let y0 = (fy_256 >> 8).min(sh.saturating_sub(1));
        let x1 = (x0 + 1).min(sw.saturating_sub(1));
        let y1 = (y0 + 1).min(sh.saturating_sub(1));
        let wx = (fx_256 & 0xFF) as i32;
        let wy = (fy_256 & 0xFF) as i32;
        let iwx = 256 - wx;
        let iwy = 256 - wy;

        let r0 = (sy0 + y0) * src_stride;
        let r1 = (sy0 + y1) * src_stride;
        let c0 = (sx0 + x0) * 4;
        let c1 = (sx0 + x1) * 4;

        let w00 = iwx * iwy;
        let w01 = wx * iwy;
        let w10 = iwx * wy;
        let w11 = wx * wy;

        let b = (src[r0 + c0] as i32 * w00
            + src[r0 + c1] as i32 * w01
            + src[r1 + c0] as i32 * w10
            + src[r1 + c1] as i32 * w11
            + 32768)
            >> 16;
        let g = (src[r0 + c0 + 1] as i32 * w00
            + src[r0 + c1 + 1] as i32 * w01
            + src[r1 + c0 + 1] as i32 * w10
            + src[r1 + c1 + 1] as i32 * w11
            + 32768)
            >> 16;
        let r = (src[r0 + c0 + 2] as i32 * w00
            + src[r0 + c1 + 2] as i32 * w01
            + src[r1 + c0 + 2] as i32 * w10
            + src[r1 + c1 + 2] as i32 * w11
            + 32768)
            >> 16;
        (b, g, r)
    }

    let step_x_256 = (sw << 8) / dw;
    let step_y_256 = (sh << 8) / dh;

    for pair in 0..(dh / 2) {
        let out_y0 = dy0 + pair * 2;
        let fy0 = (pair * 2) * step_y_256;
        let fy1 = (pair * 2 + 1) * step_y_256;
        let (y_row0, y_row1) = y_plane[out_y0 * out_w..(out_y0 + 2) * out_w].split_at_mut(out_w);
        let uv_row = &mut uv_plane[(out_y0 / 2) * out_w..(out_y0 / 2 + 1) * out_w];

        for x_off in (0..dw).step_by(2) {
            let ox = dx0 + x_off;
            let fx0 = x_off * step_x_256;
            let fx1 = (x_off + 1) * step_x_256;

            let (b00, g00, r00) = sample_bgra_bilinear(src, src_stride, sx0, sy0, sw, sh, fx0, fy0);
            let (b01, g01, r01) = sample_bgra_bilinear(src, src_stride, sx0, sy0, sw, sh, fx1, fy0);
            let (b10, g10, r10) = sample_bgra_bilinear(src, src_stride, sx0, sy0, sw, sh, fx0, fy1);
            let (b11, g11, r11) = sample_bgra_bilinear(src, src_stride, sx0, sy0, sw, sh, fx1, fy1);

            y_row0[ox] = y_of(r00, g00, b00);
            y_row0[ox + 1] = y_of(r01, g01, b01);
            y_row1[ox] = y_of(r10, g10, b10);
            y_row1[ox + 1] = y_of(r11, g11, b11);

            let r = r00 + r01 + r10 + r11;
            let g = g00 + g01 + g10 + g11;
            let b = b00 + b01 + b10 + b11;
            let u = ((UR * r + UG * g + UB * b + (1 << 17)) >> 18) + 128;
            let v = ((VR * r + VG * g + VB * b + (1 << 17)) >> 18) + 128;
            uv_row[ox] = u.clamp(16, 240) as u8;
            uv_row[ox + 1] = v.clamp(16, 240) as u8;
        }
    }
}

impl GpuNv12Converter {
    fn build_pipeline(
        video_device: &ID3D11VideoDevice,
        video_ctx: &ID3D11VideoContext1,
        shared: &[ID3D11Texture2D; 2],
        in_w: u32,
        in_h: u32,
        layout: &FrameLayout,
        fps: u32,
    ) -> windows::core::Result<(
        ID3D11VideoProcessorEnumerator,
        ID3D11VideoProcessor,
        [ID3D11VideoProcessorInputView; 2],
    )> {
        let out_w = layout.out_w;
        let out_h = layout.out_h;
        unsafe {
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
                InputWidth: in_w.max(2),
                InputHeight: in_h.max(2),
                OutputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
                OutputWidth: out_w,
                OutputHeight: out_h,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
            };
            let enumerator = video_device.CreateVideoProcessorEnumerator(&desc)?;
            let processor = video_device.CreateVideoProcessor(&enumerator, 0)?;

            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
                },
            };
            let make_in_view = |tex: &ID3D11Texture2D| -> windows::core::Result<ID3D11VideoProcessorInputView> {
                let mut view = None;
                video_device.CreateVideoProcessorInputView(
                    tex,
                    &enumerator,
                    &in_desc,
                    Some(&mut view),
                )?;
                view.ok_or_else(|| windows::core::Error::from(E_FAIL))
            };
            let input_views = [make_in_view(&shared[0])?, make_in_view(&shared[1])?];

            // Explicit colour spaces: full-range RGB in, BT.709 studio-range YCbCr out.
            video_ctx.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            video_ctx.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            video_ctx.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            // No driver "enhancements" (auto contrast / colour / edge sharpening / denoise)
            // that would distort colours or add pixelation/ringing around glowing UI edges.
            video_ctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            video_ctx.VideoProcessorSetStreamFilter(
                &processor,
                0,
                D3D11_VIDEO_PROCESSOR_FILTER_EDGE_ENHANCEMENT,
                false,
                0,
            );
            video_ctx.VideoProcessorSetStreamFilter(
                &processor,
                0,
                D3D11_VIDEO_PROCESSOR_FILTER_NOISE_REDUCTION,
                false,
                0,
            );

            let bg = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA {
                        R: 0.0,
                        G: 0.0,
                        B: 0.0,
                        A: 1.0,
                    },
                },
            };
            video_ctx.VideoProcessorSetOutputBackgroundColor(&processor, false, &bg);

            let src_rect = RECT {
                left: layout.src_x as i32,
                top: layout.src_y as i32,
                right: (layout.src_x + layout.src_w).min(in_w) as i32,
                bottom: (layout.src_y + layout.src_h).min(in_h) as i32,
            };
            let dst_rect = RECT {
                left: layout.dst_x as i32,
                top: layout.dst_y as i32,
                right: (layout.dst_x + layout.dst_w).min(out_w) as i32,
                bottom: (layout.dst_y + layout.dst_h).min(out_h) as i32,
            };
            let target_rect = RECT {
                left: 0,
                top: 0,
                right: out_w as i32,
                bottom: out_h as i32,
            };
            video_ctx.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&src_rect));
            video_ctx.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dst_rect));
            video_ctx.VideoProcessorSetOutputTargetRect(&processor, true, Some(&target_rect));

            Ok((enumerator, processor, input_views))
        }
    }

    pub fn new(
        gpu: &GpuContext,
        layout: &FrameLayout,
        fps: u32,
        framing: &str,
    ) -> windows::core::Result<Self> {
        let out_w = layout.out_w;
        let out_h = layout.out_h;
        let (shared, _keyed, _latest_idx, in_w, in_h, in_gen) = gpu.snapshot_shared();
        let video_device: ID3D11VideoDevice = gpu.device.cast()?;
        let video_ctx: ID3D11VideoContext1 = gpu.context.cast()?;
        let (enumerator, processor, input_views) =
            Self::build_pipeline(&video_device, &video_ctx, &shared, in_w, in_h, layout, fps)?;

        Ok(Self {
            video_ctx,
            processor,
            input_views,
            video_device,
            enumerator,
            pool: Vec::new(),
            last: None,
            in_gen,
            fps,
            framing: framing.to_string(),
            out_w,
            out_h,
        })
    }

    pub fn invalidate(&mut self) {
        self.in_gen = 0;
    }

    pub fn last_texture(&self) -> Option<ID3D11Texture2D> {
        self.last.clone()
    }

    fn sync_input_if_resized(
        &mut self,
        shared: &[ID3D11Texture2D; 2],
        in_w: u32,
        in_h: u32,
        in_gen: u64,
    ) -> windows::core::Result<bool> {
        if self.in_gen == in_gen {
            return Ok(false);
        }
        let layout =
            FrameLayout::for_fixed_output(in_w, in_h, self.out_w, self.out_h, &self.framing);
        let (enumerator, processor, input_views) = Self::build_pipeline(
            &self.video_device,
            &self.video_ctx,
            shared,
            in_w,
            in_h,
            &layout,
            self.fps,
        )?;
        self.enumerator = enumerator;
        self.processor = processor;
        self.input_views = input_views;
        // Output views must belong to the active enumerator; clear pool so fresh NV12 targets
        // are allocated lazily on demand while keeping `self.last` intact until new blit succeeds.
        self.pool.clear();
        self.in_gen = in_gen;
        Ok(true)
    }

    pub fn frame_bytes(&self) -> u32 {
        self.out_w * self.out_h * 3 / 2
    }

    fn make_target(
        &self,
        gpu: &GpuContext,
    ) -> windows::core::Result<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)> {
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: self.out_w,
                Height: self.out_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            gpu.device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex = tex.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut view = None;
            self.video_device.CreateVideoProcessorOutputView(
                &tex,
                &self.enumerator,
                &out_desc,
                Some(&mut view),
            )?;
            let view = view.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            Ok((tex, view))
        }
    }

    /// Returns the NV12 texture for the current tick. Only runs the GPU colour-convert/scale
    /// blit when `new_frame` is true, when the capture resolution changed, or on the first frame.
    pub fn convert_cached(
        &mut self,
        gpu: &GpuContext,
        new_frame: bool,
    ) -> windows::core::Result<ID3D11Texture2D> {
        let (shared, keyed, latest_idx, cur_w, cur_h, cur_gen) = gpu.snapshot_shared();
        let resized = self.sync_input_if_resized(&shared, cur_w, cur_h, cur_gen)?;
        if !new_frame && !resized {
            if let Some(prev) = self.last.as_ref() {
                return Ok(prev.clone());
            }
        }
        // Release our hold on the previous frame so its pool slot can be recycled.
        self.last = None;
        let tex = self.convert_with_keyed(gpu, &keyed[latest_idx], latest_idx)?;
        self.last = Some(tex.clone());
        Ok(tex)
    }

    /// Converts the active shared capture slot into a fresh (unused) NV12 texture.
    fn convert_with_keyed(
        &mut self,
        gpu: &GpuContext,
        keyed: &windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex,
        slot_idx: usize,
    ) -> windows::core::Result<ID3D11Texture2D> {
        let idx = match self.pool.iter().position(|(t, _)| com_is_unshared(t)) {
            Some(i) => i,
            None => {
                let target = self.make_target(gpu)?;
                if self.pool.len() < 24 {
                    self.pool.push(target);
                    self.pool.len() - 1
                } else {
                    // Pool exhausted (encoder holding many frames): use a one-off target.
                    return self.blt(gpu, keyed, slot_idx, &target.1).map(|_| target.0);
                }
            }
        };
        let (tex, view) = (self.pool[idx].0.clone(), self.pool[idx].1.clone());
        self.blt(gpu, keyed, slot_idx, &view)?;
        Ok(tex)
    }

    fn blt(
        &self,
        gpu: &GpuContext,
        keyed: &windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex,
        slot_idx: usize,
        view: &ID3D11VideoProcessorOutputView,
    ) -> windows::core::Result<()> {
        unsafe {
            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(Some(self.input_views[slot_idx & 1].clone())),
                ..Default::default()
            };
            let mut streams = [stream];
            let res = if keyed.AcquireSync(0, 100).is_ok() {
                let r = self.video_ctx.VideoProcessorBlt(&self.processor, view, 0, &streams);
                let _ = keyed.ReleaseSync(0);
                // Submit the keyed-mutex release immediately so the separate WGC D3D11 device
                // never stalls or times out waiting on AcquireSync(0, 20).
                gpu.context.Flush();
                r
            } else {
                Ok(())
            };
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            res
        }
    }
}

fn com_is_unshared<T: Interface>(o: &T) -> bool {
    unsafe {
        let raw = o.as_raw();
        let vt = *(raw as *const *const windows::core::IUnknown_Vtbl);
        let n = ((*vt).AddRef)(raw);
        ((*vt).Release)(raw);
        n == 2 // pool reference + our probe
    }
}

#[cfg(test)]
mod tests {
    use super::{bgra_to_nv12_bt709_framed, FrameLayout};

    #[test]
    fn fixed_output_stretch_scales_4_3_into_16_9() {
        let l = FrameLayout::for_fixed_output(1280, 960, 2560, 1440, "16:9_stretch");
        assert_eq!((l.out_w, l.out_h), (2560, 1440));
        assert_eq!((l.src_x, l.src_y, l.src_w, l.src_h), (0, 0, 1280, 960));
        assert_eq!((l.dst_x, l.dst_y, l.dst_w, l.dst_h), (0, 0, 2560, 1440));
    }

    #[test]
    fn fixed_output_fit_pillarboxes_4_3_into_16_9() {
        let l = FrameLayout::for_fixed_output(1280, 960, 1920, 1080, "16:9_fit");
        assert_eq!((l.out_w, l.out_h), (1920, 1080));
        assert_eq!((l.dst_w, l.dst_h), (1440, 1080));
        assert_eq!((l.dst_x, l.dst_y), (240, 0));
    }

    #[test]
    fn fixed_output_crop_centers_4_3_into_16_9() {
        let l = FrameLayout::for_fixed_output(1280, 960, 1920, 1080, "16:9_crop");
        assert_eq!((l.out_w, l.out_h), (1920, 1080));
        assert_eq!(l.src_w, 1280);
        assert_eq!(l.src_h, 720);
        assert_eq!(l.src_y, 120);
    }

    #[test]
    fn cpu_framed_converter_handles_shrunk_and_grown_resolutions() {
        for (sw, sh) in [(160u32, 120u32), (640, 360), (320, 240)] {
            let src = vec![128u8; (sw as usize) * (sh as usize) * 4];
            let mut dst = vec![0u8; 320 * 180 * 3 / 2];
            let l = FrameLayout::for_fixed_output(sw, sh, 320, 180, "original");
            bgra_to_nv12_bt709_framed(&src, (sw as usize) * 4, &l, &mut dst);
            assert!(dst[0] > 0);
        }
    }
}
