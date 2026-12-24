use flate2::{Compression, write::GzEncoder};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.parent().unwrap().to_path_buf();
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    let tauri_conf = repo_root.join("src-tauri").join("tauri.conf.json");
    let icon_ico = repo_root.join("src-tauri").join("icons").join("icon.ico");
    let icon_png = repo_root.join("src-tauri").join("icons").join("128x128.png");
    let payload_exe = repo_root
        .join("src-tauri")
        .join("target")
        .join("release")
        .join("moment.exe");

    println!("cargo:rerun-if-changed={}", tauri_conf.display());
    println!("cargo:rerun-if-changed={}", icon_ico.display());
    println!("cargo:rerun-if-changed={}", icon_png.display());
    println!("cargo:rerun-if-changed={}", payload_exe.display());

    // 1. Extract version from tauri.conf.json
    let version = fs::read_to_string(&tauri_conf)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("version").and_then(|x| x.as_str()).map(String::from))
        .unwrap_or_else(|| "1.3.5".to_string());
    println!("cargo:rustc-env=MOMENT_VERSION={version}");

    // 2. Embed app icon PNG as data URI for the installer WebView UI
    let icon_data_uri = if let Ok(png) = fs::read(&icon_png) {
        format!("data:image/png;base64,{}", encode_base64(&png))
    } else {
        String::new()
    };
    fs::write(out_dir.join("icon_data_uri.txt"), icon_data_uri).unwrap();

    // 3. Compress release moment.exe into OUT_DIR/moment.exe.gz
    let gz_path = out_dir.join("moment.exe.gz");
    let mut gz = GzEncoder::new(File::create(&gz_path).unwrap(), Compression::best());
    if payload_exe.is_file() {
        let mut src = File::open(&payload_exe).unwrap();
        let mut buf = [0u8; 131_072];
        loop {
            let n = src.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            gz.write_all(&buf[..n]).unwrap();
        }
        println!("cargo:rustc-env=MOMENT_HAS_PAYLOAD=1");
    } else {
        println!("cargo:warning=moment.exe release binary not found at {}; building stub payload", payload_exe.display());
        println!("cargo:rustc-env=MOMENT_HAS_PAYLOAD=0");
    }
    gz.finish().unwrap();

    // 4. Embed Windows executable icon & metadata
    #[cfg(target_os = "windows")]
    {
        let mut res = tauri_winres::WindowsResource::new();
        if icon_ico.is_file() {
            res.set_icon(icon_ico.to_str().unwrap());
        }
        res.set("ProductName", "Moment Setup");
        res.set("FileDescription", "Moment Installer");
        res.set("CompanyName", "Moment");
        res.set("LegalCopyright", "Moment");
        res.set("ProductVersion", &version);
        res.set("FileVersion", &version);
        let _ = res.compile();
    }
}
