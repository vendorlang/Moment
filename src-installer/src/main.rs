#![windows_subsystem = "windows"]

use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::json;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Environment, ICoreWebView2Settings,
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    WebMessageReceivedEventHandler,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, HTCAPTION, IDC_ARROW, LoadCursorW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SPI_GETWORKAREA, SW_MINIMIZE, SW_SHOW, SendMessageW,
    ShowWindow, SystemParametersInfoW, TranslateMessage, WM_APP, WM_DESTROY, WM_NCLBUTTONDOWN,
    WM_SIZE, WNDCLASSW, WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};
use windows_core::{HSTRING, PCWSTR, PWSTR, w};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const WM_APP_POST_WEB_MSG: u32 = WM_APP + 1;
const WM_APP_CLOSE_WIN: u32 = WM_APP + 2;

const APP_VERSION: &str = env!("MOMENT_VERSION");
const HAS_PAYLOAD: &str = env!("MOMENT_HAS_PAYLOAD");
const PAYLOAD_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/moment.exe.gz"));
const ICON_DATA_URI: &str = include_str!(concat!(env!("OUT_DIR"), "/icon_data_uri.txt"));
const UI_HTML: &str = include_str!("ui.html");

const UNINSTALL_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Moment";
const RUN_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

static OUTBOUND_QUEUE: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static MAIN_HWND_RAW: OnceLock<isize> = OnceLock::new();
static IS_UNINSTALL_MODE: OnceLock<bool> = OnceLock::new();

thread_local! {
    static WEBVIEW: RefCell<Option<ICoreWebView2>> = const { RefCell::new(None) };
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

fn queue_web_msg(payload: serde_json::Value) {
    let q = OUTBOUND_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut g) = q.lock() {
        g.push_back(payload.to_string());
    }
    if let Some(&raw) = MAIN_HWND_RAW.get() {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_APP_POST_WEB_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

fn flush_web_msgs() {
    let msgs: Vec<String> = {
        let q = OUTBOUND_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
        let Ok(mut g) = q.lock() else {
            return;
        };
        g.drain(..).collect()
    };
    WEBVIEW.with(|cell| {
        if let Some(wv) = cell.borrow().as_ref() {
            for msg in msgs {
                let h = HSTRING::from(msg);
                unsafe {
                    let _ = wv.PostWebMessageAsJson(PCWSTR(h.as_ptr()));
                }
            }
        }
    });
}

fn sanitize_dir_path(raw: &str) -> Option<PathBuf> {
    let cleaned = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '\0')
        .trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(PathBuf::from(cleaned))
    }
}

fn default_install_dir() -> PathBuf {
    if let Some(existing) = read_reg_sz(UNINSTALL_REG_SUBKEY, "InstallLocation") {
        if let Some(p) = sanitize_dir_path(&existing) {
            return p;
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
        .join("Moment")
}

fn app_data_bin_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
        .join("Moment")
        .join("bin")
}

fn silent_ps(script: &str) -> Command {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn read_reg_sz(subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(name);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey)
            .is_err()
        {
            return None;
        }
        let mut buf = vec![0u8; 1024];
        let mut len = buf.len() as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || len < 2 {
            return None;
        }
        let u16s: Vec<u16> = buf[..len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        Some(String::from_utf16_lossy(&u16s))
    }
}

fn write_reg_sz(subkey: &str, name: &str, value: &str) -> Result<(), String> {
    unsafe {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(name);
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            None,
            Default::default(),
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Registry open failed: {e}"))?;
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let res = RegSetValueExW(hkey, PCWSTR(val.as_ptr()), Some(0), REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
        res.ok().map_err(|e| format!("Registry write failed: {e}"))
    }
}

fn write_reg_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
    unsafe {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(name);
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            None,
            Default::default(),
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Registry open failed: {e}"))?;
        let bytes = value.to_le_bytes();
        let res = RegSetValueExW(hkey, PCWSTR(val.as_ptr()), Some(0), REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(hkey);
        res.ok().map_err(|e| format!("Registry write failed: {e}"))
    }
}

fn delete_reg_value(subkey: &str, name: &str) {
    unsafe {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(name);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_WRITE, &mut hkey)
            .is_ok()
        {
            let _ = RegDeleteValueW(hkey, PCWSTR(val.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn delete_reg_tree(subkey: &str) {
    unsafe {
        let sub = HSTRING::from(subkey);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));
    }
}

fn stop_running_moment() {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/IM", "moment.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.output();
    thread::sleep(Duration::from_millis(350));
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let lnk = lnk_path.to_string_lossy().replace('\'', "''");
    let exe = target_exe.to_string_lossy().replace('\'', "''");
    let dir = target_exe
        .parent()
        .map(|p| p.to_string_lossy().replace('\'', "''"))
        .unwrap_or_default();
    let script = format!(
        r#"$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{lnk}'); $s.TargetPath = '{exe}'; $s.WorkingDirectory = '{dir}'; $s.IconLocation = '{exe},0'; $s.Description = 'Moment — Lightweight Game Clipping & Instant Replay'; $s.Save()"#
    );
    let out = silent_ps(&script)
        .output()
        .map_err(|e| format!("Failed to create shortcut: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Shortcut error: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn start_menu_shortcut_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| {
        d.join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Moment.lnk")
    })
}

fn desktop_shortcut_path() -> Option<PathBuf> {
    dirs::desktop_dir().map(|d| d.join("Moment.lnk"))
}

fn download_private_ffmpeg<F>(mut on_progress: F) -> Result<(), String>
where
    F: FnMut(u8, &str),
{
    let bin_dir = app_data_bin_dir();
    fs::create_dir_all(&bin_dir).map_err(|e| format!("Failed to create bin folder: {e}"))?;
    if bin_dir.join("ffmpeg.exe").is_file() && bin_dir.join("ffprobe.exe").is_file() {
        on_progress(100, "Private FFmpeg engine already installed");
        return Ok(());
    }

    let bin_dir_str = bin_dir.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Net.Http
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$dest = '{bin_dir_str}'
$work = Join-Path $dest '_tmp_dl'
$zip = Join-Path $work 'ffmpeg.zip'
$extract = Join-Path $work 'extract'
if (Test-Path $work) {{ Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }}
New-Item -ItemType Directory -Path $extract -Force | Out-Null

$handler = New-Object System.Net.Http.HttpClientHandler
$handler.AllowAutoRedirect = $true
$client = New-Object System.Net.Http.HttpClient($handler)
$client.Timeout = [TimeSpan]::FromMinutes(15)
$resp = $client.GetAsync('https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip', [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).Result
$resp.EnsureSuccessStatusCode() | Out-Null
$total = $resp.Content.Headers.ContentLength
$inStream = $resp.Content.ReadAsStreamAsync().Result
$outStream = [System.IO.File]::Create($zip)
$buf = New-Object byte[] 131072
$readTotal = [long]0
$lastPct = -1
try {{
    while (($n = $inStream.Read($buf, 0, $buf.Length)) -gt 0) {{
        $outStream.Write($buf, 0, $n)
        $readTotal += $n
        if ($total -and $total -gt 0) {{
            $pct = [int][Math]::Floor(($readTotal * 100.0) / $total)
            if ($pct -ne $lastPct) {{
                $lastPct = $pct
                $mb = [Math]::Round($readTotal / 1MB, 1)
                $totMb = [Math]::Round($total / 1MB, 1)
                [Console]::Out.WriteLine("PROGRESS|$pct|Downloading FFmpeg: $mb / $totMb MB")
                [Console]::Out.Flush()
            }}
        }}
    }}
}} finally {{
    $outStream.Dispose()
    $inStream.Dispose()
    $resp.Dispose()
    $client.Dispose()
}}

[Console]::Out.WriteLine("PROGRESS|96|Verifying SHA-256 checksum & extracting...")
[Console]::Out.Flush()
try {{
    $shaClient = New-Object System.Net.Http.HttpClient
    $shaClient.Timeout = [TimeSpan]::FromSeconds(20)
    $expectedHash = ($shaClient.GetStringAsync('https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256').Result).Trim().Split()[0].ToLowerInvariant()
    $shaClient.Dispose()
    if ($expectedHash -match '^[0-9a-f]{{64}}$') {{
        $actualHash = (Get-FileHash -Path $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {{
            throw "FFmpeg SHA-256 mismatch (expected $expectedHash, got $actualHash)."
        }}
    }}
}} catch {{
    if ($_.Exception.Message -like '*mismatch*') {{ throw }}
}}
Expand-Archive -Path $zip -DestinationPath $extract -Force
$ff = Get-ChildItem -Path $extract -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1
$fp = Get-ChildItem -Path $extract -Recurse -Filter 'ffprobe.exe' | Select-Object -First 1
if (-not $ff -or -not $fp) {{ throw 'Could not find ffmpeg.exe or ffprobe.exe in downloaded archive.' }}
Copy-Item $ff.FullName (Join-Path $dest 'ffmpeg.exe') -Force
Copy-Item $fp.FullName (Join-Path $dest 'ffprobe.exe') -Force
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
[Console]::Out.WriteLine("PROGRESS|100|Private FFmpeg engine installed")
"#
    );

    let mut child = silent_ps(&ps_script)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start FFmpeg download: {e}"))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(rest) = line.trim().strip_prefix("PROGRESS|") {
                let mut parts = rest.splitn(2, '|');
                let pct = parts.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
                let detail = parts.next().unwrap_or("Downloading FFmpeg...");
                on_progress(pct, detail);
            }
        }
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("FFmpeg download error: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("FFmpeg download failed: {}", err.trim()));
    }
    Ok(())
}

fn perform_install(
    install_dir: &Path,
    install_ffmpeg: bool,
    desktop_shortcut: bool,
    start_with_windows: bool,
    silent: bool,
) -> Result<PathBuf, String> {
    if HAS_PAYLOAD != "1" {
        return Err("Installer was compiled without an embedded moment.exe payload.".into());
    }

    let emit = |step: i32, percent: u8, stage: &str, detail: &str| {
        if !silent {
            queue_web_msg(json!({
                "type": "progress",
                "step": step,
                "percent": percent,
                "stage": stage,
                "detail": detail,
            }));
        }
    };

    // Step 0: Prepare directory & stop running Moment
    emit(0, 6, "Preparing...", "Stopping any running Moment instances...");
    stop_running_moment();
    fs::create_dir_all(install_dir)
        .map_err(|e| format!("Cannot create install folder {}: {e}", install_dir.display()))?;

    // Step 1: Extract moment.exe + install uninstaller
    emit(1, 16, "Extracting Moment...", "Writing Moment application files...");
    let target_exe = install_dir.join("moment.exe");
    let tmp_exe = install_dir.join("moment.exe.new");
    {
        let mut decoder = GzDecoder::new(PAYLOAD_GZ);
        let mut out_file =
            File::create(&tmp_exe).map_err(|e| format!("Failed to create moment.exe: {e}"))?;
        let mut buf = [0u8; 131_072];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!("Failed to decompress Moment payload: {e}"))?;
            if n == 0 {
                break;
            }
            out_file
                .write_all(&buf[..n])
                .map_err(|e| format!("Failed to write moment.exe: {e}"))?;
        }
        out_file
            .flush()
            .map_err(|e| format!("Failed to flush moment.exe: {e}"))?;
    }
    // Retry rename briefly in case antivirus or Windows holds a handle right after taskkill
    let mut renamed = false;
    for _ in 0..10 {
        if fs::rename(&tmp_exe, &target_exe).is_ok() {
            renamed = true;
            break;
        }
        let _ = fs::remove_file(&target_exe);
        thread::sleep(Duration::from_millis(180));
    }
    if !renamed {
        let _ = fs::remove_file(&tmp_exe);
        return Err("Could not replace moment.exe — close Moment and try again.".into());
    }

    // Copy this installer binary as `uninstall.exe` so Windows Installed Apps and Moment's
    // Settings -> Uninstall launch our custom monochrome uninstaller (and support `/S`).
    let uninstall_exe = install_dir.join("uninstall.exe");
    if let Ok(self_exe) = std::env::current_exe() {
        if self_exe != uninstall_exe {
            let _ = fs::copy(&self_exe, &uninstall_exe);
        }
    }

    // Step 2: Dedicated private FFmpeg engine
    if install_ffmpeg {
        emit(
            2,
            26,
            "Installing FFmpeg engine...",
            "Connecting to download Moment's private FFmpeg build...",
        );
        download_private_ffmpeg(|ff_pct, detail| {
            // Map 0..100 -> 26..88%
            let overall = 26u8.saturating_add(((ff_pct as u16 * 62) / 100) as u8);
            emit(2, overall, "Installing FFmpeg engine...", detail);
        })?;
    } else {
        emit(2, 84, "Skipping FFmpeg...", "You can install FFmpeg anytime in Moment Setup.");
    }

    // Step 3: Shortcuts, startup, and Windows Uninstall registration
    emit(3, 92, "Finishing up...", "Creating shortcuts and registering Moment...");
    if let Some(sm) = start_menu_shortcut_path() {
        let _ = create_shortcut(&sm, &target_exe);
    }
    if desktop_shortcut {
        if let Some(desk) = desktop_shortcut_path() {
            let _ = create_shortcut(&desk, &target_exe);
        }
    }
    if !silent {
        if start_with_windows {
            let cmd_val = format!("\"{}\" --autostart", target_exe.display());
            let _ = write_reg_sz(RUN_REG_SUBKEY, "Moment", &cmd_val);
        } else {
            delete_reg_value(RUN_REG_SUBKEY, "Moment");
        }
    }

    let size_kb = (fs::metadata(&target_exe).map(|m| m.len()).unwrap_or(0)
        + fs::metadata(&uninstall_exe).map(|m| m.len()).unwrap_or(0))
        / 1024;
    let _ = write_reg_sz(UNINSTALL_REG_SUBKEY, "DisplayName", "Moment");
    let _ = write_reg_sz(UNINSTALL_REG_SUBKEY, "DisplayVersion", APP_VERSION);
    let _ = write_reg_sz(UNINSTALL_REG_SUBKEY, "Publisher", "Moment");
    let _ = write_reg_sz(
        UNINSTALL_REG_SUBKEY,
        "DisplayIcon",
        &target_exe.to_string_lossy(),
    );
    let _ = write_reg_sz(
        UNINSTALL_REG_SUBKEY,
        "InstallLocation",
        &install_dir.to_string_lossy(),
    );
    let _ = write_reg_sz(
        UNINSTALL_REG_SUBKEY,
        "UninstallString",
        &format!("\"{}\" --uninstall", uninstall_exe.display()),
    );
    let _ = write_reg_sz(
        UNINSTALL_REG_SUBKEY,
        "QuietUninstallString",
        &format!("\"{}\" --uninstall /S", uninstall_exe.display()),
    );
    let _ = write_reg_dword(UNINSTALL_REG_SUBKEY, "NoModify", 1);
    let _ = write_reg_dword(UNINSTALL_REG_SUBKEY, "NoRepair", 1);
    let _ = write_reg_dword(UNINSTALL_REG_SUBKEY, "EstimatedSize", size_kb.max(1024) as u32);

    emit(3, 100, "Complete", "Moment is ready to launch.");
    Ok(target_exe)
}

fn perform_uninstall(remove_data: bool) -> Result<(), String> {
    stop_running_moment();
    let install_dir = default_install_dir();

    delete_reg_value(RUN_REG_SUBKEY, "Moment");
    delete_reg_tree(UNINSTALL_REG_SUBKEY);
    if let Some(sm) = start_menu_shortcut_path() {
        let _ = fs::remove_file(sm);
    }
    if let Some(desk) = desktop_shortcut_path() {
        let _ = fs::remove_file(desk);
    }

    let _ = fs::remove_file(install_dir.join("moment.exe"));
    if remove_data {
        if let Some(local) = dirs::data_local_dir() {
            let app_data = local.join("Moment");
            let _ = fs::remove_dir_all(app_data.join("bin"));
            let _ = fs::remove_dir_all(app_data.join("updates"));
            let _ = fs::remove_file(app_data.join("config.json"));
            let _ = fs::remove_file(app_data.join("library.json"));
            let _ = fs::remove_file(app_data.join("profile.json"));
        }
        if let Some(roaming) = dirs::config_dir() {
            let _ = fs::remove_dir_all(roaming.join("Moment"));
        }
    }

    // Schedule clean self-deletion of uninstall.exe after this process exits
    if let Ok(self_exe) = std::env::current_exe() {
        let self_esc = self_exe.to_string_lossy().replace('\'', "''");
        let dir_esc = install_dir.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "Start-Sleep -Milliseconds 600; Remove-Item -Path '{self_esc}' -Force -ErrorAction SilentlyContinue; if (Test-Path '{dir_esc}') {{ if ((Get-ChildItem -Path '{dir_esc}' -Force | Measure-Object).Count -eq 0) {{ Remove-Item -Path '{dir_esc}' -Force -ErrorAction SilentlyContinue }} }}"
        );
        let _ = silent_ps(&ps).spawn();
    }
    Ok(())
}

fn pick_install_folder(current: &str) -> Option<String> {
    let escaped = current.replace('\'', "''");
    let script = format!(
        r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = 'Choose Moment Install Location'
$dlg.SelectedPath = '{escaped}'
$dlg.ShowNewFolderButton = $true
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{
    Write-Output $dlg.SelectedPath
}}
"#
    );
    let out = silent_ps(&script).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[derive(Deserialize)]
struct WebCmd {
    cmd: String,
    install_dir: Option<String>,
    install_ffmpeg: Option<bool>,
    desktop_shortcut: Option<bool>,
    start_with_windows: Option<bool>,
    remove_data: Option<bool>,
    exe_path: Option<String>,
}

fn handle_web_message(raw: &str, hwnd: HWND) {
    let Ok(msg) = serde_json::from_str::<WebCmd>(raw) else {
        return;
    };
    match msg.cmd.as_str() {
        "ready" => {
            let dir = default_install_dir();
            let already_installed = dir.join("moment.exe").is_file();
            let bin = app_data_bin_dir();
            let ffmpeg_installed =
                bin.join("ffmpeg.exe").is_file() && bin.join("ffprobe.exe").is_file();
            let mode = if *IS_UNINSTALL_MODE.get().unwrap_or(&false) {
                "uninstall"
            } else {
                "install"
            };
            queue_web_msg(json!({
                "type": "init",
                "mode": mode,
                "version": APP_VERSION,
                "install_dir": dir.to_string_lossy(),
                "already_installed": already_installed,
                "ffmpeg_installed": ffmpeg_installed,
                "icon_data_uri": ICON_DATA_URI,
            }));
        }
        "drag" => unsafe {
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
        },
        "minimize" => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        "close" => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        "browse" => {
            let cur = msg
                .install_dir
                .as_deref()
                .and_then(sanitize_dir_path)
                .unwrap_or_else(default_install_dir)
                .to_string_lossy()
                .to_string();
            thread::spawn(move || {
                if let Some(chosen) = pick_install_folder(&cur) {
                    if let Some(p) = sanitize_dir_path(&chosen) {
                        let final_dir = if p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| n.eq_ignore_ascii_case("Moment"))
                            .unwrap_or(false)
                        {
                            p
                        } else {
                            p.join("Moment")
                        };
                        queue_web_msg(json!({
                            "type": "install_dir",
                            "dir": final_dir.to_string_lossy(),
                        }));
                    }
                }
            });
        }
        "install" => {
            let dir = msg
                .install_dir
                .as_deref()
                .and_then(sanitize_dir_path)
                .unwrap_or_else(default_install_dir);
            let install_ff = msg.install_ffmpeg.unwrap_or(true);
            let desk = msg.desktop_shortcut.unwrap_or(true);
            let startup = msg.start_with_windows.unwrap_or(true);
            thread::spawn(move || match perform_install(&dir, install_ff, desk, startup, false) {
                Ok(exe) => {
                    queue_web_msg(json!({
                        "type": "done",
                        "mode": "install",
                        "exe_path": exe.to_string_lossy(),
                    }));
                }
                Err(e) => {
                    queue_web_msg(json!({
                        "type": "error",
                        "message": e,
                    }));
                }
            });
        }
        "uninstall" => {
            let remove_data = msg.remove_data.unwrap_or(false);
            thread::spawn(move || match perform_uninstall(remove_data) {
                Ok(()) => {
                    queue_web_msg(json!({
                        "type": "done",
                        "mode": "uninstall",
                    }));
                }
                Err(e) => {
                    queue_web_msg(json!({
                        "type": "error",
                        "message": e,
                    }));
                }
            });
        }
        "launch" => {
            let exe = msg
                .exe_path
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| default_install_dir().join("moment.exe"));
            if exe.is_file() {
                let _ = Command::new(&exe).spawn();
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_CLOSE_WIN, WPARAM(0), LPARAM(0));
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            CONTROLLER.with(|cell| {
                if let Some(ctrl) = cell.borrow().as_ref() {
                    let mut rc = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rc);
                        let _ = ctrl.SetBounds(rc);
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_POST_WEB_MSG => {
            flush_web_msgs();
            LRESULT(0)
        }
        WM_APP_CLOSE_WIN => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            WEBVIEW.with(|c| *c.borrow_mut() = None);
            CONTROLLER.with(|c| *c.borrow_mut() = None);
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn init_webview(hwnd: HWND, user_data_dir: &Path) {
    let ud = HSTRING::from(user_data_dir.to_string_lossy().as_ref());
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |_hr, env: Option<ICoreWebView2Environment>| {
            let Some(env) = env else {
                return Ok(());
            };
            let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |_hr, controller: Option<ICoreWebView2Controller>| {
                    let Some(controller) = controller else {
                        return Ok(());
                    };
                    unsafe {
                        let mut rc = RECT::default();
                        let _ = GetClientRect(hwnd, &mut rc);
                        let _ = controller.SetBounds(rc);
                        let _ = controller.SetIsVisible(true);

                        if let Ok(wv) = controller.CoreWebView2() {
                            if let Ok(settings) = wv.Settings() {
                                let settings: ICoreWebView2Settings = settings;
                                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                                let _ = settings.SetAreDevToolsEnabled(false);
                                let _ = settings.SetIsZoomControlEnabled(false);
                                let _ = settings.SetIsStatusBarEnabled(false);
                            }

                            let mut token = 0i64;
                            let msg_handler = WebMessageReceivedEventHandler::create(Box::new(
                                move |_sender, args| {
                                    if let Some(args) = args {
                                        let mut ptr = PWSTR::null();
                                        if args.TryGetWebMessageAsString(&mut ptr).is_ok()
                                            && !ptr.is_null()
                                        {
                                            if let Ok(text) = ptr.to_string() {
                                                handle_web_message(&text, hwnd);
                                            }
                                            windows::Win32::System::Com::CoTaskMemFree(Some(
                                                ptr.0 as *const _,
                                            ));
                                        }
                                    }
                                    Ok(())
                                },
                            ));
                            let _ = wv.add_WebMessageReceived(&msg_handler, &mut token);

                            let html = HSTRING::from(UI_HTML);
                            let _ = wv.NavigateToString(PCWSTR(html.as_ptr()));
                            WEBVIEW.with(|c| *c.borrow_mut() = Some(wv));
                        }
                        CONTROLLER.with(|c| *c.borrow_mut() = Some(controller));
                    }
                    flush_web_msgs();
                    Ok(())
                },
            ));
            unsafe {
                let _ = env.CreateCoreWebView2Controller(hwnd, &ctrl_handler);
            }
            Ok(())
        },
    ));

    unsafe {
        let _ = CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(ud.as_ptr()),
            None,
            &env_handler,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let silent = args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("/S") || a.eq_ignore_ascii_case("--silent"));
    let exe_is_uninstaller = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
        .map(|n| n.contains("uninstall"))
        .unwrap_or(false);
    let uninstall_mode = exe_is_uninstaller
        || args
            .iter()
            .any(|a| a.eq_ignore_ascii_case("--uninstall") || a.eq_ignore_ascii_case("/uninstall"));

    // Silent modes for Moment's auto-updater (`/S`) and Settings -> Uninstall (`uninstall.exe /S`)
    if silent {
        if uninstall_mode {
            let _ = perform_uninstall(false);
        } else {
            let dir = default_install_dir();
            if perform_install(&dir, false, false, false, true).is_err() {
                std::process::exit(1);
            }
        }
        return;
    }

    let _ = IS_UNINSTALL_MODE.set(uninstall_mode);

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("MomentInstallerWindow");
        let bg_brush: HBRUSH = CreateSolidBrush(COLORREF(0x000D0D0D));

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: bg_brush,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let mut work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            Default::default(),
        );

        let base_w = 500i32;
        let base_h = if uninstall_mode { 315i32 } else { 468i32 };
        let init_x = work.left + ((work.right - work.left) - base_w) / 2;
        let init_y = work.top + ((work.bottom - work.top) - base_h) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            if uninstall_mode {
                w!("Uninstall Moment")
            } else {
                w!("Moment Setup")
            },
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
            init_x,
            init_y,
            base_w,
            base_h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("Failed to create installer window");

        // Scale to actual monitor DPI and re-center cleanly
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let scaled_w = (base_w * dpi) / 96;
        let scaled_h = (base_h * dpi) / 96;
        let x = work.left + ((work.right - work.left) - scaled_w) / 2;
        let y = work.top + ((work.bottom - work.top) - scaled_h) / 2;
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            x,
            y,
            scaled_w,
            scaled_h,
            Default::default(),
        );

        // Windows 11 native DWM rounded corners + dark mode frame
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );

        let _ = MAIN_HWND_RAW.set(hwnd.0 as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);

        let temp_ud = std::env::temp_dir().join(format!("moment_installer_wv2_{}", std::process::id()));
        init_webview(hwnd, &temp_ud);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = fs::remove_dir_all(&temp_ud);
        CoUninitialize();
    }
}
