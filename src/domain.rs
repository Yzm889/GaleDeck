//! Shared, platform-neutral data model for GaleDeck.

use crate::memory::MemoryStatus;
use crate::policy::ControlMode;
use std::fmt;

pub const BALANCED_PROFILE: u32 = 0xA0;
pub const BALANCED_PERF_PROFILE: u32 = 0xA1;
pub const QUIET_PROFILE: u32 = 0xA3;
pub const POWER_SAVER_PROFILE: u32 = 0xA5;
pub const G_MODE_PROFILE: u32 = 0xAB;
pub const CUSTOM_PROFILE: u32 = 0x00;
pub const MIN_USER_FAN: u8 = 30;
pub const FAILSAFE_TEMP_C: f32 = 92.0;
/// Conservative user-facing limits for NVIDIA's per-device clock offsets.
/// The driver still validates each request against the actual GPU limits.
pub const GPU_CORE_MIN_MHZ: i32 = -100;
pub const GPU_CORE_MAX_MHZ: i32 = 200;
pub const GPU_MEM_MIN_MHZ: i32 = -200;
pub const GPU_MEM_MAX_MHZ: i32 = 600;
pub const GPU_DEFAULT_CORE_MHZ: i32 = 120;
pub const GPU_DEFAULT_MEM_MHZ: i32 = 300;

/// Fixed temperature axis of the fan curve editor (°C).
pub const CURVE_TEMPS: [f32; 6] = [40.0, 52.0, 64.0, 76.0, 86.0, 96.0];
pub const CURVE_QUIET: [u8; 6] = [30, 32, 36, 42, 58, 86];
pub const CURVE_BALANCED: [u8; 6] = [32, 36, 44, 58, 78, 100];
pub const CURVE_PERFORMANCE: [u8; 6] = [45, 52, 64, 80, 94, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ScenarioId {
    GMode,
    #[default]
    Balanced,
    Quiet,
    Smart,
    Manual,
    Custom,
}

impl ScenarioId {
    pub const ALL: [ScenarioId; 5] = [
        ScenarioId::Quiet,
        ScenarioId::Balanced,
        ScenarioId::GMode,
        ScenarioId::Smart,
        ScenarioId::Manual,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::GMode => "gmode",
            Self::Balanced => "balanced",
            Self::Quiet => "quiet",
            Self::Smart => "smart",
            Self::Manual => "manual",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gmode" | "g-mode" | "g mode" | "g" | "turbo" | "极速" | "g模式" => {
                Some(Self::GMode)
            }
            "balanced" | "balance" | "normal" | "均衡" | "正常" => Some(Self::Balanced),
            "quiet" | "silent" | "静音" => Some(Self::Quiet),
            // Old saver/battery shortcuts select the replacement adaptive
            // profile so existing presets and command lines keep working.
            "smart" | "auto" | "saver" | "battery" | "智能" | "智能模式" | "续航" => {
                Some(Self::Smart)
            }
            "manual" | "手动" | "手动模式" => Some(Self::Manual),
            "custom" | "自定义" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GMode => "G 模式",
            Self::Balanced => "均衡",
            Self::Quiet => "静音",
            Self::Smart => "自动",
            Self::Manual => "手动模式",
            Self::Custom => "自定义",
        }
    }

    pub fn english(self) -> &'static str {
        match self {
            Self::GMode => "G MODE",
            Self::Balanced => "NORMAL",
            Self::Quiet => "QUIET",
            Self::Smart => "AUTO",
            Self::Manual => "MANUAL",
            Self::Custom => "CUSTOM",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Self::GMode => "双风扇满转，CPU/GPU 协同调校",
            Self::Balanced => "日常办公与娱乐的平衡，性能与噪声兼顾",
            Self::Quiet => "压低睿频与噪声，适合办公、影音与夜间",
            Self::Smart => "按负载、温度与电源自动升降档，手动选择立即锁定",
            Self::Manual => "自定双风扇转速，温度保护仍然生效",
            Self::Custom => "兼容旧配置的内部模式",
        }
    }

    /// Dell Thermal_Control profile id, resolved against probed capabilities.
    pub fn awcc_profile(self, caps: &DeviceCapabilities) -> Option<u32> {
        match self {
            // GaleDeck's G profile uses Dell's Custom thermal table (0x00)
            // plus active dual-fan 100% writes. The firmware G-mode table
            // (0xAB) is intentionally not the effective runtime profile: on
            // affected G-series units it does not reliably hold both fans at
            // full speed. `caps.gmode_profile` remains capability metadata.
            Self::GMode | Self::Smart | Self::Manual => Some(CUSTOM_PROFILE),
            Self::Balanced => Some(caps.balanced_profile),
            Self::Quiet => caps
                .find_profile(&[QUIET_PROFILE])
                .or(Some(caps.balanced_profile)),
            Self::Custom => None,
        }
    }

    pub fn power(self) -> Option<PowerSettings> {
        Some(match self {
            Self::GMode => PowerSettings {
                boost_ac: 5,
                boost_dc: 2,
                epp_ac: 0,
                epp_dc: 25,
                max_ac: 100,
                max_dc: 100,
            },
            Self::Balanced => PowerSettings {
                boost_ac: 2,
                boost_dc: 2,
                epp_ac: 25,
                epp_dc: 50,
                max_ac: 100,
                max_dc: 100,
            },
            Self::Quiet => PowerSettings {
                boost_ac: 0,
                boost_dc: 0,
                epp_ac: 55,
                epp_dc: 75,
                max_ac: 82,
                max_dc: 72,
            },
            // Smart starts in its daily tier; sustained high load may promote
            // it to the G performance policy. Manual never overclocks.
            Self::Smart | Self::Manual => Self::Balanced.power().unwrap_or_default(),
            Self::Custom => return None,
        })
    }
}

impl fmt::Display for ScenarioId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct GpuOffsets {
    /// Per-device core-clock offset in MHz, relative to the stock V/F curve.
    pub core_mhz: i32,
    /// Per-device memory transfer-rate offset in MHz.
    pub mem_mhz: i32,
}

/// Driver-backed GPU tuning state, included in every telemetry snapshot.
#[derive(Clone, Debug)]
pub struct GpuTuning {
    pub supported: bool,
    /// Current offsets read back from the driver.
    pub current: GpuOffsets,
    /// User's saved preference; enabled means G mode should apply the offsets.
    pub enabled: bool,
    /// Last successfully applied offsets are active (not merely requested).
    pub applied: bool,
    pub requested: GpuOffsets,
    pub error: Option<String>,
}

impl Default for GpuTuning {
    fn default() -> Self {
        Self {
            supported: false,
            current: GpuOffsets::default(),
            enabled: true,
            applied: false,
            requested: GpuOffsets {
                core_mhz: GPU_DEFAULT_CORE_MHZ,
                mem_mhz: GPU_DEFAULT_MEM_MHZ,
            },
            error: None,
        }
    }
}

/// UI/telemetry projection of the adaptive Smart scenario. The deterministic
/// controller lives in `crate::smart`.
#[derive(Clone, Debug, Default)]
pub struct SmartStatus {
    /// Exponentially smoothed demand (max of CPU/GPU utilisation, 0–100).
    pub load_pct: f32,
    /// Load-driven fan floor before the temperature curve is applied.
    pub feedforward_pct: u8,
    /// Sustained high load promoted CPU/GPU tuning to the performance tier.
    pub performance: bool,
    /// High-load confirmation or thermal retreat is in progress.
    pub waiting: bool,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FanMode {
    #[default]
    Firmware,
    Adaptive,
    Manual,
    /// Custom thermal profile with both fans actively refreshed at 100%.
    Extreme,
}

impl FanMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Firmware => "firmware",
            Self::Adaptive => "smart",
            Self::Manual => "manual",
            Self::Extreme => "extreme",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "firmware" | "auto" | "固件" => Some(Self::Firmware),
            "smart" | "adaptive" | "curve" | "智能" | "曲线" => Some(Self::Adaptive),
            "manual" | "fixed" | "手动" => Some(Self::Manual),
            "extreme" | "gmode" | "g-mode" | "g" => Some(Self::Extreme),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Firmware => "固件托管",
            Self::Adaptive => "智能闭环",
            Self::Manual => "手动定速",
            Self::Extreme => "G 模式满转",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PowerSettings {
    /// PERFBOOSTMODE: 0 disabled, 1 enabled, 2 aggressive, 3 efficient, 5 aggressive-at-guaranteed.
    pub boost_ac: u32,
    pub boost_dc: u32,
    /// Energy Performance Preference: 0 = performance, 100 = efficiency.
    pub epp_ac: u32,
    pub epp_dc: u32,
    /// Processor maximum frequency cap in percent.
    pub max_ac: u32,
    pub max_dc: u32,
}

impl PowerSettings {
    pub fn clamped(mut self) -> Self {
        self.boost_ac = self.boost_ac.min(6);
        self.boost_dc = self.boost_dc.min(6);
        self.epp_ac = self.epp_ac.min(100);
        self.epp_dc = self.epp_dc.min(100);
        self.max_ac = self.max_ac.clamp(25, 100);
        self.max_dc = self.max_dc.clamp(25, 100);
        self
    }

    pub fn summary_boost(&self) -> &'static str {
        boost_name(self.boost_ac)
    }
}

pub fn boost_name(v: u32) -> &'static str {
    match v {
        0 => "关闭",
        1 => "启用",
        2 => "标准激进",
        3 => "高效",
        4 => "高效积极",
        5 => "极速激进",
        6 => "高效保障",
        _ => "未知",
    }
}

/// Interpolate a fan curve duty for a temperature. Duties are clamped to 30–100%.
pub fn eval_curve(duties: &[u8], temp: f32) -> u8 {
    if duties.len() != CURVE_TEMPS.len() {
        return 100;
    }
    let d = |i: usize| duties[i].clamp(MIN_USER_FAN, 100) as f32;
    if !temp.is_finite() || temp <= CURVE_TEMPS[0] {
        return d(0) as u8;
    }
    let last = CURVE_TEMPS.len() - 1;
    if temp >= CURVE_TEMPS[last] {
        return d(last) as u8;
    }
    for i in 0..last {
        if temp <= CURVE_TEMPS[i + 1] {
            let t = (temp - CURVE_TEMPS[i]) / (CURVE_TEMPS[i + 1] - CURVE_TEMPS[i]);
            return (d(i) + (d(i + 1) - d(i)) * t).round().clamp(30.0, 100.0) as u8;
        }
    }
    d(last) as u8
}

#[derive(Clone, Debug)]
pub struct FanInfo {
    pub id: u8,
    pub label: String,
    /// Sensor id linked to this fan by GetFanSensors, if advertised by firmware.
    pub sensor_temp_id: Option<u32>,
    /// Maximum RPM advertised by Thermal_Information(0x09), when available.
    /// Feedback checks use this per-fan ceiling instead of a hard-coded RPM.
    pub max_rpm: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct SensorInfo {
    pub id: u32,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct ProfileInfo {
    pub id: u32,
    pub name: String,
    pub vendor: &'static str,
}

impl ProfileInfo {
    pub fn from_id(id: u32) -> Self {
        let (name, vendor) = match id {
            CUSTOM_PROFILE => ("自定义", "Thermal_Control"),
            G_MODE_PROFILE => ("G 模式", "G-Series"),
            BALANCED_PERF_PROFILE => ("高性能 (Balanced Performance)", "USTT"),
            BALANCED_PROFILE => ("均衡 (Balanced)", "USTT"),
            POWER_SAVER_PROFILE => ("低功耗 (Battery Saver)", "USTT"),
            QUIET_PROFILE => ("安静 (Quiet)", "USTT"),
            0x96 => ("安静 (Legacy Quiet)", "Legacy"),
            0x97 => ("均衡 (Legacy Balanced)", "Legacy"),
            0x98 => ("高性能 (Legacy Balanced Performance)", "Legacy"),
            0x99 => ("性能 (Legacy Performance)", "Legacy"),
            0xA2 => ("冷却 (Cool)", "USTT"),
            0xA4 => ("性能 (Performance)", "USTT"),
            _ => ("厂商自定义配置", "AWCC"),
        };
        Self {
            id,
            name: name.to_string(),
            vendor,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceCapabilities {
    pub vendor: String,
    pub model: String,
    pub bios: String,
    pub backend: String,
    pub admin: bool,
    pub thermal_api: bool,
    pub power_api: bool,
    pub fans: Vec<FanInfo>,
    pub sensors: Vec<SensorInfo>,
    pub profiles: Vec<ProfileInfo>,
    pub balanced_profile: u32,
    pub gmode_profile: Option<u32>,
    pub power_read_error: Option<String>,
    pub notes: Vec<String>,
}

impl DeviceCapabilities {
    /// True only for GaleDeck's built-in offline engine. UI badges use this so
    /// simulated readings are never presented as live firmware telemetry.
    pub fn is_simulated(&self) -> bool {
        let b = self.backend.to_ascii_lowercase();
        b.contains("模拟") || b.contains("mock") || b.contains("simulat")
    }

    pub fn find_profile(&self, ids: &[u32]) -> Option<u32> {
        ids.iter()
            .copied()
            .find(|id| self.profiles.iter().any(|p| p.id == *id))
    }

    pub fn profile(&self, id: u32) -> ProfileInfo {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .unwrap_or_else(|| ProfileInfo::from_id(id))
    }
}

#[derive(Clone, Debug, Default)]
pub struct FanReading {
    pub id: u8,
    pub rpm: Option<u32>,
    pub boost_percent: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct SensorReading {
    pub id: u32,
    pub celsius: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct ThermalReading {
    pub profile_id: u32,
    pub fans: Vec<FanReading>,
    pub sensors: Vec<SensorReading>,
}

impl ThermalReading {
    pub fn sensor(&self, id: u32) -> Option<f32> {
        self.sensors
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.celsius)
    }
    pub fn fan(&self, id: u8) -> Option<&FanReading> {
        self.fans.iter().find(|f| f.id == id)
    }
    pub fn max_temp(&self) -> Option<f32> {
        self.sensors
            .iter()
            .filter_map(|s| s.celsius)
            .reduce(f32::max)
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuStats {
    pub temp_c: Option<f32>,
    pub util_pct: Option<f32>,
    pub mem_used_mb: Option<u32>,
    pub mem_total_mb: Option<u32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub gfx_clock_mhz: Option<u32>,
    pub mem_clock_mhz: Option<u32>,
    pub pstate: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SystemSample {
    pub cpu_usage_pct: f32,
    pub gpu: Option<GpuStats>,
    pub on_ac: bool,
    pub battery_pct: Option<f32>,
    pub foreground_exe: Option<String>,
}
impl Default for SystemSample {
    fn default() -> Self {
        Self {
            cpu_usage_pct: 0.0,
            gpu: None,
            on_ac: true,
            battery_pct: None,
            foreground_exe: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FanTarget {
    pub fan_id: u8,
    pub percent: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub seq: u64,
    /// Milliseconds since the Unix epoch (wall clock for exported logs).
    pub wall_ms: u64,
    /// Milliseconds since app start (for drawing history).
    pub uptime_ms: u64,
    pub caps: DeviceCapabilities,
    pub thermal: ThermalReading,
    pub system: SystemSample,
    pub power: PowerSettings,
    pub active_scenario: Option<ScenarioId>,
    pub fan_mode: FanMode,
    pub targets: Vec<FanTarget>,
    pub owned: bool,
    pub telemetry_ok: bool,
    pub error: Option<String>,
    pub latency_ms: u64,
    pub auto_enabled: bool,
    pub auto_game: bool,
    pub auto_battery: bool,
    pub power_link: bool,
    pub curve: Vec<u8>,
    pub manual: Vec<u8>,
    pub telemetry_log: bool,
    pub rollback_available: bool,
    /// Persistent warning while G-mode's commanded full speed is not confirmed
    /// by the firmware's RPM counters. Clears itself when both fans respond.
    pub fan_alert: Option<String>,
    /// True after the G-mode guard observed both fan RPMs respond to the
    /// commanded full speed. Different from merely accepting a WMI write.
    pub fan_verified: bool,
    /// Scenario waiting for the automation dwell timer, if any.
    pub auto_pending: Option<String>,
    pub close_to_tray: bool,
    pub game_processes: Vec<String>,
    pub auto_delay_ms: u64,
    pub gpu: GpuTuning,
    /// Present only while the Smart controller owns the fans.
    pub smart: Option<SmartStatus>,
    pub notice: Option<String>,
    /// Auto overrides are allowed only in `Auto`; any manual choice locks.
    pub control_mode: ControlMode,
    /// Persisted UI palette key (`cool`, `crimson`, `ember`).
    pub theme: String,
    /// Native memory readings, policy and last cleanup report.
    pub memory: MemoryStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Good,
    Warn,
    Error,
    Action,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: String,
    pub level: LogLevel,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct HistoryPoint {
    pub t_ms: u64,
    pub wall_ms: u64,
    pub sample_time: String,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub fan_rpms: Vec<u32>,
    pub target_duties: Vec<u8>,
    pub cpu_usage: f32,
    pub gpu_util: Option<f32>,
    pub gpu_power: Option<f32>,
    pub on_ac: bool,
    pub battery_pct: Option<f32>,
    pub profile_id: u32,
}
