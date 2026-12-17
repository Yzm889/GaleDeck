//! Zero-dependency configuration, rollback journal and path helpers.

use crate::domain::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub base: PathBuf,
}

impl AppPaths {
    pub fn default_dir() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir())
            .join("GaleDeck");
        Self { base }
    }
    pub fn from_base(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }
    pub fn config(&self) -> PathBuf {
        self.base.join("config.ini")
    }
    pub fn rollback(&self) -> PathBuf {
        self.base.join("rollback.ini")
    }
    pub fn telemetry_dir(&self) -> PathBuf {
        self.base.join("telemetry")
    }
    pub fn exports_dir(&self) -> PathBuf {
        self.base.join("exports")
    }
    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.base)?;
        fs::create_dir_all(self.telemetry_dir())?;
        fs::create_dir_all(self.exports_dir())?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub auto_enabled: bool,
    pub auto_game: bool,
    pub auto_battery: bool,
    pub power_link: bool,
    pub fan_mode: FanMode,
    pub manual_cpu: u8,
    pub manual_gpu: u8,
    pub curve: Vec<u8>,
    pub curve_name: String,
    pub power_tuning: PowerSettings,
    pub telemetry_log: bool,
    pub poll_ms: u64,
    pub game_processes: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_enabled: false,
            auto_game: true,
            auto_battery: true,
            power_link: true,
            fan_mode: FanMode::Firmware,
            manual_cpu: 60,
            manual_gpu: 60,
            curve: CURVE_BALANCED.to_vec(),
            curve_name: "均衡".into(),
            power_tuning: ScenarioId::Balanced.power().unwrap_or_default(),
            telemetry_log: true,
            poll_ms: 1000,
            game_processes: [
                "Cyberpunk2077.exe",
                "GTA5.exe",
                "eldenring.exe",
                "cs2.exe",
                "valorant.exe",
                "League of Legends.exe",
                "ForzaHorizon5.exe",
                "BlackMythWukong.exe",
                "DeltaForceClient-Win64-Shipping.exe",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        }
    }
}

impl Config {
    pub fn load(paths: &AppPaths) -> Self {
        let mut cfg = Self::default();
        let Ok(text) = fs::read_to_string(paths.config()) else {
            return cfg;
        };
        let kv = parse_kv(&text);
        if let Some(v) = kv.get("auto_enabled") {
            cfg.auto_enabled = parse_bool(v);
        }
        if let Some(v) = kv.get("auto_game") {
            cfg.auto_game = parse_bool(v);
        }
        if let Some(v) = kv.get("auto_battery") {
            cfg.auto_battery = parse_bool(v);
        }
        if let Some(v) = kv.get("power_link") {
            cfg.power_link = parse_bool(v);
        }
        if let Some(v) = kv.get("telemetry_log") {
            cfg.telemetry_log = parse_bool(v);
        }
        if let Some(v) = kv.get("fan_mode").and_then(|v| FanMode::parse(v)) {
            cfg.fan_mode = v;
        }
        if let Some(v) = kv.get("manual_cpu").and_then(|v| v.parse::<u16>().ok()) {
            cfg.manual_cpu = (v as u8).clamp(MIN_USER_FAN, 100);
        }
        if let Some(v) = kv.get("manual_gpu").and_then(|v| v.parse::<u16>().ok()) {
            cfg.manual_gpu = (v as u8).clamp(MIN_USER_FAN, 100);
        }
        if let Some(v) = kv.get("curve") {
            let curve: Vec<u8> = v
                .split(',')
                .filter_map(|x| x.trim().parse::<u16>().ok())
                .map(|x| x as u8)
                .collect();
            if curve.len() == CURVE_TEMPS.len() {
                cfg.curve = curve
                    .into_iter()
                    .map(|d| d.clamp(MIN_USER_FAN, 100))
                    .collect();
            }
        }
        if let Some(v) = kv.get("curve_name") {
            cfg.curve_name = v.clone();
        }
        if let Some(v) = kv.get("poll_ms").and_then(|v| v.parse::<u64>().ok()) {
            cfg.poll_ms = v.clamp(500, 5000);
        }
        if let Some(v) = kv.get("game_processes") {
            cfg.game_processes = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        let p = &mut cfg.power_tuning;
        if let Some(v) = kv.get("power_boost_ac").and_then(|v| v.parse::<u32>().ok()) {
            p.boost_ac = v;
        }
        if let Some(v) = kv.get("power_boost_dc").and_then(|v| v.parse::<u32>().ok()) {
            p.boost_dc = v;
        }
        if let Some(v) = kv.get("power_epp_ac").and_then(|v| v.parse::<u32>().ok()) {
            p.epp_ac = v;
        }
        if let Some(v) = kv.get("power_epp_dc").and_then(|v| v.parse::<u32>().ok()) {
            p.epp_dc = v;
        }
        if let Some(v) = kv.get("power_max_ac").and_then(|v| v.parse::<u32>().ok()) {
            p.max_ac = v;
        }
        if let Some(v) = kv.get("power_max_dc").and_then(|v| v.parse::<u32>().ok()) {
            p.max_dc = v;
        }
        *p = p.clone().clamped();
        cfg
    }

    pub fn save(&self, paths: &AppPaths) -> Result<(), String> {
        paths.ensure().map_err(|e| e.to_string())?;
        let b = |v: bool| if v { "1" } else { "0" };
        let curve: Vec<String> = self.curve.iter().map(|v| v.to_string()).collect();
        let text = format!(
            "# GaleDeck configuration\n\
auto_enabled={}\nauto_game={}\nauto_battery={}\npower_link={}\ntelemetry_log={}\n\
fan_mode={}\nmanual_cpu={}\nmanual_gpu={}\ncurve={}\ncurve_name={}\npoll_ms={}\n\
game_processes={}\n\
power_boost_ac={}\npower_boost_dc={}\npower_epp_ac={}\npower_epp_dc={}\npower_max_ac={}\npower_max_dc={}\n",
            b(self.auto_enabled),
            b(self.auto_game),
            b(self.auto_battery),
            b(self.power_link),
            b(self.telemetry_log),
            self.fan_mode.key(),
            self.manual_cpu,
            self.manual_gpu,
            curve.join(","),
            self.curve_name,
            self.poll_ms,
            self.game_processes.join(","),
            self.power_tuning.boost_ac,
            self.power_tuning.boost_dc,
            self.power_tuning.epp_ac,
            self.power_tuning.epp_dc,
            self.power_tuning.max_ac,
            self.power_tuning.max_dc,
        );
        write_atomic(&paths.config(), text.as_bytes())
    }
}

#[derive(Clone, Debug)]
pub struct Rollback {
    pub profile_id: u32,
    pub fan_boost: Vec<(u8, u8)>,
    pub power: PowerSettings,
    pub power_valid: bool,
}

impl Rollback {
    pub fn load(paths: &AppPaths) -> Option<Self> {
        let text = fs::read_to_string(paths.rollback()).ok()?;
        let kv = parse_kv(&text);
        let profile_id = kv.get("profile_id")?.parse().ok()?;
        let fan_boost = kv
            .get("fan_boost")
            .map(|v| {
                v.split(',')
                    .filter_map(|pair| {
                        let (a, b) = pair.split_once(':')?;
                        Some((a.parse().ok()?, b.parse().ok()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let g = |k: &str| kv.get(k).and_then(|v| v.parse().ok()).unwrap_or(0);
        let power = PowerSettings {
            boost_ac: g("boost_ac"),
            boost_dc: g("boost_dc"),
            epp_ac: g("epp_ac"),
            epp_dc: g("epp_dc"),
            max_ac: g("max_ac"),
            max_dc: g("max_dc"),
        };
        Some(Self {
            profile_id,
            fan_boost,
            power,
            power_valid: parse_bool(kv.get("power_valid").map(String::as_str).unwrap_or("0")),
        })
    }
    pub fn save(&self, paths: &AppPaths) -> Result<(), String> {
        paths.ensure().map_err(|e| e.to_string())?;
        let fans: Vec<String> = self
            .fan_boost
            .iter()
            .map(|(id, duty)| format!("{id}:{duty}"))
            .collect();
        let text = format!(
            "# Original state captured by GaleDeck before its first change.\n\
profile_id={}\nfan_boost={}\npower_valid={}\nboost_ac={}\nboost_dc={}\nepp_ac={}\nepp_dc={}\nmax_ac={}\nmax_dc={}\n",
            self.profile_id,
            fans.join(","),
            if self.power_valid { "1" } else { "0" },
            self.power.boost_ac,
            self.power.boost_dc,
            self.power.epp_ac,
            self.power.epp_dc,
            self.power.max_ac,
            self.power.max_dc
        );
        write_atomic(&paths.rollback(), text.as_bytes())
    }
    pub fn remove(paths: &AppPaths) {
        let _ = fs::remove_file(paths.rollback());
    }
}

fn parse_kv(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn parse_bool(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Local timestamp pieces: (YYYY-MM-DD, HH:MM:SS, HH:MM:SS.mmm).
pub fn local_times() -> (String, String, String) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let st = GetLocalTime();
        (
            format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
            format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond),
            format!(
                "{:02}:{:02}:{:02}.{:03}",
                st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
            ),
        )
    }
    #[cfg(not(windows))]
    {
        let secs = unix_ms() / 1000;
        (
            "1970-01-01".into(),
            format!(
                "{:02}:{:02}:{:02}",
                (secs / 3600) % 24,
                (secs / 60) % 60,
                secs % 60
            ),
            format!("{}", secs % 86400),
        )
    }
}
