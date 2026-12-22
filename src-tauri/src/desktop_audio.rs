use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const GAME_AUDIO_ID: &str = "__game__";
pub const MIC_AUDIO_ID: &str = "__mic__";

/// Prioritized list of popular games and browsers for automatic Game Audio capture.
const GAME_PROCESS_CANDIDATES: &[(&str, &str)] = &[
    // Tactical & Competitive Shooters
    ("VALORANT-Win64-Shipping", "Valorant"),
    ("VALORANT", "Valorant"),
    ("cs2", "Counter-Strike 2"),
    ("csgo", "CS:GO"),
    ("FortniteClient-Win64-Shipping", "Fortnite"),
    ("r5apex", "Apex Legends"),
    ("r5apex_dx12", "Apex Legends"),
    ("Overwatch", "Overwatch 2"),
    ("Marvel-Win64-Shipping", "Marvel Rivals"),
    ("RainbowSix", "Rainbow Six Siege"),
    ("RainbowSix_Vulkan", "Rainbow Six Siege"),
    ("RainbowSix_DX11", "Rainbow Six Siege"),
    ("RainbowSix_BE", "Rainbow Six Siege"),
    ("cod", "Call of Duty"),
    ("BlackOpsColdWar", "Call of Duty: Black Ops Cold War"),
    ("ModernWarfare", "Call of Duty: Modern Warfare"),
    ("TslGame", "PUBG: Battlegrounds"),
    ("EscapeFromTarkov", "Escape from Tarkov"),
    ("EscapeFromTarkov_BE", "Escape from Tarkov"),
    ("deadlock", "Deadlock"),
    ("project8", "Deadlock"),
    ("Discovery", "THE FINALS"),
    ("DeltaForceClient-Win64-Shipping", "Delta Force"),
    ("UAGame", "Arena Breakout: Infinite"),
    ("BF2042", "Battlefield 2042"),
    ("bfv", "Battlefield V"),
    ("bf1", "Battlefield 1"),
    ("bf4", "Battlefield 4"),
    ("destiny2", "Destiny 2"),
    ("HaloInfinite", "Halo Infinite"),
    ("MCC-Win64-Shipping", "Halo: The Master Chief Collection"),
    ("HuntGame", "Hunt: Showdown"),
    ("ReadyOrNot-Win64-Shipping", "Ready or Not"),
    ("HLL-Win64-Shipping", "Hell Let Loose"),
    ("SquadGame", "Squad"),
    ("tf_win64", "Team Fortress 2"),
    ("hl2", "Team Fortress 2 / Source"),
    ("Bodycam-Win64-Shipping", "Bodycam"),
    ("SpectreClient-Win64-Shipping", "Spectre Divide"),
    ("FragPunk", "FragPunk"),
    ("Strinova-Win64-Shipping", "Strinova"),
    ("QuakeChampions", "Quake Champions"),
    ("PortalWars-Win64-Shipping", "Splitgate"),
    // Sandbox, Survival, Co-op & Extraction
    ("Minecraft.Windows", "Minecraft"),
    ("javaw", "Minecraft (Java)"),
    ("java", "Minecraft (Java)"),
    ("RobloxPlayerBeta", "Roblox"),
    ("RustClient", "Rust"),
    ("ArkAscended", "ARK: Survival Ascended"),
    ("ShooterGame", "ARK: Survival Evolved"),
    ("DayZ_x64", "DayZ"),
    ("Palworld-Win64-Shipping", "Palworld"),
    ("valheim", "Valheim"),
    ("Terraria", "Terraria"),
    ("Subnautica", "Subnautica"),
    ("SubnauticaZero", "Subnautica: Below Zero"),
    ("SoTGame", "Sea of Thieves"),
    ("FSD-Win64-Shipping", "Deep Rock Galactic"),
    ("helldivers2", "Helldivers 2"),
    ("Lethal Company", "Lethal Company"),
    ("Content Warning", "Content Warning"),
    ("REPO", "R.E.P.O."),
    ("Phasmophobia", "Phasmophobia"),
    ("Schedule I", "Schedule I"),
    ("SonsOfTheForest", "Sons of the Forest"),
    ("TheForest", "The Forest"),
    ("7DaysToDie", "7 Days to Die"),
    ("ProjectZomboid64", "Project Zomboid"),
    ("FactoryGame-Win64-Shipping", "Satisfactory"),
    ("factorio", "Factorio"),
    ("RimWorldWin64", "RimWorld"),
    ("Stardew Valley", "Stardew Valley"),
    ("NMS", "No Man's Sky"),
    ("enshrouded", "Enshrouded"),
    ("VRising", "V Rising"),
    // Horror & Resident Evil
    ("re4", "Resident Evil 4"),
    ("re8", "Resident Evil Village"),
    ("re2", "Resident Evil 2"),
    ("re3", "Resident Evil 3"),
    ("re7", "Resident Evil 7"),
    ("re5dx9", "Resident Evil 5"),
    ("bh6", "Resident Evil 6"),
    ("SHProto-Win64-Shipping", "Silent Hill 2"),
    ("DeadByDaylight-Win64-Shipping", "Dead by Daylight"),
    ("AlanWake2", "Alan Wake 2"),
    ("TOTClient-Win64-Shipping", "The Outlast Trials"),
    ("OLGame", "Outlast"),
    // MOBA, MMO, ARPG & Gacha
    ("League of Legends", "League of Legends"),
    ("dota2", "Dota 2"),
    ("Smite", "SMITE"),
    ("Hemingway-Win64-Shipping", "SMITE 2"),
    ("Wow", "World of Warcraft"),
    ("WowClassic", "World of Warcraft Classic"),
    ("ffxiv_dx11", "Final Fantasy XIV"),
    ("LOSTARK", "Lost Ark"),
    ("PathOfExile2Steam", "Path of Exile 2"),
    ("PathOfExile2", "Path of Exile 2"),
    ("PathOfExileSteam", "Path of Exile"),
    ("PathOfExile_x64", "Path of Exile"),
    ("PathOfExile", "Path of Exile"),
    ("Diablo IV", "Diablo IV"),
    ("Diablo III64", "Diablo III"),
    ("D2R", "Diablo II: Resurrected"),
    ("Warframe.x64", "Warframe"),
    ("BlackDesert64", "Black Desert Online"),
    ("Gw2-64", "Guild Wars 2"),
    ("eso64", "The Elder Scrolls Online"),
    ("Albion-Online", "Albion Online"),
    ("rs2client", "RuneScape"),
    ("RuneLite", "Old School RuneScape"),
    ("osclient", "Old School RuneScape"),
    ("GenshinImpact", "Genshin Impact"),
    ("StarRail", "Honkai: Star Rail"),
    ("ZenlessZoneZero", "Zenless Zone Zero"),
    ("Client-Win64-Shipping", "Wuthering Waves"),
    ("QRSL", "Tower of Fantasy"),
    // Action, RPG & Singleplayer
    ("eldenring", "Elden Ring"),
    ("nightreign", "Elden Ring Nightreign"),
    ("DarkSoulsIII", "Dark Souls III"),
    ("DarkSoulsII", "Dark Souls II"),
    ("DarkSoulsRemastered", "Dark Souls: Remastered"),
    ("sekiro", "Sekiro: Shadows Die Twice"),
    ("armoredcore6", "Armored Core VI"),
    ("LOP-Win64-Shipping", "Lies of P"),
    ("b1-Win64-Shipping", "Black Myth: Wukong"),
    ("bg3", "Baldur's Gate 3"),
    ("bg3_dx11", "Baldur's Gate 3"),
    ("Cyberpunk2077", "Cyberpunk 2077"),
    ("witcher3", "The Witcher 3"),
    ("GTA5", "GTA V"),
    ("GTA5_Enhanced", "GTA V Enhanced"),
    ("RDR2", "Red Dead Redemption 2"),
    ("RDR", "Red Dead Redemption"),
    ("HogwartsLegacy", "Hogwarts Legacy"),
    ("Starfield", "Starfield"),
    ("SkyrimSE", "Skyrim Special Edition"),
    ("TESV", "Skyrim"),
    ("OblivionRemastered-Win64-Shipping", "Oblivion Remastered"),
    ("Fallout4", "Fallout 4"),
    ("Fallout76", "Fallout 76"),
    ("FalloutNV", "Fallout: New Vegas"),
    ("MonsterHunterWilds", "Monster Hunter Wilds"),
    ("MonsterHunterRise", "Monster Hunter Rise"),
    ("MonsterHunterWorld", "Monster Hunter: World"),
    ("GhostOfTsushima", "Ghost of Tsushima"),
    ("GoWR", "God of War Ragnarök"),
    ("GoW", "God of War"),
    ("Spider-Man2", "Marvel's Spider-Man 2"),
    ("Spider-Man", "Marvel's Spider-Man"),
    ("MilesMorales", "Spider-Man: Miles Morales"),
    ("tlou-i", "The Last of Us Part I"),
    ("tlou-i-l", "The Last of Us Part I"),
    ("tlou-ii", "The Last of Us Part II"),
    ("HorizonForbiddenWest", "Horizon Forbidden West"),
    ("HorizonZeroDawn", "Horizon Zero Dawn"),
    ("DevilMayCry5", "Devil May Cry 5"),
    ("DOOMEternalx64vk", "DOOM Eternal"),
    ("DOOMx64vk", "DOOM"),
    ("JediSurvivor", "Star Wars Jedi: Survivor"),
    ("starwarsjedifallenorder", "Star Wars Jedi: Fallen Order"),
    ("Warhammer 40000 Space Marine 2 - Retail", "Space Marine 2"),
    ("KingdomCome", "Kingdom Come: Deliverance II"),
    ("SandFall-Win64-Shipping", "Clair Obscur: Expedition 33"),
    ("hollow_knight", "Hollow Knight"),
    ("Hades2", "Hades II"),
    ("Hades", "Hades"),
    ("Celeste", "Celeste"),
    ("ULTRAKILL", "ULTRAKILL"),
    ("GeometryDash", "Geometry Dash"),
    ("osu!", "osu!"),
    // Sports, Racing, Sim & Fighting
    ("RocketLeague", "Rocket League"),
    ("FC25", "EA SPORTS FC 25"),
    ("FC24", "EA SPORTS FC 24"),
    ("FIFA23", "FIFA 23"),
    ("NBA2K25", "NBA 2K25"),
    ("NBA2K24", "NBA 2K24"),
    ("Madden25", "Madden NFL 25"),
    ("ForzaHorizon5", "Forza Horizon 5"),
    ("ForzaHorizon4", "Forza Horizon 4"),
    ("forza_gaming.desktop.x64_release_final", "Forza Motorsport"),
    ("acs", "Assetto Corsa"),
    ("AC2-Win64-Shipping", "Assetto Corsa Competizione"),
    ("iRacingSim64DX11", "iRacing"),
    ("F1_24", "F1 24"),
    ("F1_23", "F1 23"),
    ("BeamNG.drive.x64", "BeamNG.drive"),
    ("eurotrucks2", "Euro Truck Simulator 2"),
    ("amtrucks", "American Truck Simulator"),
    ("FlightSimulator2024", "Microsoft Flight Simulator 2024"),
    ("FlightSimulator", "Microsoft Flight Simulator"),
    ("StreetFighter6", "Street Fighter 6"),
    ("Polaris-Win64-Shipping", "TEKKEN 8"),
    ("MK12", "Mortal Kombat 1"),
    ("GGST-Win64-Shipping", "Guilty Gear -Strive-"),
    ("SparkingZERO-Win64-Shipping", "DRAGON BALL: Sparking! ZERO"),
];

#[derive(Debug, Clone, Serialize)]
pub struct AudioAppInfo {
    pub id: String,
    pub name: String,
    pub process_name: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectedGameAudio {
    pub found: bool,
    pub label: String,
    pub process_name: Option<String>,
}

pub struct PcmAudioStream {
    pub sample_rate: u32,
    pub channels: u16,
    pub rx: mpsc::Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PcmAudioStream {
    /// Capture full system desktop audio via cpal WASAPI loopback directly into an in-process channel.
    pub fn start_system() -> Result<Self, String> {
        Self::start_system_device(None)
    }

    pub fn start_system_device(device_name: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = device_name
            .and_then(|target| {
                host.output_devices()
                    .ok()
                    .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(target)))
            })
            .or_else(|| host.default_output_device())
            .ok_or_else(|| "No output audio device found for desktop capture.".to_string())?;

        let supported = device
            .default_output_config()
            .map_err(|e| format!("Failed to get default audio config: {e}"))?;

        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let config: cpal::StreamConfig = supported.into();

        let target_name = device_name.map(String::from);
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut active_device = Some(device);
            let mut active_config = config;

            while !stop_thread.load(Ordering::Relaxed) {
                let dev = match active_device.take() {
                    Some(d) => d,
                    None => {
                        let host = cpal::default_host();
                        let found = target_name
                            .as_deref()
                            .and_then(|target| {
                                host.output_devices()
                                    .ok()
                                    .and_then(|mut devs| {
                                        devs.find(|d| d.name().ok().as_deref() == Some(target))
                                    })
                            })
                            .or_else(|| host.default_output_device());
                        let Some(d) = found else {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        };
                        let Ok(sup) = d.default_output_config() else {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        };
                        if sup.sample_rate().0 != sample_rate || sup.channels() != channels {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        }
                        active_config = sup.into();
                        d
                    }
                };

                let needs_reconnect = Arc::new(AtomicBool::new(false));
                let recon_keep = Arc::clone(&needs_reconnect);
                let recon_in = Arc::clone(&needs_reconnect);

                // Silent render stream keeps Windows WASAPI loopback clocking smoothly during silence
                let keepalive_stream = dev
                    .build_output_stream(
                        &active_config,
                        move |out: &mut [f32], _| {
                            out.fill(0.0);
                        },
                        move |_err| {
                            recon_keep.store(true, Ordering::Release);
                        },
                        None,
                    )
                    .ok();
                if let Some(ref ks) = keepalive_stream {
                    let _ = ks.play();
                }

                let tx_cb = tx.clone();
                let stream = match dev.build_input_stream(
                    &active_config,
                    move |data: &[f32], _| {
                        // Direct byte slice copy (no per-sample Vec extension inside audio callback)
                        let bytes = unsafe {
                            std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 4)
                        }
                        .to_vec();
                        let _ = tx_cb.try_send(bytes);
                    },
                    move |_err| {
                        recon_in.store(true, Ordering::Release);
                    },
                    None,
                ) {
                    Ok(s) => s,
                    Err(_) => {
                        drop(keepalive_stream);
                        thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                };

                if stream.play().is_err() {
                    drop(stream);
                    drop(keepalive_stream);
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }

                while !stop_thread.load(Ordering::Relaxed)
                    && !needs_reconnect.load(Ordering::Acquire)
                {
                    thread::sleep(Duration::from_millis(100));
                }
                drop(stream);
                drop(keepalive_stream);
                if !stop_thread.load(Ordering::Relaxed) {
                    // Wait briefly for Windows audio endpoint routing to settle after unplug/switch.
                    for _ in 0..40 {
                        if stop_thread.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        });

        Ok(Self {
            sample_rate,
            channels,
            rx,
            stop,
            handle: Some(handle),
        })
    }

    /// Capture microphone input via cpal directly into an in-process f32 PCM channel.
    pub fn start_mic(device_name: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = device_name
            .and_then(|target| {
                host.input_devices()
                    .ok()
                    .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(target)))
            })
            .or_else(|| host.default_input_device())
            .ok_or_else(|| "No microphone input device found.".to_string())?;

        let supported = device
            .default_input_config()
            .map_err(|e| format!("Failed to get microphone config: {e}"))?;

        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let target_name = device_name.map(String::from);
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut active_device = Some(device);
            let mut active_config = config;
            let mut active_format = sample_format;

            while !stop_thread.load(Ordering::Relaxed) {
                let dev = match active_device.take() {
                    Some(d) => d,
                    None => {
                        let host = cpal::default_host();
                        let found = target_name
                            .as_deref()
                            .and_then(|target| {
                                host.input_devices()
                                    .ok()
                                    .and_then(|mut devs| {
                                        devs.find(|d| d.name().ok().as_deref() == Some(target))
                                    })
                            })
                            .or_else(|| host.default_input_device());
                        let Some(d) = found else {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        };
                        let Ok(sup) = d.default_input_config() else {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        };
                        if sup.sample_rate().0 != sample_rate || sup.channels() != channels {
                            thread::sleep(Duration::from_millis(500));
                            continue;
                        }
                        active_format = sup.sample_format();
                        active_config = sup.into();
                        d
                    }
                };

                let needs_reconnect = Arc::new(AtomicBool::new(false));
                let recon_cb = Arc::clone(&needs_reconnect);
                let tx_cb = tx.clone();

                let stream = match active_format {
                    cpal::SampleFormat::F32 => dev.build_input_stream(
                        &active_config,
                        move |data: &[f32], _| {
                            let bytes = unsafe {
                                std::slice::from_raw_parts(
                                    data.as_ptr() as *const u8,
                                    data.len() * 4,
                                )
                            }
                            .to_vec();
                            let _ = tx_cb.try_send(bytes);
                        },
                        move |_| {
                            recon_cb.store(true, Ordering::Release);
                        },
                        None,
                    ),
                    cpal::SampleFormat::I16 => dev.build_input_stream(
                        &active_config,
                        move |data: &[i16], _| {
                            let mut bytes = Vec::with_capacity(data.len() * 4);
                            for &s in data {
                                let f = (s as f32) / 32768.0;
                                bytes.extend_from_slice(&f.to_le_bytes());
                            }
                            let _ = tx_cb.try_send(bytes);
                        },
                        move |_| {
                            recon_cb.store(true, Ordering::Release);
                        },
                        None,
                    ),
                    cpal::SampleFormat::U16 => dev.build_input_stream(
                        &active_config,
                        move |data: &[u16], _| {
                            let mut bytes = Vec::with_capacity(data.len() * 4);
                            for &s in data {
                                let f = ((s as f32) / 32768.0) - 1.0;
                                bytes.extend_from_slice(&f.to_le_bytes());
                            }
                            let _ = tx_cb.try_send(bytes);
                        },
                        move |_| {
                            recon_cb.store(true, Ordering::Release);
                        },
                        None,
                    ),
                    _ => return,
                };

                let Ok(stream) = stream else {
                    thread::sleep(Duration::from_millis(500));
                    continue;
                };
                if stream.play().is_err() {
                    drop(stream);
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
                while !stop_thread.load(Ordering::Relaxed)
                    && !needs_reconnect.load(Ordering::Acquire)
                {
                    thread::sleep(Duration::from_millis(100));
                }
                drop(stream);
                if !stop_thread.load(Ordering::Relaxed) {
                    for _ in 0..40 {
                        if stop_thread.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        });

        Ok(Self {
            sample_rate,
            channels,
            rx,
            stop,
            handle: Some(handle),
        })
    }

    /// Dynamically capture audio from ALL independent root process trees matching `process_name`
    /// (e.g. Brave, Discord, Spotify, Chrome). Automatically attaches if the app launches after
    /// Moment starts buffering, re-attaches if the app restarts or switches audio devices, and
    /// avoids pinning to a silent background/crashpad helper process.
    pub fn start_process_auto(process_name: &str) -> Self {
        let target_name = process_name.trim().trim_end_matches(".exe").to_string();
        Self::start_dynamic_pid_loop(move || find_all_process_pids(&target_name))
    }

    /// Globally capture and mix audio from ALL running games into a single "Game Audio" track.
    /// Automatically attaches to newly launched games and forwards packets directly with zero
    /// extra mixer buffering when a single game is running so it stays phase-aligned with Desktop Audio.
    pub fn start_game_auto() -> Self {
        Self::start_dynamic_pid_loop(find_all_game_pids)
    }

    fn start_dynamic_pid_loop<F>(pid_finder: F) -> Self
    where
        F: Fn() -> Vec<u32> + Send + 'static,
    {
        let sample_rate = 48000u32;
        let channels = 2u16;
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        // Scan target PIDs on a separate thread using the shared cached snapshot so multiple
        // app tracks + Game Audio never stampede Windows' kernel process table.
        let (pid_tx, pid_rx) = mpsc::sync_channel::<Vec<u32>>(4);
        let stop_scan = Arc::clone(&stop);
        let _scan_handle = thread::spawn(move || {
            while !stop_scan.load(Ordering::Relaxed) {
                let pids = pid_finder();
                let _ = pid_tx.try_send(pids);
                for _ in 0..25 {
                    if stop_scan.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });

        let handle = thread::spawn(move || {
            // 10ms mixing quantum matching WASAPI's native engine period when 2+ root trees run simultaneously.
            let chunk_frames = (sample_rate / 100).max(1) as usize;
            let chunk_floats = chunk_frames * (channels as usize);
            let max_queue_floats = chunk_floats * 8; // 80ms overflow guard (never truncates 10ms WASAPI packets)
            let trim_target_floats = chunk_floats * 2;
            let chunk_bytes = chunk_floats * 4;

            let mut active: std::collections::HashMap<
                u32,
                (PcmAudioStream, std::collections::VecDeque<f32>),
            > = std::collections::HashMap::new();
            let mut mix_buf = vec![0.0f32; chunk_floats];
            let mut out_bytes = vec![0u8; chunk_bytes];
            let mut multi_start = std::time::Instant::now();
            let mut multi_tick: u64 = 0;

            let sync_pids = |active: &mut std::collections::HashMap<
                u32,
                (PcmAudioStream, std::collections::VecDeque<f32>),
            >,
                             pids: Vec<u32>| {
                let pid_set: HashSet<u32> = pids.into_iter().collect();
                active.retain(|pid, _| pid_set.contains(pid));
                for pid in pid_set {
                    if !active.contains_key(&pid) {
                        if let Ok(stream) = Self::start_pid(pid) {
                            active.insert(pid, (stream, std::collections::VecDeque::new()));
                        }
                    }
                }
            };

            while !stop_thread.load(Ordering::Relaxed) {
                while let Ok(pids) = pid_rx.try_recv() {
                    sync_pids(&mut active, pids);
                }

                // Case 0: No target process running — don't push synthetic silence ahead of real packets;
                // mf_recorder fills silent gaps cleanly and snaps the first real packet to video time.
                if active.is_empty() {
                    if let Ok(pids) = pid_rx.recv_timeout(Duration::from_millis(40)) {
                        sync_pids(&mut active, pids);
                        multi_start = std::time::Instant::now();
                        multi_tick = 0;
                    }
                    continue;
                }

                // Case 1 (fast path — single root process tree): forward WASAPI packets directly
                // with zero mixer hop and zero extra FIFO latency.
                if active.len() == 1 {
                    let only_stream = active.values_mut().next().map(|(s, q)| {
                        q.clear();
                        s
                    });
                    if let Some(stream) = only_stream {
                        match stream.rx.recv_timeout(Duration::from_millis(50)) {
                            Ok(bytes) => {
                                let _ = tx.try_send(bytes);
                                // Drain any immediately queued burst packets without sleeping.
                                while let Ok(more) = stream.rx.try_recv() {
                                    let _ = tx.try_send(more);
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                active.clear();
                            }
                        }
                    }
                    multi_start = std::time::Instant::now();
                    multi_tick = 0;
                    continue;
                }

                // Case 2: 2+ independent root process trees active — lossless 10ms quantum mix.
                let mut disconnected_pids = Vec::new();
                for (&pid, (stream, q)) in active.iter_mut() {
                    loop {
                        match stream.rx.try_recv() {
                            Ok(bytes) => {
                                q.reserve(bytes.len() / 4);
                                for c in bytes.chunks_exact(4) {
                                    q.push_back(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                                }
                            }
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => {
                                disconnected_pids.push(pid);
                                break;
                            }
                        }
                    }
                    // Only discard genuinely stale backlog (>80ms), never normal 10ms-20ms WASAPI packets.
                    if q.len() > max_queue_floats {
                        let excess = q.len() - trim_target_floats;
                        q.drain(..excess);
                    }
                }
                for dead_pid in disconnected_pids {
                    active.remove(&dead_pid);
                }

                // Emit complete 10ms quanta whenever any active stream has a full quantum ready
                // (never zero-pad partial packets, which creates periodic clicks/robotization).
                let mut emitted = 0usize;
                while emitted < 2
                    && active.values().any(|(_, q)| q.len() >= chunk_floats)
                {
                    mix_buf.fill(0.0);
                    for (_, q) in active.values_mut() {
                        if q.len() >= chunk_floats {
                            for (i, sample) in q.drain(..chunk_floats).enumerate() {
                                mix_buf[i] += sample;
                            }
                        }
                    }
                    for (i, &s) in mix_buf.iter().enumerate() {
                        let b = s.clamp(-1.0, 1.0).to_le_bytes();
                        out_bytes[i * 4..i * 4 + 4].copy_from_slice(&b);
                    }
                    let _ = tx.try_send(out_bytes.clone());
                    emitted += 1;
                }

                if emitted == 0 && active.values().all(|(_, q)| q.is_empty()) {
                    thread::sleep(Duration::from_millis(40));
                    multi_start = std::time::Instant::now();
                    multi_tick = 0;
                    continue;
                }

                multi_tick += 1;
                let next_tick = multi_start + Duration::from_millis(multi_tick * 10);
                let now = std::time::Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                } else if now - next_tick > Duration::from_millis(250) {
                    multi_start = now;
                    multi_tick = 0;
                }
            }
        });

        Self {
            sample_rate,
            channels,
            rx,
            stop,
            handle: Some(handle),
        }
    }

    fn start_pid(pid: u32) -> Result<Self, String> {
        let sample_rate = 48000u32;
        let channels = 2u16;

        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let _ = wasapi::initialize_mta();

            // Keep per-process WASAPI loopback capture prioritized so heavy gaming CPU load
            // never starves packet reads and causes kernel buffer overruns / discontinuities.
            #[cfg(target_os = "windows")]
            let mmcss_handle = unsafe {
                use windows::Win32::System::Threading::{
                    AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority,
                    THREAD_PRIORITY_ABOVE_NORMAL,
                };
                use windows::core::w;
                let mut task_idx = 0u32;
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task_idx).ok()
            };

            let desired_format = wasapi::WaveFormat::new(
                32,
                32,
                &wasapi::SampleType::Float,
                sample_rate as usize,
                channels as usize,
                None,
            );

            // In WASAPI Shared Mode, `buffer_duration_hns` sets the ring capacity (not latency —
            // the engine still signals `h_event` every ~10ms period). Using 100ms gives 10x headroom
            // against scheduling jitter/overruns with zero added latency.
            let try_init = |dur_hns: i64| {
                let mode = wasapi::StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: dur_hns,
                };
                wasapi::AudioClient::new_application_loopback_client(pid, true).and_then(
                    |mut client| {
                        client.initialize_client(
                            &desired_format,
                            &wasapi::Direction::Capture,
                            &mode,
                        )?;
                        let h_event = client.set_get_eventhandle()?;
                        let capture_client = client.get_audiocaptureclient()?;
                        client.start_stream()?;
                        Ok((client, h_event, capture_client))
                    },
                )
            };

            let init_result = try_init(1_000_000)
                .or_else(|_| try_init(200_000))
                .or_else(|_| try_init(0));
            let Ok((audio_client, h_event, capture_client)) = init_result else {
                // Exit immediately so `tx` drops and the dynamic manager can retry on the next scan
                // (e.g. if the target process was still initializing or audio routing changed).
                #[cfg(target_os = "windows")]
                if let Some(h) = mmcss_handle {
                    unsafe {
                        let _ = windows::Win32::System::Threading::AvRevertMmThreadCharacteristics(h);
                    }
                }
                return;
            };

            let block_align = desired_format.get_blockalign() as usize;
            let mut scratch = vec![0u8; 4800 * block_align]; // 100ms scratch buffer, grows if needed
            let mut batch: Vec<u8> = Vec::with_capacity(960 * block_align);
            let mut consecutive_errs: u32 = 0;
            let mut was_audible = false;

            while !stop_thread.load(Ordering::Relaxed) {
                if h_event.wait_for_event(50).is_err() {
                    continue;
                }

                batch.clear();
                let mut fatal_err = false;
                let mut has_non_silent = false;
                // Drain ALL ready WASAPI packets per wakeup so the capture ring never
                // accumulates multi-packet lag behind Desktop Audio.
                loop {
                    let next_frames = match capture_client.get_next_packet_size() {
                        Ok(nf) => nf,
                        Err(_) => {
                            consecutive_errs += 1;
                            if consecutive_errs >= 5 {
                                fatal_err = true;
                            }
                            break;
                        }
                    };
                    if next_frames == Some(0) {
                        consecutive_errs = 0;
                        break;
                    }
                    if let Some(nf) = next_frames {
                        let needed = (nf as usize) * block_align;
                        if scratch.len() < needed {
                            scratch.resize(needed, 0);
                        }
                    }
                    match capture_client.read_from_device(&mut scratch) {
                        Ok((frames, flags)) => {
                            consecutive_errs = 0;
                            if frames == 0 {
                                break;
                            }
                            let bytes_read = (frames as usize) * block_align;
                            if flags.silent {
                                // Per WASAPI spec, AUDCLNT_BUFFERFLAGS_SILENT buffers may contain
                                // stale/uninitialized audio memory and must be zeroed explicitly.
                                if has_non_silent {
                                    batch.resize(batch.len() + bytes_read, 0u8);
                                }
                            } else {
                                has_non_silent = true;
                                batch.extend_from_slice(&scratch[..bytes_read]);
                            }
                        }
                        Err(_) => {
                            consecutive_errs += 1;
                            if consecutive_errs >= 5 {
                                fatal_err = true;
                            }
                            break;
                        }
                    }
                    if next_frames.is_none() {
                        break;
                    }
                }

                if fatal_err {
                    // Device invalidated or target process closed — exit so dynamic loop re-attaches cleanly.
                    break;
                }

                // Suppress continuous silent WASAPI wakeups (100/sec per idle app track!) —
                // mf_recorder fills silent gaps automatically with O(1) Silence chunks.
                if has_non_silent && !batch.is_empty() {
                    was_audible = true;
                    let _ = tx.try_send(batch.clone());
                } else if was_audible {
                    was_audible = false;
                }
            }

            let _ = audio_client.stop_stream();
            #[cfg(target_os = "windows")]
            if let Some(h) = mmcss_handle {
                unsafe {
                    let _ = windows::Win32::System::Threading::AvRevertMmThreadCharacteristics(h);
                }
            }
        });

        Ok(Self {
            sample_rate,
            channels,
            rx,
            stop,
            handle: Some(handle),
        })
    }

    pub fn signal_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PcmAudioStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Fast in-process process list (name without `.exe`, pid, parent pid) via a Toolhelp snapshot.
/// This replaces spawning PowerShell, which burned 100-300 ms of CPU on every call.
#[cfg(target_os = "windows")]
fn snapshot_processes() -> Vec<(String, u32, u32)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut out = Vec::with_capacity(256);
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let full = String::from_utf16_lossy(&entry.szExeFile[..len]);
                let name = if full.to_ascii_lowercase().ends_with(".exe") {
                    full[..full.len() - 4].to_string()
                } else {
                    full
                };
                out.push((name, entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn dedupe_matching_root_pids<F>(procs: &[(String, u32, u32)], predicate: F) -> Vec<u32>
where
    F: Fn(&str) -> bool,
{
    let parent_of: std::collections::HashMap<u32, u32> = procs
        .iter()
        .map(|(_, pid, ppid)| (*pid, *ppid))
        .collect();

    let matched: Vec<u32> = procs
        .iter()
        .filter(|(name, _, _)| predicate(name))
        .map(|(_, pid, _)| *pid)
        .collect();
    let matched_set: HashSet<u32> = matched.iter().copied().collect();

    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for pid in matched {
        if !seen.insert(pid) {
            continue;
        }
        // Skip any matched PID that already has a matched ancestor, because
        // `include_tree = true` on the root PID already captures all child audio.
        let mut has_matched_ancestor = false;
        let mut cur = pid;
        for _ in 0..32 {
            let Some(&ppid) = parent_of.get(&cur) else {
                break;
            };
            if ppid == 0 || ppid == cur || ppid == pid {
                break;
            }
            if matched_set.contains(&ppid) {
                has_matched_ancestor = true;
                break;
            }
            cur = ppid;
        }
        if !has_matched_ancestor {
            roots.push(pid);
        }
    }
    roots
}

fn dedupe_process_root_pids(procs: &[(String, u32, u32)], process_name: &str) -> Vec<u32> {
    let clean = process_name.trim().trim_end_matches(".exe");
    if clean.is_empty() {
        return Vec::new();
    }
    dedupe_matching_root_pids(procs, |name| name.eq_ignore_ascii_case(clean))
}

fn dedupe_game_root_pids(procs: &[(String, u32, u32)]) -> Vec<u32> {
    dedupe_matching_root_pids(procs, |name| {
        GAME_PROCESS_CANDIDATES
            .iter()
            .any(|&(cand, _)| name.eq_ignore_ascii_case(cand))
    })
}

/// Shared 2-second TTL process snapshot cache so multiple per-app audio tracks and Game Audio
/// share a single `CreateToolhelp32Snapshot` kernel walk instead of calling it once per track.
#[cfg(target_os = "windows")]
fn snapshot_processes_cached() -> Arc<Vec<(String, u32, u32)>> {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static CACHE: OnceLock<Mutex<(Instant, Arc<Vec<(String, u32, u32)>>)>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| {
        let initial = Arc::new(snapshot_processes());
        Mutex::new((Instant::now(), initial))
    });
    if let Ok(mut guard) = lock.lock() {
        if guard.0.elapsed() < Duration::from_millis(2000) {
            return Arc::clone(&guard.1);
        }
        let fresh = Arc::new(snapshot_processes());
        guard.0 = Instant::now();
        guard.1 = Arc::clone(&fresh);
        return fresh;
    }
    Arc::new(snapshot_processes())
}

pub fn find_all_process_pids(process_name: &str) -> Vec<u32> {
    #[cfg(target_os = "windows")]
    {
        let snap = snapshot_processes_cached();
        return dedupe_process_root_pids(&snap, process_name);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = process_name;
        Vec::new()
    }
}

pub fn find_all_game_pids() -> Vec<u32> {
    #[cfg(target_os = "windows")]
    {
        let snap = snapshot_processes_cached();
        return dedupe_game_root_pids(&snap);
    }
    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

/// Format an audio track label cleanly for external editors like DaVinci Resolve & Premiere Pro,
/// e.g. `"brave"` -> `"MomentAudio_Brave"`, `"Desktop Audio"` -> `"MomentAudio_Desktop"`.
pub fn format_moment_audio_track_name(raw_label: &str) -> String {
    let mut trimmed = raw_label.trim();
    if let Some(rest) = trimmed
        .strip_prefix("MomentAudio_")
        .or_else(|| trimmed.strip_prefix("momentaudio_"))
    {
        trimmed = rest.trim();
    }
    if trimmed.to_ascii_lowercase().ends_with(".exe") {
        trimmed = &trimmed[..trimmed.len() - 4];
    }

    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "all audio" | "all" => return "MomentAudio_All".to_string(),
        "desktop audio" | "desktop" => return "MomentAudio_Desktop".to_string(),
        "game audio" | "game" => return "MomentAudio_Game".to_string(),
        "microphone" | "mic" => return "MomentAudio_Microphone".to_string(),
        _ => {}
    }

    let mut suffix = String::new();
    let mut cap_next = true;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap_next {
                suffix.push(ch.to_ascii_uppercase());
                cap_next = false;
            } else {
                suffix.push(ch);
            }
        } else {
            cap_next = true;
        }
    }

    if suffix.is_empty() {
        "MomentAudio_Track".to_string()
    } else {
        format!("MomentAudio_{suffix}")
    }
}

/// Returns true if a track title/handler represents Moment's compatibility combined mix track.
pub fn is_all_audio_mix_label(label: &str) -> bool {
    let t = label.trim();
    t.eq_ignore_ascii_case("All Audio") || t.eq_ignore_ascii_case("MomentAudio_All")
}

pub fn find_game_audio_process() -> Option<(String, String, u32)> {
    #[cfg(target_os = "windows")]
    {
        let running = snapshot_processes();
        for &(proc_name, friendly) in GAME_PROCESS_CANDIDATES {
            if let Some((_, pid, _)) = running
                .iter()
                .find(|(r, _, _)| r.eq_ignore_ascii_case(proc_name))
            {
                return Some((proc_name.to_string(), friendly.to_string(), *pid));
            }
        }
    }
    None
}

/// Detect the currently active game process, prioritizing the foreground window's
/// process if multiple known games are open, otherwise falling back to candidate order.
pub fn detect_active_game() -> Option<(String, String, u32)> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };

        let running = snapshot_processes();
        let hwnd = unsafe { GetForegroundWindow() };
        if !hwnd.0.is_null() {
            let mut fg_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut fg_pid));
            }
            if fg_pid != 0 {
                if let Some((proc_name, _, _)) = running.iter().find(|(_, pid, _)| *pid == fg_pid) {
                    if let Some(&(cand, friendly)) = GAME_PROCESS_CANDIDATES
                        .iter()
                        .find(|&&(cand, _)| proc_name.eq_ignore_ascii_case(cand))
                    {
                        return Some((cand.to_string(), friendly.to_string(), fg_pid));
                    }
                }
            }
        }

        for &(proc_name, friendly) in GAME_PROCESS_CANDIDATES {
            if let Some((_, pid, _)) = running
                .iter()
                .find(|(r, _, _)| r.eq_ignore_ascii_case(proc_name))
            {
                return Some((proc_name.to_string(), friendly.to_string(), *pid));
            }
        }
    }
    None
}

pub fn game_icons_dir() -> std::path::PathBuf {
    crate::config::app_data_dir().join("game_icons")
}

pub fn game_icon_slug(game_name: &str) -> String {
    let mut slug = String::with_capacity(game_name.len());
    let mut last_us = true;
    for ch in game_name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_us = false;
        } else if !last_us {
            slug.push('_');
            last_us = true;
        }
    }
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "game".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn cached_game_icon_path(game_name: &str) -> Option<String> {
    let trimmed = game_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = game_icons_dir().join(format!("{}.png", game_icon_slug(trimmed)));
    if path.is_file()
        && std::fs::metadata(&path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        Some(path.to_string_lossy().to_string())
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn get_process_exe_path(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::PWSTR;

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        res.ok()?;
        if len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(target_os = "windows")]
fn extract_exe_icon_rgba(exe_path: &str) -> Option<(u32, u32, Vec<u8>)> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HGDIOBJ, ReleaseDC,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, LR_DEFAULTCOLOR, PrivateExtractIconsW,
    };
    use windows::core::PCWSTR;

    let mut wide: Vec<u16> = exe_path.encode_utf16().collect();
    wide.push(0);

    unsafe {
        let mut hicon = HICON::default();
        if wide.len() <= 260 {
            let mut fixed = [0u16; 260];
            fixed[..wide.len()].copy_from_slice(&wide);
            let mut icons = [HICON::default()];
            let count = PrivateExtractIconsW(
                &fixed,
                0,
                48,
                48,
                Some(&mut icons[..]),
                None,
                LR_DEFAULTCOLOR.0,
            );
            if count > 0 && !icons[0].is_invalid() {
                hicon = icons[0];
            }
        }
        if hicon.is_invalid() {
            let _ = ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut hicon), None, 1);
        }
        if hicon.is_invalid() {
            return None;
        }

        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        let result = (|| -> Option<(u32, u32, Vec<u8>)> {
            if info.hbmColor.is_invalid() {
                return None;
            }
            let mut bmp = BITMAP::default();
            let got = GetObjectW(
                HGDIOBJ(info.hbmColor.0),
                size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut BITMAP as *mut c_void),
            );
            if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 || bmp.bmWidth > 512 || bmp.bmHeight > 512 {
                return None;
            }
            let w = bmp.bmWidth as usize;
            let h = bmp.bmHeight as usize;

            let hdc = GetDC(None);
            if hdc.is_invalid() {
                return None;
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bmp.bmWidth,
                    biHeight: -bmp.bmHeight,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra = vec![0u8; w * h * 4];
            let lines = GetDIBits(
                hdc,
                info.hbmColor,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                let _ = ReleaseDC(None, hdc);
                return None;
            }

            let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
            if !has_alpha {
                if !info.hbmMask.is_invalid() {
                    let mut mask_bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: bmp.bmWidth,
                            biHeight: -bmp.bmHeight,
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut mask = vec![0u8; w * h * 4];
                    let mlines = GetDIBits(
                        hdc,
                        info.hbmMask,
                        0,
                        h as u32,
                        Some(mask.as_mut_ptr() as *mut c_void),
                        &mut mask_bmi,
                        DIB_RGB_COLORS,
                    );
                    if mlines > 0 {
                        for (px, mpx) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                            px[3] = if mpx[0] == 0 { 255 } else { 0 };
                        }
                    } else {
                        for px in bgra.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                    }
                } else {
                    for px in bgra.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                }
            }

            let _ = ReleaseDC(None, hdc);

            // Convert BGRA -> RGBA
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            Some((w as u32, h as u32, bgra))
        })();

        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        let _ = DestroyIcon(hicon);

        result
    }
}

/// Ensure a local PNG icon is cached for `(game_name, pid)` by extracting the icon
/// from the running game executable on Windows.
pub fn ensure_game_icon_for_pid(game_name: &str, pid: u32) -> Option<String> {
    if let Some(existing) = cached_game_icon_path(game_name) {
        return Some(existing);
    }

    #[cfg(target_os = "windows")]
    {
        let exe_path = get_process_exe_path(pid)?;
        let (w, h, rgba) = extract_exe_icon_rgba(&exe_path)?;
        let img = image::RgbaImage::from_raw(w, h, rgba)?;

        let dir = game_icons_dir();
        std::fs::create_dir_all(&dir).ok()?;
        let slug = game_icon_slug(game_name);
        let dest = dir.join(format!("{slug}.png"));
        let tmp = dir.join(format!(".{slug}_{pid}.tmp.png"));
        img.save_with_format(&tmp, image::ImageFormat::Png).ok()?;
        if std::fs::rename(&tmp, &dest).is_err() {
            let _ = std::fs::copy(&tmp, &dest);
            let _ = std::fs::remove_file(&tmp);
        }
        if dest.is_file() {
            return Some(dest.to_string_lossy().to_string());
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = pid;
    }

    None
}

/// Opportunistically cache `.exe` icons for any currently running known games
/// that do not yet have a local PNG cached.
pub fn cache_running_game_icons() {
    #[cfg(target_os = "windows")]
    {
        let running = snapshot_processes();
        let mut cached_games = HashSet::new();
        for &(proc_name, friendly) in GAME_PROCESS_CANDIDATES {
            if cached_games.contains(friendly) {
                continue;
            }
            if let Some((_, pid, _)) = running
                .iter()
                .find(|(r, _, _)| r.eq_ignore_ascii_case(proc_name))
            {
                if cached_game_icon_path(friendly).is_some()
                    || ensure_game_icon_for_pid(friendly, *pid).is_some()
                {
                    cached_games.insert(friendly);
                }
            }
        }
    }
}

fn normalize_game_match_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_space = true;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Fallback detector for older clips whose filename contains a known game name
/// (e.g. clips created with the `{game}` naming token or manually renamed).
pub fn detect_game_from_filename(file_name: &str) -> Option<String> {
    let stem = std::path::Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let norm_stem = normalize_game_match_tokens(stem);
    if norm_stem.is_empty() {
        return None;
    }

    let mut candidates: Vec<(&str, String)> = Vec::new();
    let mut seen = HashSet::new();
    for &(_, friendly) in GAME_PROCESS_CANDIDATES {
        if !seen.insert(friendly) {
            continue;
        }
        let norm = normalize_game_match_tokens(friendly);
        if norm.len() >= 3 {
            candidates.push((friendly, norm));
        }
    }
    // Prefer longest match first (e.g. "Elden Ring Nightreign" before "Elden Ring").
    candidates.sort_by(|a, b| b.1.len().cmp(&a.1.len()));

    let padded_stem = format!(" {norm_stem} ");
    for (friendly, norm) in candidates {
        let needle = format!(" {norm} ");
        if padded_stem.contains(&needle) {
            return Some(friendly.to_string());
        }
    }
    None
}

pub fn list_cpal_audio_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let outputs = host
        .output_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    let inputs = host
        .input_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    (outputs, inputs)
}

#[tauri::command]
pub async fn get_detected_game_audio() -> DetectedGameAudio {
    tauri::async_runtime::spawn_blocking(|| {
        if let Some((proc_name, friendly, pid)) = find_game_audio_process() {
            let _ = ensure_game_icon_for_pid(&friendly, pid);
            DetectedGameAudio {
                found: true,
                label: "Game Audio".to_string(),
                process_name: Some(proc_name),
            }
        } else {
            DetectedGameAudio {
                found: false,
                label: "Game Audio".to_string(),
                process_name: None,
            }
        }
    })
    .await
    .unwrap_or_else(|_| DetectedGameAudio {
        found: false,
        label: "Game Audio".to_string(),
        process_name: None,
    })
}

#[tauri::command]
pub async fn list_audio_apps() -> Vec<AudioAppInfo> {
    #[cfg(not(target_os = "windows"))]
    {
        return Vec::new();
    }

    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            let ps = r#"
Get-Process | Where-Object { $_.MainWindowTitle -ne '' -or $_.ProcessName -match '^(Spotify|Discord|DiscordCanary|DiscordPTB|chrome|msedge|firefox|brave|vlc|obs64|steam)$' } |
Sort-Object { $_.MainWindowHandle -eq 0 }, ProcessName |
ForEach-Object { "$($_.ProcessName)|$($_.Id)" }
"#;
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-Command", ps])
                .creation_flags(CREATE_NO_WINDOW);

            let Ok(out) = cmd.output() else {
                return Vec::new();
            };
            if !out.status.success() {
                return Vec::new();
            }

            let mut seen = HashSet::new();
            let mut apps = Vec::new();
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut parts = line.trim().splitn(2, '|');
                let Some(proc_name) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let Some(pid) = parts.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
                    continue;
                };
                let key = proc_name.to_lowercase();
                if key == "moment" || key == "explorer" || key == "textinputhost" || !seen.insert(key) {
                    continue;
                }
                apps.push(AudioAppInfo {
                    id: format!("app:{proc_name}"),
                    name: proc_name.to_string(),
                    process_name: proc_name.to_string(),
                    pid,
                });
            }
            apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            apps
        })
        .await
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        dedupe_game_root_pids, dedupe_process_root_pids, format_moment_audio_track_name,
        is_all_audio_mix_label,
    };

    #[test]
    fn dedupes_valorant_parent_and_shipping_child() {
        let procs = vec![
            ("RiotClientServices".to_string(), 100, 1),
            ("VALORANT".to_string(), 200, 100),
            ("VALORANT-Win64-Shipping".to_string(), 300, 200),
        ];
        assert_eq!(dedupe_game_root_pids(&procs), vec![200]);
    }

    #[test]
    fn dedupes_grandchild_through_non_game_helper() {
        let procs = vec![
            ("VALORANT".to_string(), 200, 100),
            ("UnrealCEFSubProcess".to_string(), 250, 200),
            ("VALORANT-Win64-Shipping".to_string(), 300, 250),
        ];
        assert_eq!(dedupe_game_root_pids(&procs), vec![200]);
    }

    #[test]
    fn keeps_independent_games_separate() {
        let procs = vec![
            ("explorer".to_string(), 10, 1),
            ("cs2".to_string(), 400, 10),
            ("RobloxPlayerBeta".to_string(), 500, 10),
            ("RobloxPlayerBeta".to_string(), 501, 500),
        ];
        assert_eq!(dedupe_game_root_pids(&procs), vec![400, 500]);
    }

    #[test]
    fn handles_pid_cycles_without_hanging() {
        let procs = vec![
            ("cs2".to_string(), 10, 20),
            ("helper".to_string(), 20, 10),
        ];
        assert_eq!(dedupe_game_root_pids(&procs), vec![10]);
    }

    #[test]
    fn captures_all_independent_roots_for_multi_process_apps() {
        let procs = vec![
            ("explorer".to_string(), 10, 1),
            // Background/crashpad helper root + main browser root + audio child
            ("brave".to_string(), 100, 10),
            ("brave".to_string(), 200, 10),
            ("brave".to_string(), 201, 200),
            ("brave".to_string(), 202, 200),
        ];
        assert_eq!(dedupe_process_root_pids(&procs, "brave"), vec![100, 200]);
    }

    #[test]
    fn formats_moment_audio_track_names_cleanly() {
        assert_eq!(format_moment_audio_track_name("brave"), "MomentAudio_Brave");
        assert_eq!(format_moment_audio_track_name("Discord"), "MomentAudio_Discord");
        assert_eq!(format_moment_audio_track_name("Desktop Audio"), "MomentAudio_Desktop");
        assert_eq!(format_moment_audio_track_name("Game Audio"), "MomentAudio_Game");
        assert_eq!(format_moment_audio_track_name("Microphone"), "MomentAudio_Microphone");
        assert_eq!(format_moment_audio_track_name("All Audio"), "MomentAudio_All");
        assert_eq!(
            format_moment_audio_track_name("MomentAudio_Brave"),
            "MomentAudio_Brave"
        );
        assert!(is_all_audio_mix_label("All Audio"));
        assert!(is_all_audio_mix_label("MomentAudio_All"));
        assert!(!is_all_audio_mix_label("MomentAudio_Brave"));
    }
}
