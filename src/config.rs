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
    pub fn logs_dir(&self) -> PathBuf {
        self.base.join("logs")
    }
    /// Persistent diagnosis log for GUI startup failures.
    pub fn startup_log(&self) -> PathBuf {
        self.logs_dir().join("startup.log")
    }
    /// Stderr captured from the PowerShell AWCC bridge across startup attempts.
    pub fn bridge_stderr_log(&self) -> PathBuf {
        self.logs_dir().join("awcc-bridge-stderr.log")
    }
    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.base)?;
        fs::create_dir_all(self.telemetry_dir())?;
        fs::create_dir_all(self.exports_dir())?;
        fs::create_dir_all(self.logs_dir())?;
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
    /// Apply the NVIDIA driver clock offsets when G mode is engaged.
    pub gpu_tuning: bool,
    pub gpu_core_mhz: i32,
    pub gpu_mem_mhz: i32,
    pub telemetry_log: bool,
    pub poll_ms: u64,
    pub game_processes: Vec<String>,
    /// The title-bar close button hides to the notification area instead of quitting.
    pub close_to_tray: bool,
    /// A context change has to stay stable for this long before auto mode acts.
    pub auto_delay_ms: u64,
    /// Persisted palette key (`cool`, `crimson`, `ember`).
    pub theme: String,
    /// Background memory pressure cleaning (local preference, not exported).
    pub memory_auto: bool,
    pub memory_threshold: u8,
    pub memory_interval_min: u32,
    /// Scope bit mask; see `crate::memory::MASK_*`.
    pub memory_mask: u8,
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
            curve_name: "正常".into(),
            power_tuning: ScenarioId::Balanced.power().unwrap_or_default(),
            gpu_tuning: true,
            gpu_core_mhz: GPU_DEFAULT_CORE_MHZ,
            gpu_mem_mhz: GPU_DEFAULT_MEM_MHZ,
            telemetry_log: true,
            poll_ms: 1000,
            close_to_tray: true,
            auto_delay_ms: 3000,
            theme: "cool".into(),
            memory_auto: false,
            memory_threshold: crate::memory::DEFAULT_MEMORY_THRESHOLD,
            memory_interval_min: crate::memory::DEFAULT_MEMORY_INTERVAL_MIN,
            memory_mask: crate::memory::MASK_DEFAULT,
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

pub fn normalize_theme(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "crimson" | "redblue" | "red-blue" | "赤焰蓝" | "红蓝" => "crimson".into(),
        "ember" | "orangeblue" | "orange-blue" | "熔橙蓝" | "橙蓝" => "ember".into(),
        _ => "cool".into(),
    }
}

impl Config {
    pub fn load(paths: &AppPaths) -> Self {
        let Ok(text) = fs::read_to_string(paths.config()) else {
            return Self::default();
        };
        Self::parse_text(&text)
    }

    fn parse_text(text: &str) -> Self {
        let mut cfg = Self::default();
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
        if let Some(v) = kv.get("close_to_tray") {
            cfg.close_to_tray = parse_bool(v);
        }
        if let Some(v) = kv.get("theme") {
            cfg.theme = normalize_theme(v);
        }
        if let Some(v) = kv.get("memory_auto") {
            cfg.memory_auto = parse_bool(v);
        }
        if let Some(v) = kv
            .get("memory_threshold")
            .and_then(|v| v.parse::<u16>().ok())
        {
            // Clamp before narrowing: 300 must become 95, not (300 as u8) = 44.
            cfg.memory_threshold = v.clamp(
                crate::memory::MEMORY_THRESHOLD_MIN as u16,
                crate::memory::MEMORY_THRESHOLD_MAX as u16,
            ) as u8;
        }
        if let Some(v) = kv
            .get("memory_interval_min")
            .and_then(|v| v.parse::<u32>().ok())
        {
            cfg.memory_interval_min = v.clamp(
                crate::memory::MEMORY_INTERVAL_MIN,
                crate::memory::MEMORY_INTERVAL_MAX,
            );
        }
        if let Some(v) = kv.get("memory_mask").and_then(|v| v.parse::<u16>().ok()) {
            let mask = v & 0xff;
            if mask != 0 {
                cfg.memory_mask = mask as u8;
            }
        }
        if let Some(v) = kv.get("auto_delay_ms").and_then(|v| v.parse::<u64>().ok()) {
            cfg.auto_delay_ms = v.clamp(500, 30_000);
        }
        if let Some(v) = kv.get("fan_mode").and_then(|v| FanMode::parse(v)) {
            cfg.fan_mode = v;
        }
        if let Some(v) = kv.get("gpu_tuning") {
            cfg.gpu_tuning = parse_bool(v);
        }
        if let Some(v) = kv.get("gpu_core_mhz").and_then(|v| v.parse::<i32>().ok()) {
            cfg.gpu_core_mhz = v.clamp(GPU_CORE_MIN_MHZ, GPU_CORE_MAX_MHZ);
        }
        if let Some(v) = kv.get("gpu_mem_mhz").and_then(|v| v.parse::<i32>().ok()) {
            cfg.gpu_mem_mhz = v.clamp(GPU_MEM_MIN_MHZ, GPU_MEM_MAX_MHZ);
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
        // "均衡" was the old label of the same balanced six-point curve.
        if cfg.curve_name == "均衡" && cfg.curve == CURVE_BALANCED {
            cfg.curve_name = "正常".into();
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

    fn to_text(&self, preset: bool) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let curve: Vec<String> = self.curve.iter().map(|v| v.to_string()).collect();
        let header = if preset {
            "# GaleDeck preset v1\npreset_version=1\n"
        } else {
            "# GaleDeck configuration v7\n"
        };
        let theme_line = if preset {
            String::new()
        } else {
            format!("theme={}\n", normalize_theme(&self.theme))
        };
        // Memory policy is a machine-local preference like telemetry; a tuning
        // preset must never opt someone into background memory cleanup.
        let memory_lines = if preset {
            String::new()
        } else {
            format!(
                "memory_auto={}\nmemory_threshold={}\nmemory_interval_min={}\nmemory_mask={}\n",
                b(self.memory_auto),
                self.memory_threshold,
                self.memory_interval_min,
                self.memory_mask
            )
        };
        format!(
            "{header}{theme_line}{memory_lines}auto_enabled={}\nauto_game={}\nauto_battery={}\nauto_delay_ms={}\npower_link={}\ntelemetry_log={}\nclose_to_tray={}\n\
 fan_mode={}\ngpu_tuning={}\ngpu_core_mhz={}\ngpu_mem_mhz={}\nmanual_cpu={}\nmanual_gpu={}\ncurve={}\ncurve_name={}\npoll_ms={}\n\
game_processes={}\n\
power_boost_ac={}\npower_boost_dc={}\npower_epp_ac={}\npower_epp_dc={}\npower_max_ac={}\npower_max_dc={}\n",
            b(self.auto_enabled),
            b(self.auto_game),
            b(self.auto_battery),
            self.auto_delay_ms,
            b(self.power_link),
            b(self.telemetry_log),
            b(self.close_to_tray),
            self.fan_mode.key(),
            b(self.gpu_tuning),
            self.gpu_core_mhz,
            self.gpu_mem_mhz,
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
        )
    }

    pub fn save(&self, paths: &AppPaths) -> Result<(), String> {
        paths.ensure().map_err(|e| e.to_string())?;
        write_atomic(&paths.config(), self.to_text(false).as_bytes())
    }

    /// Portable, versioned snapshot of preferences and tuning values. No hardware
    /// baseline or machine-specific rollback journal is included.
    pub fn export_preset(&self, path: &Path) -> Result<(), String> {
        write_atomic(path, self.to_text(true).as_bytes())
    }

    pub fn import_preset(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("读取预设失败：{e}"))?;
        if !text
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("# GaleDeck preset v1")
        {
            return Err("这不是 GaleDeck v1 预设文件；请选择由 GaleDeck 导出的 .ini".into());
        }
        let kv = parse_kv(&text);
        if kv.get("preset_version").map(String::as_str) != Some("1") {
            return Err("预设版本不受支持，需要 preset_version=1".into());
        }
        // A tuning file must carry the core keys rather than silently importing
        // an unrelated or truncated INI as defaults.
        for required in [
            "fan_mode",
            "curve",
            "manual_cpu",
            "manual_gpu",
            "power_epp_ac",
        ] {
            if !kv.contains_key(required) {
                return Err(format!("预设不完整，缺少字段 {required}"));
            }
        }
        let mut parsed = Self::parse_text(&text);
        if parsed.curve.len() != CURVE_TEMPS.len() {
            return Err("预设曲线必须包含 6 个温控节点".into());
        }
        // v0.3 presets predate GPU tuning. Importing an old tuning file must
        // not opt the user into overclocking merely because the new fields
        // are absent; new exports always carry their GPU preferences.
        if !kv.contains_key("gpu_tuning") {
            parsed.gpu_tuning = false;
            parsed.gpu_core_mhz = 0;
            parsed.gpu_mem_mhz = 0;
        }
        Ok(parsed)
    }

    /// Add a foreground executable name. Only a basename is stored; the
    /// comparison is case-insensitive and never matches a path or window title.
    pub fn add_game(&mut self, name: &str) -> Result<String, String> {
        let cleaned = name.trim().trim_matches('"');
        let base = cleaned.rsplit(['\\', '/']).next().unwrap_or("").trim();
        if base.is_empty() || base.len() > 120 || base.contains([',', '\r', '\n', '=']) {
            return Err("进程名需为不含逗号、等号或换行的可执行文件名，例如 game.exe".into());
        }
        if !base.to_ascii_lowercase().ends_with(".exe") {
            return Err("请填写完整进程名并以 .exe 结尾，例如 game.exe".into());
        }
        if self
            .game_processes
            .iter()
            .any(|x| x.eq_ignore_ascii_case(base))
        {
            return Err(format!("{base} 已在游戏名单中"));
        }
        self.game_processes.push(base.to_string());
        Ok(base.to_string())
    }

    pub fn remove_game(&mut self, name: &str) -> Result<String, String> {
        let target = name.trim().trim_matches('"');
        let Some(pos) = self
            .game_processes
            .iter()
            .position(|x| x.eq_ignore_ascii_case(target))
        else {
            return Err(format!("游戏名单中没有 {target}"));
        };
        Ok(self.game_processes.remove(pos))
    }
}

#[derive(Clone, Debug)]
pub struct Rollback {
    pub profile_id: u32,
    pub fan_boost: Vec<(u8, u8)>,
    pub power: PowerSettings,
    pub power_valid: bool,
    /// Captured from NVML before the first GPU offset change.
    pub gpu_valid: bool,
    pub gpu_core_offset_mhz: i32,
    pub gpu_mem_offset_mhz: i32,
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
            gpu_valid: parse_bool(kv.get("gpu_valid").map(String::as_str).unwrap_or("0")),
            gpu_core_offset_mhz: kv
                .get("gpu_core_offset_mhz")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            gpu_mem_offset_mhz: kv
                .get("gpu_mem_offset_mhz")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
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
profile_id={}\nfan_boost={}\npower_valid={}\nboost_ac={}\nboost_dc={}\nepp_ac={}\nepp_dc={}\nmax_ac={}\nmax_dc={}\ngpu_valid={}\ngpu_core_offset_mhz={}\ngpu_mem_offset_mhz={}\n",
            self.profile_id,
            fans.join(","),
            if self.power_valid { "1" } else { "0" },
            self.power.boost_ac,
            self.power.boost_dc,
            self.power.epp_ac,
            self.power.epp_dc,
            self.power.max_ac,
            self.power.max_dc,
            if self.gpu_valid { "1" } else { "0" },
            self.gpu_core_offset_mhz,
            self.gpu_mem_offset_mhz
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_preset_import_does_not_enable_gpu_tuning() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "galedeck-legacy-preset-{}-{}.ini",
                std::process::id(),
                unix_ms()
            ));
        let legacy = "# GaleDeck preset v1\npreset_version=1\nfan_mode=firmware\n\
                      curve=32,36,44,58,78,100\nmanual_cpu=60\nmanual_gpu=60\npower_epp_ac=25\n";
        fs::write(&path, legacy).unwrap();
        let imported = Config::import_preset(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(!imported.gpu_tuning);
        assert_eq!(imported.gpu_core_mhz, 0);
        assert_eq!(imported.gpu_mem_mhz, 0);
        fs::write(&path, Config::default().to_text(true)).unwrap();
        let current = Config::import_preset(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(current.gpu_tuning);
        assert_eq!(current.gpu_core_mhz, GPU_DEFAULT_CORE_MHZ);
        assert_eq!(current.gpu_mem_mhz, GPU_DEFAULT_MEM_MHZ);
    }

    #[test]
    fn ensure_creates_dedicated_logs_directory() {
        let base = std::env::temp_dir().join(format!(
            "galedeck-paths-test-{}-{}",
            std::process::id(),
            unix_ms()
        ));
        let paths = AppPaths::from_base(base.clone());
        paths.ensure().unwrap();
        assert!(paths.logs_dir().is_dir());
        assert_eq!(paths.startup_log(), paths.logs_dir().join("startup.log"));
        assert_eq!(
            paths.bridge_stderr_log(),
            paths.logs_dir().join("awcc-bridge-stderr.log")
        );
        let _ = fs::remove_dir_all(base);
    }
    #[test]
    fn memory_policy_config_clamps_before_narrowing_and_stays_out_of_presets() {
        let parsed = Config::parse_text(
            "memory_auto=1\nmemory_threshold=300\nmemory_interval_min=9999\nmemory_mask=255\n",
        );
        assert!(parsed.memory_auto);
        assert_eq!(parsed.memory_threshold, 95);
        assert_eq!(parsed.memory_interval_min, 1440);
        assert_eq!(parsed.memory_mask, 0xff);
        assert_eq!(
            Config::parse_text("memory_threshold=5\n").memory_threshold,
            60
        );
        // A tuning preset carries neither machine-local memory policy nor opt-in state.
        let preset = Config::default().to_text(true);
        assert!(!preset.contains("memory_auto="));
        assert!(!preset.contains("memory_threshold="));
        assert!(!preset.contains("memory_interval_min="));
        assert!(!preset.contains("memory_mask="));
        assert!(Config::default().to_text(false).contains("memory_mask=231"));
    }
}
