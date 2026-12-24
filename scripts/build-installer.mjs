import { execSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(__dirname, "..");
const tauriConfPath = path.join(root, "src-tauri", "tauri.conf.json");
const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf8"));
const version = tauriConf.version || "1.3.5";

function run(cmd, cwd = root) {
  console.log(`\n> ${cmd}`);
  execSync(cmd, { cwd, stdio: "inherit" });
}

// 1. Build frontend production bundle
run("npm run build");

// 2. Build Moment release binary (moment.exe) via Tauri without legacy MSI/NSIS bundles
run("npx tauri build --no-bundle");

// 3. Build custom Medal-style standalone installer embedding compressed moment.exe
run("cargo build --release", path.join(root, "src-installer"));

const builtSetup = path.join(
  root,
  "src-installer",
  "target",
  "release",
  "moment-installer.exe"
);
const outDir = path.join(
  root,
  "src-tauri",
  "target",
  "release",
  "bundle",
  "installer"
);
fs.mkdirSync(outDir, { recursive: true });

const finalPath = path.join(outDir, `Moment_${version}_x64-setup.exe`);
fs.copyFileSync(builtSetup, finalPath);

const sizeMb = (fs.statSync(finalPath).size / (1024 * 1024)).toFixed(2);
console.log(`\nBuilt custom Moment installer:\n  ${finalPath} (${sizeMb} MB)\n`);
