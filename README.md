# Moment

A fast, lightweight, privacy-focused desktop app for Windows built for instant replay clipping, screen recording, screenshots, color picking, and built-in video/image editing — with zero accounts, zero ads, and 100% local storage.

## Moment vs. Medal (Typical Performance)

| Metric | Moment | Medal |
| :--- | :--- | :--- |
| **Installer Size** | **~3–4 MB** (native Rust + Tauri v2) | ~150–250+ MB (Electron) |
| **Background RAM (Tray / Clipping)** | **~35–90 MB** (full UI unloaded in tray) | ~350–800 MB |
| **Open UI RAM** | **~120–200 MB** (viewport image unloading) | ~500 MB–1.2 GB+ |
| **CPU Usage While Clipping (1080p60)** | **~0.5–2%** (zero-copy D3D11 → GPU MFT) | ~3–8% |
| **Startup Time** | **< 1s** | ~4–10s |
| **Plain Clip Trim Speed** | **< 0.5s** (lossless stream copy) | ~5–20s |
| **Account, Ads & Cloud Feed** | **None** (100% local, privacy-first) | Required / built-in |

> *Typical averages on Windows 10/11 at 1080p60 with hardware GPU encoding. Actual numbers vary with resolution, FPS (up to 144 FPS), replay buffer length, and GPU driver.*

## Features

### Capture & Audio
- **Instant Replay & Full Recording** — Hardware-accelerated **H.264**, **H.265 (HEVC)**, and **AV1** encoding up to **144 FPS** via Windows Graphics Capture & Media Foundation with zero-copy GPU conversion, automatic recovery on mid-clip display resolution changes, and CPU software fallback.
- **PC-Spec Recommendations** — Detects your GPU, VRAM, monitor resolution/refresh rate, CPU threads, and RAM to recommend tailored encoder, resolution, FPS, bitrate, buffer length, and audio settings (with one-click apply).
- **Separated Multi-Track Audio** — Record Desktop Audio, Game Audio, Microphone, specific input devices, and individual running apps as separated WASAPI loopback tracks. Automatically omits silent/inactive app tracks, keeps a combined mix track for instant playback in Discord/browsers, and tags tracks cleanly for NLEs like DaVinci Resolve.
- **Flexible Capture Controls** — Configurable replay buffers (`10s`–`5m`), quality presets from Compact to Near-Lossless plus custom bitrate (`5`–`150 Mbps`), aspect framing (`Original`, `16:9`, `9:16`, `4:3`, `1:1`, `21:9`), and multi-GPU / multi-monitor selection.

### Built-in Docked Editors
- **Video Editor** — Docked NLE workspace with resizable panels, instant 2-stage timeline loading, lossless stream-copy trimming, cached audio waveforms, per-track volume/mute/solo, in-game timeline **Bookmarks**, speed control (`0.25×`–`4×`), fade in/out, text captions, motion blur, aspect reframing, loop playback, and Undo/Redo.
- **One-Click Discord Export & Clipboard Copy** — Compress any clip to fit **10 MB / 25 MB / 50 MB** (auto bitrate + GPU encoding), export loopable **GIFs**, or copy video files directly to your clipboard to paste with `Ctrl+V`.
- **Freeze-Frame Screenshots, Color Picker & Image Editor** — Zero-disk-I/O in-memory multi-monitor capture, customizable selection styles, PNG/JPEG presets, magnifying pixel **Color Picker** with 10 copy formats (HEX, RGB, RGBA, HSL, HSV, CMYK, Decimal, etc.), and a docked **Image Editor** (pen, highlighter, arrows, shapes, system font text, pixelate/blur censor, step badges, crop, resize, zoom & pan, Undo/Redo).

### Library & Customization
- **Game Detection & Library Organization** — Automatic game detection with icons and filter pills, optional organize-clips-by-game subfolders, Favorites, custom drag-and-drop folders, marquee multi-select, batch Recycle Bin or permanent deletion, and keyboard navigation.
- **Storage Sense & Custom Naming** — Independent storage caps for Clips and Screenshots, customizable filename templates (`{game}`, `{date}`, `{time}`, `{random_id}`, and more), and one-click folder migration when changing storage locations.
- **Modern UI & Themes** — Monochrome default interface with a collapsible sidebar, live titlebar capture status, floating overlay Settings window (`Ctrl+,`), **27 built-in dark & light themes** plus **Match Desktop** (live wallpaper color extraction), Reduced Motion mode, and UI zoom (`Ctrl+` / `Ctrl-` / `Ctrl+0`).
- **Notifications, Sounds & Updates** — Game-safe overlay notifications with per-event filters and custom duration, built-in and custom clip sound effects, optional anonymous error-only telemetry (opt-out), and built-in GitHub release update checks.

## Default Shortcuts

All global capture shortcuts can be customized in **Settings → Keybinds**.

| Shortcut | Action |
| :--- | :--- |
| `F9` | Save instant replay clip |
| `F10` | Start / stop full recording |
| `F8` | Drop timeline bookmark while clipping/recording |
| `F11` | Capture freeze-frame screenshot |
| `Alt+F12` | Open screen color picker |
| `Ctrl+,` | Open / close Settings window |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom UI in / out / reset |

## Tech Stack

- **Backend**: Rust, Tauri v2, Windows Graphics Capture (WGC), Direct3D 11, Windows Media Foundation, WASAPI loopback audio, FFmpeg (auto-downloaded on first launch or configurable custom path)
- **Frontend**: React 19, TypeScript, Vite

## Building from Source

### Prerequisites
- [Node.js](https://nodejs.org/) (v18+)
- [Rust](https://rustup.rs/) (stable toolchain)
- Windows 10/11 with the Microsoft Edge WebView2 runtime

### Development
```bash
npm install
npm run tauri dev
```

### Frontend Check & Production Build
```bash
npm run build
```

### Release Installer Build
```bash
npm install
npm run tauri build
```
