//! The single-owner worker thread: all hardware writes, telemetry sampling,
//! automation, rollback and CSV logging live here, never in the UI thread.

use crate::backend::{compute_fan_targets, write_fan_group, Backend};
use crate::config::{local_times, normalize_theme, unix_ms, AppPaths, Config, Rollback};
use crate::domain::*;
use crate::memory::{
    automatic_mask, should_auto_clean, CleanTrigger, MemoryManager, MASK_ALL, MEMORY_INTERVAL_MAX,
    MEMORY_INTERVAL_MIN, MEMORY_THRESHOLD_MAX, MEMORY_THRESHOLD_MIN,
};
use crate::policy::{decide_auto, AutoDecision, AutoInput, ControlMode, ThermalIntent};
use crate::smart::{smart_demand, SmartController};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HISTORY_CAP: usize = 7200;
const FAN_WRITE_COOLDOWN_MS: u128 = 850;
/// The EC lets Custom fan targets decay if they are written only once. During
/// G Extreme keep both channels refreshed at sub-second cadence. Telemetry
/// sampling itself takes part of each period, so this is the worker wait.
const EXTREME_PUMP_WAIT_MS: u64 = 320;
/// Smart mode samples utilisation and temperature twice per second. Its fan
/// writes are rate-limited separately by FAN_WRITE_COOLDOWN_MS.
const SMART_PUMP_WAIT_MS: u64 = 500;
/// Let the EC spin up before judging its RPM telemetry. The pump keeps running
/// during this observation window; a failed check never lowers fan commands.
const FAN_VERIFY_DELAY_MS: u64 = 8_000;
const FAN_MIN_RISE_RPM: u32 = 300;

/// RPM needed before a G write is reported as a verified speed-up. With a
/// firmware-reported ceiling, a fan below 90% must both rise meaningfully and
/// reach at least 80% of that ceiling. This avoids passing a slow ramp merely
/// because it crossed an arbitrary absolute RPM. Fans already above 90% only
/// need to stay within 5% of their starting speed. Without a ceiling, a
/// measured rise of at least 300 RPM is required.
fn required_fan_rpm(baseline_rpm: u32, max_rpm: Option<u32>) -> u32 {
    if let Some(limit) = max_rpm.filter(|v| (2_000..=12_000).contains(v)) {
        if baseline_rpm >= limit.saturating_mul(90) / 100 {
            return baseline_rpm.saturating_sub(limit / 20);
        }
        return (limit.saturating_mul(80) / 100).max(baseline_rpm.saturating_add(FAN_MIN_RISE_RPM));
    }
    baseline_rpm.saturating_add(FAN_MIN_RISE_RPM)
}

#[derive(Clone, Debug)]
struct FanGuard {
    started: Instant,
    baseline: Vec<(u8, Option<u32>)>,
    peak: Vec<(u8, u32)>,
}

#[derive(Clone, Debug)]
pub enum Command {
    Tick,
    SetScenario(ScenarioId),
    SetFanMode(FanMode),
    SetManualFans {
        cpu: u8,
        gpu: u8,
    },
    SetCurve {
        duties: Vec<u8>,
        name: String,
    },
    SetAuto {
        enabled: bool,
        game: bool,
        battery: bool,
    },
    SetPowerLink(bool),
    ApplyPower(PowerSettings),
    /// Enable/disable NVIDIA driver clock offsets and optionally change them.
    ApplyGpuTuning {
        enabled: bool,
        core_mhz: i32,
        mem_mhz: i32,
    },
    SetTelemetry(bool),
    SetCloseToTray(bool),
    SetAutoDelay(u64),
    /// Persist and apply a UI palette key (`cool`, `crimson`, `ember`).
    SetTheme(String),
    SetMemoryAuto(bool),
    SetMemoryThreshold(u8),
    SetMemoryInterval(u32),
    SetMemoryMask(u8),
    /// Clean the configured scopes now, including any selected deep scopes.
    CleanMemory,
    AddGame {
        name: String,
    },
    RemoveGame {
        name: String,
    },
    /// Import and apply a portable preset, explicitly requested by the user.
    ImportPreset {
        path: PathBuf,
    },
    ExportPreset {
        path: PathBuf,
    },
    Refresh,
    Restore,
    ExportCsv {
        path: PathBuf,
    },
    /// Ordering fence for programmatic clients: acknowledged only after every
    /// command sent before it has been applied.
    Barrier {
        id: u64,
    },
    /// Stop the worker after handing thermal control back to the firmware.
    QuitGracefully,
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum Event {
    Snapshot(Box<Snapshot>),
    Log(LogEntry),
    Fatal(String),
    Barrier(u64),
    Stopped,
}

pub struct WorkerHandle {
    tx: Sender<Command>,
    rx: Receiver<Event>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn send(&self, cmd: Command) -> bool {
        self.tx.send(cmd).is_ok()
    }
    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        match self.rx.recv_timeout(timeout) {
            Ok(ev) => Some(ev),
            Err(_) => None,
        }
    }
    pub fn join(mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

pub fn spawn_worker(backend: Box<dyn Backend>, paths: AppPaths) -> WorkerHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
    let (ev_tx, ev_rx) = mpsc::channel::<Event>();
    let join = thread::Builder::new()
        .name("GaleDeck-Agent".into())
        .spawn(move || {
            #[cfg(windows)]
            unsafe {
                // RealBackend hands us COM pointers created in another thread;
                // enter the multithreaded apartment here as well before use.
                let _ = windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                );
            }
            let cfg = Config::load(&paths);
            let poll = Duration::from_millis(cfg.poll_ms);
            let mut agent = match Agent::new(backend, cfg, paths, ev_tx.clone()) {
                Ok(a) => a,
                Err(e) => {
                    let _ = ev_tx.send(Event::Fatal(e));
                    return;
                }
            };
            agent.tick();
            loop {
                // G Extreme is an active keep-alive policy, not a one-shot
                // duty write. Poll faster while it owns the fans.
                let wait = match agent.fan_mode {
                    FanMode::Extreme => Duration::from_millis(EXTREME_PUMP_WAIT_MS),
                    FanMode::Adaptive => Duration::from_millis(SMART_PUMP_WAIT_MS),
                    _ => poll,
                };
                match cmd_rx.recv_timeout(wait) {
                    Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Ok(cmd) => {
                        if !agent.handle(cmd) {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => agent.tick(),
                }
            }
        })
        .expect("spawn GaleDeck worker");
    WorkerHandle {
        tx: cmd_tx,
        rx: ev_rx,
        join: Some(join),
    }
}

struct Agent {
    backend: Box<dyn Backend>,
    caps: DeviceCapabilities,
    cfg: Config,
    paths: AppPaths,
    tx: Sender<Event>,
    power: PowerSettings,
    power_ok: bool,
    last_thermal: ThermalReading,
    last_system: SystemSample,
    telem_ok: bool,
    last_error: Option<String>,
    active_scenario: Option<ScenarioId>,
    fan_mode: FanMode,
    targets: Vec<(u8, u8)>,
    last_applied: Vec<(u8, u8)>,
    owned: bool,
    last_fan_write: Option<Instant>,
    last_rule_key: Option<String>,
    pending_rule: Option<(String, Instant)>,
    auto_pending: Option<String>,
    fan_guard: Option<FanGuard>,
    fan_alert: Option<String>,
    fan_verified: bool,
    failsafe_active: bool,
    missing_temp_ticks: u32,
    start: Instant,
    seq: u64,
    latency_ms: u64,
    rollback_captured: bool,
    history: VecDeque<HistoryPoint>,
    csv_day: String,
    csv_failed_logged: bool,
    gpu: GpuTuning,
    /// Original driver offsets, captured at startup for rollback.
    gpu_base: GpuOffsets,
    smart: SmartController,
    smart_status: Option<SmartStatus>,
    last_smart_at: Option<Instant>,
    memory: MemoryManager,
}

impl Agent {
    fn new(
        mut backend: Box<dyn Backend>,
        cfg: Config,
        paths: AppPaths,
        tx: Sender<Event>,
    ) -> Result<Self, String> {
        paths
            .ensure()
            .map_err(|e| format!("创建数据目录失败：{e}"))?;
        let mut caps = backend.probe()?;
        let (power, power_ok) = match backend.read_power() {
            Ok(p) => (p, true),
            Err(e) => {
                caps.power_api = false;
                caps.power_read_error = Some(e);
                (ScenarioId::Balanced.power().unwrap_or_default(), false)
            }
        };
        let existing_rb = Rollback::load(&paths);
        let rollback_captured = existing_rb.is_some();
        let captured_gpu_base =
            existing_rb
                .as_ref()
                .filter(|rb| rb.gpu_valid)
                .map(|rb| GpuOffsets {
                    core_mhz: rb.gpu_core_offset_mhz,
                    mem_mhz: rb.gpu_mem_offset_mhz,
                });
        let (current_gpu, gpu) = match backend.read_gpu_offsets() {
            Ok(offsets) => (
                offsets,
                GpuTuning {
                    supported: true,
                    current: offsets,
                    enabled: cfg.gpu_tuning,
                    applied: captured_gpu_base.is_some_and(|base| base != offsets),
                    requested: GpuOffsets {
                        core_mhz: cfg.gpu_core_mhz,
                        mem_mhz: cfg.gpu_mem_mhz,
                    },
                    error: None,
                },
            ),
            Err(error) => (
                GpuOffsets::default(),
                GpuTuning {
                    supported: false,
                    enabled: cfg.gpu_tuning,
                    requested: GpuOffsets {
                        core_mhz: cfg.gpu_core_mhz,
                        mem_mhz: cfg.gpu_mem_mhz,
                    },
                    error: Some(error),
                    ..GpuTuning::default()
                },
            ),
        };
        let gpu_base = captured_gpu_base.unwrap_or(current_gpu);
        let memory = MemoryManager::new(caps.is_simulated());
        // v0.3 rollback journals predate GPU tuning. Upgrade them in place
        // before any offset can change; the current driver state is original.
        if let Some(mut rb) = existing_rb {
            if !rb.gpu_valid && gpu.supported {
                rb.gpu_valid = true;
                rb.gpu_core_offset_mhz = current_gpu.core_mhz;
                rb.gpu_mem_offset_mhz = current_gpu.mem_mhz;
                let _ = rb.save(&paths);
            }
        }
        Ok(Self {
            backend,
            caps,
            cfg,
            paths,
            tx,
            power,
            power_ok,
            last_thermal: ThermalReading::default(),
            last_system: SystemSample::default(),
            telem_ok: false,
            last_error: None,
            active_scenario: None,
            fan_mode: FanMode::Firmware,
            targets: Vec::new(),
            last_applied: Vec::new(),
            owned: false,
            last_fan_write: None,
            last_rule_key: None,
            pending_rule: None,
            auto_pending: None,
            fan_guard: None,
            fan_alert: None,
            fan_verified: false,
            failsafe_active: false,
            missing_temp_ticks: 0,
            start: Instant::now(),
            seq: 0,
            latency_ms: 0,
            rollback_captured,
            history: VecDeque::with_capacity(HISTORY_CAP),
            csv_day: String::new(),
            csv_failed_logged: false,
            gpu,
            gpu_base,
            smart: SmartController::default(),
            smart_status: None,
            last_smart_at: None,
            memory,
        })
    }

    fn log(&self, level: LogLevel, msg: impl Into<String>) {
        let (_, time, _) = local_times();
        let _ = self.tx.send(Event::Log(LogEntry {
            time,
            level,
            message: msg.into(),
        }));
    }

    /// Returns false when the worker should stop.
    fn handle(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Shutdown => return false,
            Command::QuitGracefully => {
                self.shutdown_release();
                let _ = self.tx.send(Event::Stopped);
                return false;
            }
            Command::Tick => self.tick(),
            Command::SetScenario(id) if id == ScenarioId::Smart => {
                // The "自动" card is the visible entry to control mode Auto.
                // It selects the first budget immediately using current telemetry;
                // later context/thermal changes are debounced by auto_delay_ms.
                let was_auto = self.cfg.auto_enabled;
                self.cfg.auto_enabled = true;
                self.last_rule_key = None;
                self.pending_rule = None;
                self.auto_pending = None;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                if !was_auto {
                    self.log(
                        LogLevel::Action,
                        format!(
                            "已切换到自动模式：按负载、温度与电源在安静/均衡/性能间选择；手动点击任意模式会立即锁定，上下文稳定 {} ms 后切换",
                            self.cfg.auto_delay_ms
                        ),
                    );
                }
                self.run_automation_immediate();
                self.emit_snapshot();
            }
            Command::SetScenario(id) => {
                if id == ScenarioId::Custom {
                    self.log(LogLevel::Warn, "自定义场景由散热控制页的曲线/手动模式进入");
                } else {
                    let was_auto = self.cfg.auto_enabled;
                    // Explicit manual choice is a hard lock: automatic policy
                    // must not steal it back on a later context change.
                    self.cfg.auto_enabled = false;
                    self.last_rule_key = None;
                    self.pending_rule = None;
                    self.auto_pending = None;
                    match self.activate_scenario(id, "手动选择") {
                        Ok(()) => {
                            if was_auto {
                                self.log(
                                    LogLevel::Info,
                                    format!("已手动锁定 {}，自动模式已关闭", id.name()),
                                );
                            }
                        }
                        Err(e) => self.log(LogLevel::Error, e),
                    }
                    if let Err(e) = self.save_cfg() {
                        self.log(LogLevel::Warn, e);
                    }
                }
                self.emit_snapshot();
            }
            Command::SetFanMode(mode) => {
                let was_auto = self.cfg.auto_enabled;
                self.cfg.auto_enabled = false;
                self.last_rule_key = None;
                self.pending_rule = None;
                self.auto_pending = None;
                match self.activate_fan_mode(mode) {
                    Ok(()) => {
                        if was_auto {
                            self.log(LogLevel::Info, "已手动选择散热方式，自动模式已关闭");
                        }
                    }
                    Err(e) => self.log(LogLevel::Error, e),
                }
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.emit_snapshot();
            }
            Command::SetManualFans { cpu, gpu } => {
                self.cfg.manual_cpu = cpu.clamp(MIN_USER_FAN, 100);
                self.cfg.manual_gpu = gpu.clamp(MIN_USER_FAN, 100);
                self.cfg.auto_enabled = false;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.last_rule_key = None;
                self.pending_rule = None;
                self.auto_pending = None;
                if let Err(e) = self.activate_fan_mode(FanMode::Manual) {
                    self.log(LogLevel::Error, e);
                }
                self.emit_snapshot();
            }
            Command::SetCurve { duties, name } => {
                if duties.len() == CURVE_TEMPS.len() {
                    self.cfg.curve = duties
                        .into_iter()
                        .map(|d| d.clamp(MIN_USER_FAN, 100))
                        .collect();
                    self.cfg.curve_name = name;
                    if let Err(e) = self.save_cfg() {
                        self.log(LogLevel::Warn, e);
                    }
                    // The Smart loop reads this curve as its temperature floor
                    // on the next tick; rising demand takes effect immediately.
                }
                self.emit_snapshot();
            }
            Command::SetAuto {
                enabled,
                game,
                battery,
            } => {
                self.cfg.auto_enabled = enabled;
                self.cfg.auto_game = game;
                self.cfg.auto_battery = battery;
                self.last_rule_key = None;
                self.pending_rule = None;
                self.auto_pending = None;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                if enabled {
                    self.log(
                        LogLevel::Action,
                        format!(
                            "自动模式已开启：按负载/温度/电源上下文在安静、均衡、性能间选择；手动选择会立即锁定，上下文稳定 {} ms 后切换",
                            self.cfg.auto_delay_ms
                        ),
                    );
                    // Apply the first decision immediately so enabling Auto is
                    // visible at once; later transitions keep the dwell timer.
                    self.run_automation_immediate();
                } else {
                    self.log(
                        LogLevel::Info,
                        "自动模式已关闭，当前硬件状态保持不变并转为手动锁定",
                    );
                }
                self.emit_snapshot();
            }
            Command::SetTheme(theme) => {
                let normalized = normalize_theme(&theme);
                if self.cfg.theme != normalized {
                    self.cfg.theme = normalized.clone();
                    if let Err(e) = self.save_cfg() {
                        self.log(LogLevel::Warn, e);
                    }
                    self.log(LogLevel::Info, format!("外观主题已切换：{normalized}"));
                }
                self.emit_snapshot();
            }
            Command::SetMemoryAuto(enabled) => {
                self.cfg.memory_auto = enabled;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    if enabled {
                        format!(
                            "自动内存清理已开启：物理内存占用达到 {}% 时清理安全范围，两次之间至少间隔 {} 分钟；待机列表与修改页列表保留给手动清理",
                            self.cfg.memory_threshold, self.cfg.memory_interval_min
                        )
                    } else {
                        "自动内存清理已关闭，当前内存不会被主动回收".into()
                    },
                );
                self.emit_snapshot();
            }
            Command::SetMemoryThreshold(pct) => {
                self.cfg.memory_threshold = pct.clamp(MEMORY_THRESHOLD_MIN, MEMORY_THRESHOLD_MAX);
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    format!("自动内存清理阈值设为 {}%", self.cfg.memory_threshold),
                );
                self.emit_snapshot();
            }
            Command::SetMemoryInterval(minutes) => {
                self.cfg.memory_interval_min =
                    minutes.clamp(MEMORY_INTERVAL_MIN, MEMORY_INTERVAL_MAX);
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    format!(
                        "自动内存清理最短间隔设为 {} 分钟",
                        self.cfg.memory_interval_min
                    ),
                );
                self.emit_snapshot();
            }
            Command::SetMemoryMask(mask) => {
                let mask = mask & MASK_ALL;
                if mask == 0 {
                    self.log(LogLevel::Warn, "至少保留一个内存清理范围");
                } else {
                    self.cfg.memory_mask = mask;
                    if let Err(e) = self.save_cfg() {
                        self.log(LogLevel::Warn, e);
                    }
                    self.log(
                        LogLevel::Info,
                        format!("内存清理范围已更新（掩码 0x{mask:02X}）"),
                    );
                }
                self.emit_snapshot();
            }
            Command::CleanMemory => {
                let mask = self.cfg.memory_mask;
                self.perform_memory_clean(CleanTrigger::Manual, mask);
                self.emit_snapshot();
            }
            Command::SetPowerLink(on) => {
                self.cfg.power_link = on;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    if on {
                        "Windows 电源联动已开启：切换场景时同步睿频、EPP 与频率上限"
                    } else {
                        "Windows 电源联动已关闭：切换场景只改 AWCC 热策略"
                    },
                );
                self.emit_snapshot();
            }
            Command::ApplyPower(settings) => match self.apply_power_manual(settings) {
                Ok(()) => {}
                Err(e) => self.log(LogLevel::Error, e),
            },
            Command::ApplyGpuTuning {
                enabled,
                core_mhz,
                mem_mhz,
            } => {
                if let Err(e) = self.apply_gpu_tuning(enabled, core_mhz, mem_mhz) {
                    self.log(LogLevel::Error, e);
                }
            }
            Command::SetTelemetry(on) => {
                self.cfg.telemetry_log = on;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    if on {
                        "CSV 遥测日志已开启"
                    } else {
                        "CSV 遥测日志已暂停"
                    },
                );
                self.emit_snapshot();
            }
            Command::SetCloseToTray(on) => {
                self.cfg.close_to_tray = on;
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                self.log(
                    LogLevel::Info,
                    if on {
                        "关闭主窗口将隐藏到托盘；请从托盘菜单选择“彻底退出”交还固件"
                    } else {
                        "关闭主窗口将交还固件并退出 GaleDeck"
                    },
                );
                self.emit_snapshot();
            }
            Command::SetAutoDelay(ms) => {
                let old = self.cfg.auto_delay_ms;
                self.cfg.auto_delay_ms = ms.clamp(500, 30_000);
                // Restart the observation window when a pending context has
                // not yet fired; an already applied context must not re-fire.
                if self.pending_rule.is_some() {
                    self.pending_rule = None;
                    self.auto_pending = None;
                }
                if let Err(e) = self.save_cfg() {
                    self.log(LogLevel::Warn, e);
                }
                if old != self.cfg.auto_delay_ms {
                    self.log(
                        LogLevel::Info,
                        format!(
                            "自动切换防抖时间已设为 {} ms；上下文需持续稳定后才执行",
                            self.cfg.auto_delay_ms
                        ),
                    );
                }
                self.emit_snapshot();
            }
            Command::AddGame { name } => {
                match self.cfg.add_game(&name) {
                    Ok(added) => {
                        if let Err(e) = self.save_cfg() {
                            let _ = self.cfg.remove_game(&added);
                            self.log(LogLevel::Error, format!("游戏名单未保存：{e}"));
                        } else {
                            self.log(
                                LogLevel::Good,
                                format!("已加入游戏名单：{added}（仅匹配前台进程名）"),
                            );
                        }
                    }
                    Err(e) => self.log(LogLevel::Warn, e),
                }
                self.emit_snapshot();
            }
            Command::RemoveGame { name } => {
                let previous = self.cfg.game_processes.clone();
                match self.cfg.remove_game(&name) {
                    Ok(removed) => {
                        if let Err(e) = self.save_cfg() {
                            self.cfg.game_processes = previous;
                            self.log(LogLevel::Error, format!("游戏名单未保存：{e}"));
                        } else {
                            self.log(LogLevel::Info, format!("已从游戏名单移除：{removed}"));
                        }
                    }
                    Err(e) => self.log(LogLevel::Warn, e),
                }
                self.emit_snapshot();
            }
            Command::ImportPreset { path } => self.import_preset(&path),
            Command::ExportPreset { path } => self.export_preset(&path),
            Command::Refresh => match self.backend.probe() {
                Ok(caps) => {
                    self.caps = caps;
                    self.log(LogLevel::Good, "已重新探测热控能力与电源接口");
                }
                Err(e) => self.log(LogLevel::Error, format!("重新探测失败：{e}")),
            },
            Command::Restore => self.restore_baseline(),
            Command::ExportCsv { path } => self.export_csv(&path),
            Command::Barrier { id } => {
                let _ = self.tx.send(Event::Barrier(id));
            }
        }
        true
    }

    fn save_cfg(&self) -> Result<(), String> {
        self.cfg
            .save(&self.paths)
            .map_err(|e| format!("保存配置失败：{e}"))
    }

    /// Execute a cleanup on the worker thread and publish one readable log
    /// entry plus per-scope diagnostics for failures. A failed attempt starts
    /// the cooldown too, so an unsupported scope cannot cause a retry loop.
    fn perform_memory_clean(&mut self, trigger: CleanTrigger, mask: u8) {
        match self.memory.clean(mask, trigger) {
            Ok(report) => {
                let prefix = match trigger {
                    CleanTrigger::Manual => "内存清理",
                    CleanTrigger::Auto => "自动内存清理",
                };
                let level = if report.ok {
                    LogLevel::Good
                } else {
                    LogLevel::Warn
                };
                self.log(
                    level,
                    format!(
                        "{prefix}：{}（{} ms）",
                        report.summary(),
                        report.duration_ms
                    ),
                );
                for step in report.steps.iter().filter(|s| !s.ok) {
                    self.log(
                        LogLevel::Warn,
                        format!("内存清理项「{}」失败：{}", step.scope.label(), step.detail),
                    );
                }
            }
            Err(e) => {
                self.memory.defer_cooldown();
                self.memory.status.error = Some(e.clone());
                self.log(LogLevel::Error, format!("内存清理失败：{e}"));
            }
        }
    }

    /// High-water trigger with cooldown, mirroring Mem Reduct's automatic
    /// timer. Deep scopes are always removed from this path, even when the
    /// user's saved manual mask includes them.
    fn run_memory_policy(&mut self) {
        if !self.cfg.memory_auto || !self.memory.status.supported {
            return;
        }
        if !should_auto_clean(
            self.memory.status.used_pct,
            self.cfg.memory_threshold,
            self.memory.last_clean_at(),
            Instant::now(),
            self.cfg.memory_interval_min,
        ) {
            return;
        }
        let mask = automatic_mask(self.cfg.memory_mask);
        if mask == 0 {
            return;
        }
        self.perform_memory_clean(CleanTrigger::Auto, mask);
    }

    fn ensure_rollback(&mut self) -> Result<(), String> {
        if self.rollback_captured {
            return Ok(());
        }
        let original_profile = self.last_thermal.profile_id;
        let mut fan_boost = Vec::new();
        for fan in &self.caps.fans {
            let duty = self
                .last_thermal
                .fan(fan.id)
                .and_then(|f| f.boost_percent)
                .map(|v| v.clamp(MIN_USER_FAN as u32, 100) as u8)
                .unwrap_or(self.cfg.manual_cpu);
            fan_boost.push((fan.id, duty));
        }
        let rb = Rollback {
            profile_id: original_profile,
            fan_boost,
            power: self.power.clone(),
            power_valid: self.power_ok,
            gpu_valid: self.gpu.supported,
            gpu_core_offset_mhz: self.gpu_base.core_mhz,
            gpu_mem_offset_mhz: self.gpu_base.mem_mhz,
        };
        rb.save(&self.paths)?;
        self.rollback_captured = true;
        self.log(
            LogLevel::Action,
            format!(
                "接管前快照已保存：AWCC 配置 0x{:02X}，电源策略{}，GPU {}",
                original_profile,
                if self.power_ok {
                    "已记录"
                } else {
                    "不可读，恢复时将跳过"
                },
                if self.gpu.supported {
                    "驱动偏移已记录"
                } else {
                    "未检测到可调频设备"
                }
            ),
        );
        Ok(())
    }

    /// Apply offsets through the vendor driver and persist only after exact
    /// readback. G mode calls this automatically; the tuning page and CLI may
    /// also call it explicitly.
    fn apply_gpu_tuning(
        &mut self,
        enabled: bool,
        core_mhz: i32,
        mem_mhz: i32,
    ) -> Result<(), String> {
        if !self.gpu.supported {
            return Err(format!(
                "GPU 驱动调频不可用：{}",
                self.gpu
                    .error
                    .as_deref()
                    .unwrap_or("未检测到支持的 NVIDIA 设备")
            ));
        }
        if !enabled {
            self.cfg.gpu_tuning = false;
            self.gpu.enabled = false;
            match self.release_gpu_offsets() {
                Ok(()) => {
                    self.save_cfg()?;
                    self.log(LogLevel::Info, "GPU 驱动调频已关闭，核心与显存偏移已还原");
                    return Ok(());
                }
                Err(error) => {
                    self.cfg.gpu_tuning = true;
                    self.gpu.enabled = true;
                    self.gpu.error = Some(error.clone());
                    return Err(format!("关闭 GPU 调频时恢复偏移失败：{error}"));
                }
            }
        }
        if !(GPU_CORE_MIN_MHZ..=GPU_CORE_MAX_MHZ).contains(&core_mhz)
            || !(GPU_MEM_MIN_MHZ..=GPU_MEM_MAX_MHZ).contains(&mem_mhz)
        {
            return Err(format!(
                "GPU 偏移超出范围：核心 {GPU_CORE_MIN_MHZ}..={GPU_CORE_MAX_MHZ} MHz，显存 {GPU_MEM_MIN_MHZ}..={GPU_MEM_MAX_MHZ} MHz"
            ));
        }
        let desired = GpuOffsets { core_mhz, mem_mhz };
        self.ensure_rollback()?;
        match self.backend.write_gpu_offsets(desired) {
            Ok(()) => {
                self.gpu.current = desired;
                self.gpu.requested = desired;
                self.gpu.enabled = true;
                self.gpu.applied = true;
                self.gpu.error = None;
                self.cfg.gpu_tuning = true;
                self.cfg.gpu_core_mhz = core_mhz;
                self.cfg.gpu_mem_mhz = mem_mhz;
                self.owned = true;
                self.save_cfg()?;
                self.log(
                    LogLevel::Good,
                    format!(
                        "GPU 驱动调频已生效（回读确认）：核心 {core_mhz:+} MHz · 显存 {mem_mhz:+} MHz"
                    ),
                );
                Ok(())
            }
            Err(error) => {
                self.gpu.error = Some(error.clone());
                Err(format!("GPU 驱动调频未生效：{error}"))
            }
        }
    }

    /// Restore the original driver offsets. Keeps the user's saved G-mode
    /// preference so the next G session can re-apply it.
    fn release_gpu_offsets(&mut self) -> Result<(), String> {
        if !self.gpu.supported {
            return Ok(());
        }
        if self.gpu.current == self.gpu_base && !self.gpu.applied {
            return Ok(());
        }
        self.backend
            .write_gpu_offsets(self.gpu_base)
            .map_err(|e| format!("恢复 GPU 原始偏移失败：{e}"))?;
        self.gpu.current = self.gpu_base;
        self.gpu.applied = false;
        self.gpu.error = None;
        Ok(())
    }

    fn activate_scenario(&mut self, id: ScenarioId, reason: &str) -> Result<(), String> {
        if id == ScenarioId::Custom {
            return Err("自定义场景不能直接应用".into());
        }
        let Some(requested_profile) = id.awcc_profile(&self.caps) else {
            return Err(format!("{id} 没有可用的 AWCC 配置"));
        };
        let extreme = id == ScenarioId::GMode;
        let adaptive = id == ScenarioId::Smart;
        let manual = id == ScenarioId::Manual;
        let custom_fans = extreme || adaptive || manual;
        let profile = if custom_fans {
            CUSTOM_PROFILE
        } else {
            requested_profile
        };
        let demand = self.smart_demand_now();
        let max_t = self.last_thermal.max_temp();
        let mut initial_smart = None;
        let pairs = if extreme {
            self.extreme_targets()
        } else if manual {
            self.manual_targets()
        } else if adaptive {
            let Some(max_t) = max_t else {
                return Err("智能模式未启动：温度传感器暂无读数".into());
            };
            let base = compute_fan_targets(
                &self.caps,
                &self.last_thermal,
                FanMode::Adaptive,
                &self.cfg.curve,
                &self.manual_pairs(),
            )
            .unwrap_or_default();
            if base.is_empty() {
                return Err("智能模式未启动：未发现可控风扇".into());
            }
            let mut controller = SmartController::default();
            controller.reset(&base, demand);
            let first = controller.update(0.0, demand, self.last_system.on_ac, max_t, &base);
            self.smart = controller;
            initial_smart = Some(first.status);
            first.targets
        } else {
            Vec::new()
        };
        if custom_fans && pairs.is_empty() {
            self.fallback_firmware("未发现可控风扇");
            return Err(format!("{}未启动：未发现可控风扇", id.name()));
        }
        self.ensure_rollback()?;
        self.backend
            .set_profile(profile)
            .map_err(|e| format!("切换 AWCC 配置失败：{e}"))?;
        self.last_thermal.profile_id = profile;
        if custom_fans {
            if let Err(e) = write_fan_group(self.backend.as_mut(), &self.caps, &pairs) {
                self.fallback_firmware("自定义散热首次写入失败");
                return Err(format!("{}首次写入失败，已回退固件托管：{e}", id.name()));
            }
            self.fan_mode = if extreme {
                FanMode::Extreme
            } else if adaptive {
                FanMode::Adaptive
            } else {
                FanMode::Manual
            };
            self.targets = pairs.clone();
            self.last_applied = pairs;
            let now = Instant::now();
            self.last_fan_write = Some(now);
            if extreme {
                self.begin_fan_guard(now);
            } else {
                self.clear_fan_guard();
            }
            if adaptive {
                self.smart_status = initial_smart;
                self.last_smart_at = Some(now);
            } else {
                self.smart_status = None;
                self.last_smart_at = None;
            }
        } else {
            self.fan_mode = FanMode::Firmware;
            self.targets.clear();
            self.last_applied.clear();
            self.last_fan_write = None;
            self.smart_status = None;
            self.last_smart_at = None;
            self.clear_fan_guard();
        }
        self.active_scenario = Some(id);
        self.owned = true;
        self.missing_temp_ticks = 0;
        self.failsafe_active = false;
        self.cfg.fan_mode = self.fan_mode;
        let mut power_err = None;
        if self.cfg.power_link {
            if let Some(p) = id.power() {
                match self.backend.write_power(&p) {
                    Ok(()) => {
                        self.power = p.clone();
                        self.power_ok = true;
                        self.cfg.power_tuning = p;
                    }
                    Err(e) => power_err = Some(e),
                }
            }
        }
        let mut gpu_note = "";
        if extreme && self.cfg.gpu_tuning {
            let (core, mem) = (self.cfg.gpu_core_mhz, self.cfg.gpu_mem_mhz);
            match self.apply_gpu_tuning(true, core, mem) {
                Ok(()) => gpu_note = "；NVIDIA 驱动偏移已应用并回读",
                Err(error) => {
                    self.log(LogLevel::Warn, format!("G 极速的 GPU 调频未生效：{error}"));
                    gpu_note = "；GPU 调频未生效，请查看日志";
                }
            }
        } else if !extreme {
            let was_applied = self.gpu.applied;
            match self.release_gpu_offsets() {
                Ok(()) if was_applied => {
                    gpu_note = "；GPU 偏移已还原";
                    self.log(LogLevel::Info, "已退出 G 模式：NVIDIA 核心与显存偏移已还原");
                }
                Ok(()) => {}
                Err(error) => {
                    self.log(
                        LogLevel::Warn,
                        format!("退出 G 模式时还原 GPU 偏移失败：{error}"),
                    );
                    gpu_note = "；GPU 偏移还原失败";
                }
            }
        }
        if let Err(e) = self.save_cfg() {
            self.log(LogLevel::Warn, e);
        }
        self.log(
            LogLevel::Good,
            format!(
                "{reason} → {}：AWCC 0x{profile:02X}，{}{}{}",
                id.name(),
                if extreme {
                    "Custom 双风扇 100% 周期保活"
                } else if adaptive {
                    "智能闭环（温度曲线 + 负载前馈）接管双风扇"
                } else if manual {
                    "手动定速接管双风扇"
                } else {
                    "固件散热"
                },
                if self.cfg.power_link {
                    if power_err.is_some() {
                        "；Windows 电源部分失败"
                    } else {
                        "；Windows 电源已联动"
                    }
                } else {
                    "；Windows 电源保持原样"
                },
                gpu_note
            ),
        );
        if let Some(e) = power_err {
            self.log(LogLevel::Warn, format!("Windows 电源调校失败：{e}"));
        }
        Ok(())
    }

    fn manual_targets(&self) -> Vec<(u8, u8)> {
        self.caps
            .fans
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let d = match i {
                    0 => self.cfg.manual_cpu,
                    1 => self.cfg.manual_gpu,
                    _ => self.cfg.manual_cpu.max(self.cfg.manual_gpu),
                };
                (f.id, d.clamp(MIN_USER_FAN, 100))
            })
            .collect()
    }

    fn manual_pairs(&self) -> Vec<(u8, u8)> {
        self.manual_targets()
    }

    fn extreme_targets(&self) -> Vec<(u8, u8)> {
        self.caps.fans.iter().map(|f| (f.id, 100)).collect()
    }

    fn activate_fan_mode(&mut self, mode: FanMode) -> Result<(), String> {
        match mode {
            FanMode::Extreme => self.activate_scenario(ScenarioId::GMode, "G 模式满转"),
            FanMode::Adaptive => self.activate_scenario(ScenarioId::Smart, "智能闭环"),
            FanMode::Manual => self.activate_scenario(ScenarioId::Manual, "手动定速"),
            FanMode::Firmware => {
                let target = match self.active_scenario {
                    Some(id @ (ScenarioId::Balanced | ScenarioId::Quiet)) => id,
                    _ => ScenarioId::Balanced,
                };
                self.activate_scenario(target, "恢复固件托管")
            }
        }
    }
    fn fallback_firmware(&mut self, reason: &str) {
        let was_smart = self.active_scenario == Some(ScenarioId::Smart);
        let _ = self.backend.set_profile(self.caps.balanced_profile);
        if let Err(error) = self.release_gpu_offsets() {
            self.log(
                LogLevel::Error,
                format!("安全回退时还原 GPU 偏移失败，请执行恢复：{error}"),
            );
        }
        self.fan_mode = FanMode::Firmware;
        self.active_scenario = Some(ScenarioId::Balanced);
        self.last_thermal.profile_id = self.caps.balanced_profile;
        self.targets.clear();
        self.last_applied.clear();
        self.failsafe_active = false;
        self.clear_fan_guard();
        self.smart_status = None;
        self.last_smart_at = None;
        self.smart = SmartController::default();
        self.pending_rule = None;
        self.auto_pending = None;
        self.cfg.fan_mode = FanMode::Firmware;
        if was_smart && self.cfg.power_link {
            if let Some(p) = ScenarioId::Balanced.power() {
                match self.backend.write_power(&p) {
                    Ok(()) => {
                        self.power = p.clone();
                        self.power_ok = true;
                        self.cfg.power_tuning = p;
                    }
                    Err(error) => self.log(
                        LogLevel::Warn,
                        format!("安全回退恢复日常 CPU 策略失败：{error}"),
                    ),
                }
            }
        }
        let _ = self.save_cfg();
        self.log(
            LogLevel::Error,
            format!("安全回退：{reason}；已交还固件托管并切到正常配置"),
        );
    }

    fn smart_demand_now(&self) -> f32 {
        smart_demand(
            self.last_system.cpu_usage_pct,
            self.last_system.gpu.as_ref().and_then(|g| g.util_pct),
        )
    }

    /// Apply the requested Smart performance tier. The controller's decision
    /// is only a request: GPU changes are NVML read-back verified, power writes
    /// are checked by the backend, and failures are logged without hiding the
    /// actual driver state.
    fn apply_smart_tier(&mut self, performance: bool) {
        let mut notes = Vec::new();
        if self.cfg.power_link {
            let policy = if performance {
                ScenarioId::GMode.power()
            } else {
                ScenarioId::Balanced.power()
            };
            if let Some(p) = policy {
                match self.backend.write_power(&p) {
                    Ok(()) => {
                        self.power = p.clone();
                        self.power_ok = true;
                        self.cfg.power_tuning = p;
                        notes.push(if performance {
                            "CPU 策略 → 激进"
                        } else {
                            "CPU 策略 → 日常"
                        });
                    }
                    Err(error) => self.log(
                        LogLevel::Warn,
                        format!("智能模式更新 CPU 电源策略失败：{error}"),
                    ),
                }
            }
        }
        if performance {
            if self.cfg.gpu_tuning {
                let (core, mem) = (self.cfg.gpu_core_mhz, self.cfg.gpu_mem_mhz);
                match self.apply_gpu_tuning(true, core, mem) {
                    Ok(()) => notes.push("GPU 偏移已回读确认"),
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("智能模式 GPU 加速未生效：{error}"))
                    }
                }
            }
        } else {
            let was_applied = self.gpu.applied;
            match self.release_gpu_offsets() {
                Ok(()) if was_applied => notes.push("GPU 偏移已还原"),
                Ok(()) => {}
                Err(error) => self.log(
                    LogLevel::Warn,
                    format!("智能模式退出高性能档时还原 GPU 偏移失败：{error}"),
                ),
            }
        }
        if let Err(error) = self.save_cfg() {
            self.log(LogLevel::Warn, error);
        }
        self.log(
            LogLevel::Action,
            format!(
                "智能模式{}：{}{}",
                if performance {
                    "进入高性能档"
                } else {
                    "回到日常档"
                },
                if notes.is_empty() {
                    "仅调整散热，未修改 CPU/GPU 调校"
                } else {
                    notes[0]
                },
                if notes.len() > 1 {
                    format!("；{}", notes[1])
                } else {
                    String::new()
                }
            ),
        );
    }

    fn smart_targets(&mut self, max_t: f32) -> Vec<(u8, u8)> {
        let now = Instant::now();
        let dt = self
            .last_smart_at
            .map(|t| now.saturating_duration_since(t).as_secs_f32())
            .unwrap_or(0.0);
        self.last_smart_at = Some(now);
        let demand = self.smart_demand_now();
        let base = compute_fan_targets(
            &self.caps,
            &self.last_thermal,
            FanMode::Adaptive,
            &self.cfg.curve,
            &self.manual_pairs(),
        )
        .unwrap_or_default();
        if base.is_empty() {
            return Vec::new();
        }
        let update = self
            .smart
            .update(dt, demand, self.last_system.on_ac, max_t, &base);
        self.smart_status = Some(update.status);
        if let Some(performance) = update.performance_changed {
            self.apply_smart_tier(performance);
        }
        update.targets
    }

    fn run_fan_policy(&mut self) {
        if self.fan_mode == FanMode::Firmware {
            return;
        }
        if self.fan_mode == FanMode::Extreme {
            self.run_extreme_policy();
            return;
        }
        let max_t = self.last_thermal.max_temp();
        if max_t.is_none() {
            self.missing_temp_ticks += 1;
            if self.missing_temp_ticks >= 2 {
                self.fallback_firmware("连续两次未读到温度传感器");
            }
            return;
        }
        self.missing_temp_ticks = 0;
        let max_t = max_t.unwrap_or(0.0);
        let hot = max_t >= FAILSAFE_TEMP_C;
        if hot && !self.failsafe_active {
            self.log(
                LogLevel::Warn,
                format!(
                    "温度保护触发：检测到 {max_t:.0}°C（阈值 {}°C），两个风扇强制 100%",
                    FAILSAFE_TEMP_C as u32
                ),
            );
        } else if !hot && self.failsafe_active {
            self.log(LogLevel::Good, "温度已回落至保护阈值以下，恢复曲线目标");
        }
        self.failsafe_active = hot;
        let pairs = match self.fan_mode {
            FanMode::Adaptive => self.smart_targets(max_t),
            FanMode::Manual => self.manual_targets(),
            FanMode::Firmware | FanMode::Extreme => return,
        };
        let cooled_down = self
            .last_fan_write
            .map(|t| t.elapsed().as_millis() >= FAN_WRITE_COOLDOWN_MS)
            .unwrap_or(true);
        if pairs.is_empty() {
            if self.fan_mode == FanMode::Adaptive {
                self.fallback_firmware("智能模式未发现可控风扇");
            }
            return;
        }
        if self.last_thermal.profile_id != CUSTOM_PROFILE {
            if let Err(e) = self.backend.set_profile(CUSTOM_PROFILE) {
                self.log(
                    LogLevel::Warn,
                    format!("热策略被外部改动，恢复 Custom 失败：{e}"),
                );
                return;
            }
            self.last_thermal.profile_id = CUSTOM_PROFILE;
            self.last_applied.clear();
            self.log(
                LogLevel::Action,
                "检测到热策略被外部改动，正在恢复 GaleDeck 散热接管",
            );
        }
        if pairs == self.last_applied {
            return;
        }
        // Manual changes issued by the user bypass the curve cooldown only via
        // the explicit commands, never from this periodic path.
        if !cooled_down {
            return;
        }
        match write_fan_group(self.backend.as_mut(), &self.caps, &pairs) {
            Ok(()) => {
                self.targets = pairs.clone();
                self.last_applied = pairs;
                self.last_fan_write = Some(Instant::now());
            }
            Err(e) => {
                self.log(LogLevel::Error, format!("散热目标写入失败：{e}"));
                self.fallback_firmware("周期性风扇写入失败");
            }
        }
    }

    /// Keep both fans pinned to 100% on the Custom thermal table.
    ///
    /// Unlike Curve/Manual there is deliberately no "unchanged targets" short
    /// circuit and no temperature gate: the EC expects fresh writes, and full
    /// fan speed is inherently the safe choice if a temperature sensor drops.
    fn run_extreme_policy(&mut self) {
        let pairs = self.extreme_targets();
        if pairs.is_empty() {
            self.fallback_firmware("G 极速运行时未发现可控风扇");
            return;
        }
        if self.last_thermal.profile_id != CUSTOM_PROFILE {
            match self.backend.set_profile(CUSTOM_PROFILE) {
                Ok(()) => {
                    self.last_thermal.profile_id = CUSTOM_PROFILE;
                    self.log(
                        LogLevel::Action,
                        "G 极速检测到热策略漂移，已重新锁定 Custom 并恢复双风扇满转",
                    );
                }
                Err(e) => {
                    self.log(
                        LogLevel::Error,
                        format!("G 极速恢复 Custom 失败，交还固件托管：{e}"),
                    );
                    self.fallback_firmware("G 极速无法恢复 Custom 热策略");
                    return;
                }
            }
        }
        if let Err(e) = write_fan_group(self.backend.as_mut(), &self.caps, &pairs) {
            self.log(LogLevel::Error, format!("G 极速保活写入失败：{e}"));
            self.fallback_firmware("G 极速周期刷新失败");
            return;
        }
        self.targets = pairs.clone();
        self.last_applied = pairs;
        self.last_fan_write = Some(Instant::now());
    }

    fn begin_fan_guard(&mut self, now: Instant) {
        let baseline: Vec<(u8, Option<u32>)> = self
            .caps
            .fans
            .iter()
            .map(|fan| (fan.id, self.last_thermal.fan(fan.id).and_then(|f| f.rpm)))
            .collect();
        let peak = baseline
            .iter()
            .map(|(id, rpm)| (*id, rpm.unwrap_or(0)))
            .collect();
        self.fan_guard = Some(FanGuard {
            started: now,
            baseline,
            peak,
        });
        self.fan_alert = None;
        self.fan_verified = false;
    }

    fn clear_fan_guard(&mut self) {
        self.fan_guard = None;
        self.fan_alert = None;
        self.fan_verified = false;
    }

    /// Closed loop for G full speed: keep issuing 100% while independently
    /// watching the firmware's RPM counters. WMI return value alone is never
    /// presented as evidence that a fan actually accelerated.
    fn observe_fan_feedback(&mut self, now: Instant) {
        if self.fan_mode != FanMode::Extreme || !self.telem_ok {
            return;
        }
        let (passed, slow, peaks) = {
            let Some(guard) = self.fan_guard.as_mut() else {
                return;
            };
            for fan in &self.caps.fans {
                if let Some(rpm) = self.last_thermal.fan(fan.id).and_then(|f| f.rpm) {
                    if let Some((_, peak)) = guard.peak.iter_mut().find(|(id, _)| *id == fan.id) {
                        *peak = (*peak).max(rpm);
                    }
                }
            }
            if now.saturating_duration_since(guard.started).as_millis()
                < FAN_VERIFY_DELAY_MS as u128
            {
                return;
            }
            let mut slow = Vec::new();
            let mut peaks = Vec::new();
            for fan in &self.caps.fans {
                let base = guard
                    .baseline
                    .iter()
                    .find(|(id, _)| *id == fan.id)
                    .and_then(|(_, rpm)| *rpm)
                    .unwrap_or(0);
                let peak = guard
                    .peak
                    .iter()
                    .find(|(id, _)| *id == fan.id)
                    .map(|(_, rpm)| *rpm)
                    .unwrap_or(0);
                let rise = peak.saturating_sub(base);
                let expected = required_fan_rpm(base, fan.max_rpm);
                peaks.push(format!("{} {} RPM", fan.label, peak));
                if peak < expected {
                    let ceiling = fan
                        .max_rpm
                        .map(|v| format!("固件上限 {v} RPM"))
                        .unwrap_or_else(|| "上限未上报".into());
                    slow.push(format!(
                        "{} 峰值 {} RPM（基线 {}，仅 +{}；预期至少 {}，{}）",
                        fan.label, peak, base, rise, expected, ceiling
                    ));
                }
            }
            (!self.caps.fans.is_empty() && slow.is_empty(), slow, peaks)
        };
        if passed {
            if self.fan_verified {
                return;
            }
            self.fan_verified = true;
            let was_warning = self.fan_alert.take().is_some();
            self.log(
                LogLevel::Good,
                format!(
                    "{}双风扇提速核验通过：{}（100% 占空比直驱，已持续保活）",
                    if was_warning {
                        "G 反馈恢复："
                    } else {
                        "G "
                    },
                    peaks.join(" · ")
                ),
            );
        } else {
            self.fan_verified = false;
            let first_failure = self.fan_alert.is_none();
            let message = format!(
                "G 转速反馈低于预期：{}。仍持续发送 100% 指令；请检查供电、散热环境或固件，必要时退出以交还固件。",
                slow.join("；")
            );
            self.fan_alert = Some(message.clone());
            if first_failure {
                self.log(LogLevel::Warn, message);
            }
        }
    }

    fn current_rule_key(&self) -> Option<String> {
        if !self.cfg.auto_enabled {
            return None;
        }
        let game = self.game_in_foreground();
        let on_ac = self.last_system.on_ac;
        let mut parts = Vec::new();
        parts.push(if on_ac { "AC" } else { "BAT" }.to_string());
        if self.cfg.auto_game && game.is_some() {
            parts.push(format!(
                "GAME:{}",
                game.unwrap_or_default().to_ascii_lowercase()
            ));
        }
        if self.cfg.auto_battery && !on_ac {
            parts.push("BATTERY".into());
        }
        Some(parts.join("|"))
    }

    fn game_in_foreground(&self) -> Option<String> {
        if !self.cfg.auto_game {
            return None;
        }
        let exe = self.last_system.foreground_exe.as_deref()?;
        self.cfg
            .game_processes
            .iter()
            .find(|g| g.eq_ignore_ascii_case(exe))
            .cloned()
    }

    fn policy_cpu_temp(&self) -> Option<f32> {
        self.caps
            .sensors
            .iter()
            .find(|s| {
                let l = s.label.to_ascii_lowercase();
                l.contains("cpu") || s.label.contains("处理器")
            })
            .and_then(|s| self.last_thermal.sensor(s.id))
            .or_else(|| self.last_thermal.max_temp())
    }

    fn policy_gpu_temp(&self) -> Option<f32> {
        self.caps
            .sensors
            .iter()
            .find(|s| {
                let l = s.label.to_ascii_lowercase();
                l.contains("gpu") || l.contains("graphics") || s.label.contains("显卡")
            })
            .and_then(|s| self.last_thermal.sensor(s.id))
            .or_else(|| self.last_system.gpu.as_ref().and_then(|g| g.temp_c))
    }

    fn auto_input(&self) -> AutoInput {
        AutoInput {
            on_ac: self.last_system.on_ac,
            battery_pct: self.last_system.battery_pct,
            game_in_foreground: self.game_in_foreground().is_some(),
            cpu_temp_c: self.policy_cpu_temp(),
            gpu_temp_c: self.policy_gpu_temp(),
            cpu_load_pct: self.last_system.cpu_usage_pct,
            gpu_load_pct: self.last_system.gpu.as_ref().and_then(|g| g.util_pct),
            auto_game: self.cfg.auto_game,
            auto_battery: self.cfg.auto_battery,
        }
    }

    /// Intent the hardware is currently believed to be in, used for hysteresis.
    /// Manual/Custom are deliberately mapped to Balanced for policy comparisons.
    fn current_policy_intent(&self) -> ThermalIntent {
        match self.active_scenario {
            Some(ScenarioId::GMode) => ThermalIntent::Performance,
            Some(ScenarioId::Quiet) => ThermalIntent::Quiet,
            _ => ThermalIntent::Balanced,
        }
    }

    fn auto_decision(&self) -> Option<AutoDecision> {
        decide_auto(&self.auto_input(), self.current_policy_intent())
    }

    fn auto_aligned(&self, id: ScenarioId) -> bool {
        self.active_scenario == Some(id)
            && match id {
                ScenarioId::GMode => self.fan_mode == FanMode::Extreme,
                ScenarioId::Smart => self.fan_mode == FanMode::Adaptive,
                _ => self.fan_mode == FanMode::Firmware,
            }
    }

    fn run_automation(&mut self) {
        self.run_automation_with(false);
    }

    /// Used only when the user explicitly enables Auto / clicks the Auto card:
    /// the first decision is applied without dwell so it is visible immediately.
    fn run_automation_immediate(&mut self) {
        self.run_automation_with(true);
    }

    fn run_automation_with(&mut self, immediate: bool) {
        if !self.cfg.auto_enabled {
            self.last_rule_key = None;
            self.pending_rule = None;
            self.auto_pending = None;
            return;
        }
        let Some(decision) = self.auto_decision() else {
            // No usable temperature yet, or the relevant rule is disabled.
            // Never touch hardware from a missing-data state.
            self.pending_rule = None;
            self.auto_pending = None;
            if immediate && self.active_scenario.is_none() {
                if let Err(e) = self
                    .activate_scenario(ScenarioId::Balanced, "自动模式：暂无温度读数，先使用均衡")
                {
                    self.log(LogLevel::Error, format!("自动模式初始化失败：{e}"));
                }
            }
            return;
        };
        let id = decision.scenario;
        let key = format!(
            "{}|AUTO:{}",
            self.current_rule_key().unwrap_or_default(),
            id.key()
        );
        if self.last_rule_key.as_deref() == Some(key.as_str()) && self.auto_aligned(id) {
            self.pending_rule = None;
            self.auto_pending = None;
            return;
        }
        if self.auto_aligned(id) {
            self.last_rule_key = Some(key);
            self.pending_rule = None;
            self.auto_pending = None;
            return;
        }
        let why = format!("自动模式：{}", decision.reason);
        if immediate {
            self.last_rule_key = Some(key);
            self.pending_rule = None;
            self.auto_pending = None;
            if let Err(e) = self.activate_scenario(id, &why) {
                self.log(LogLevel::Error, format!("自动切换失败：{e}"));
            }
            return;
        }
        let now = Instant::now();
        let started = match &self.pending_rule {
            Some((pending_key, since)) if pending_key == &key => *since,
            _ => {
                self.pending_rule = Some((key.clone(), now));
                now
            }
        };
        let elapsed_ms = now.saturating_duration_since(started).as_millis() as u64;
        if elapsed_ms < self.cfg.auto_delay_ms {
            self.auto_pending = Some(format!(
                "{} · 等待确认 {}/{} ms",
                id.name(),
                elapsed_ms,
                self.cfg.auto_delay_ms
            ));
            return;
        }
        // Consume this context. A failed write is logged once rather than
        // hammering firmware on every sample; an explicit context change rearms.
        self.pending_rule = None;
        self.auto_pending = None;
        self.last_rule_key = Some(key);
        if let Err(e) = self.activate_scenario(id, &why) {
            self.log(LogLevel::Error, format!("自动切换失败：{e}"));
        }
    }

    fn tick(&mut self) {
        let started = Instant::now();
        self.seq += 1;
        match self.backend.read_thermal() {
            Ok(t) => {
                self.last_thermal = t;
                self.telem_ok = true;
                self.last_error = None;
            }
            Err(e) => {
                self.telem_ok = false;
                self.last_error = Some(e);
            }
        }
        self.last_system = self.backend.sample_system();
        // Windows power policy is independent from the Dell thermal interface:
        // keep refreshing it even when fan/thermal telemetry is unavailable.
        match self.backend.read_power() {
            Ok(p) => {
                self.power = p;
                self.power_ok = true;
                self.caps.power_read_error = None;
            }
            Err(e) => {
                self.power_ok = false;
                self.caps.power_read_error = Some(e);
            }
        }
        self.observe_fan_feedback(Instant::now());
        // Memory pressure is independent of Dell's thermal interface, so this
        // stays outside telem_ok and is refreshed on every worker tick.
        self.memory.refresh();
        self.run_memory_policy();
        if self.telem_ok {
            self.run_automation();
            self.run_fan_policy();
            self.record_history();
            if self.cfg.telemetry_log {
                if let Err(e) = self.write_csv_row() {
                    if !self.csv_failed_logged {
                        self.csv_failed_logged = true;
                        self.log(LogLevel::Warn, format!("CSV 遥测写入失败：{e}"));
                    }
                }
            }
            self.latency_ms = started.elapsed().as_millis() as u64;
            self.emit_snapshot();
        } else {
            self.latency_ms = started.elapsed().as_millis() as u64;
            self.emit_snapshot();
            // A failed first sample is worth surfacing once per transition.
            if self.seq == 1 {
                if let Some(e) = &self.last_error {
                    self.log(LogLevel::Error, format!("热控遥测读取失败：{e}"));
                }
            }
        }
    }

    fn record_history(&mut self) {
        let wall_ms = unix_ms();
        let uptime_ms = self.start.elapsed().as_millis() as u64;
        let (_, _, sample_time) = local_times();
        let point = HistoryPoint {
            t_ms: uptime_ms,
            wall_ms,
            sample_time,
            cpu_temp: self
                .caps
                .sensors
                .first()
                .and_then(|s| self.last_thermal.sensor(s.id))
                .or_else(|| self.last_thermal.max_temp()),
            gpu_temp: self
                .caps
                .sensors
                .get(1)
                .and_then(|s| self.last_thermal.sensor(s.id))
                .or_else(|| self.last_system.gpu.as_ref().and_then(|g| g.temp_c)),
            fan_rpms: self
                .last_thermal
                .fans
                .iter()
                .filter_map(|f| f.rpm)
                .collect(),
            target_duties: self.targets.iter().map(|(_, d)| *d).collect(),
            cpu_usage: self.last_system.cpu_usage_pct,
            gpu_util: self.last_system.gpu.as_ref().and_then(|g| g.util_pct),
            gpu_power: self.last_system.gpu.as_ref().and_then(|g| g.power_w),
            on_ac: self.last_system.on_ac,
            battery_pct: self.last_system.battery_pct,
            profile_id: self.last_thermal.profile_id,
        };
        if self.history.len() >= HISTORY_CAP {
            self.history.pop_front();
        }
        self.history.push_back(point);
    }

    fn csv_string(&self, point: &HistoryPoint) -> String {
        let mut fan_rpm = String::new();
        let mut fan_duty = String::new();
        for fan in &self.caps.fans {
            let rpm = self
                .last_thermal
                .fan(fan.id)
                .and_then(|f| f.rpm)
                .map(|v| v.to_string())
                .unwrap_or_default();
            let duty = self
                .targets
                .iter()
                .find(|(id, _)| *id == fan.id)
                .map(|(_, d)| d.to_string())
                .unwrap_or_default();
            if !rpm.is_empty() {
                if !fan_rpm.is_empty() {
                    fan_rpm.push(';');
                }
                fan_rpm.push_str(&rpm);
            }
            if !duty.is_empty() {
                if !fan_duty.is_empty() {
                    fan_duty.push(';');
                }
                fan_duty.push_str(&duty);
            }
        }
        let f = |v: Option<f32>| v.map(|x| format!("{x:.1}")).unwrap_or_default();
        let gpu_t = self.last_system.gpu.as_ref().and_then(|g| g.util_pct);
        let gpu_w = self.last_system.gpu.as_ref().and_then(|g| g.power_w);
        format!(
            "{:.1},{:.1},{},{},{:.1},{},{},{:.1}\n",
            point.cpu_temp.unwrap_or(f32::NAN),
            point.gpu_temp.unwrap_or(f32::NAN),
            fan_rpm,
            fan_duty,
            point.cpu_usage,
            f(gpu_t),
            f(gpu_w),
            point.battery_pct.unwrap_or(f32::NAN),
        )
    }

    fn write_csv_row(&mut self) -> Result<(), String> {
        let (date, _, _) = local_times();
        if self.csv_day != date {
            self.csv_day = date.clone();
        }
        let path = self
            .paths
            .telemetry_dir()
            .join(format!("telemetry-{date}.csv"));
        let new_file = !path.exists() || fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(true);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        if new_file {
            writeln!(
                file,
                "time,awcc_profile,cpu_temp_c,gpu_temp_c,fan_rpms,fan_duty_targets_pct,cpu_usage_pct,gpu_usage_pct,gpu_power_w,battery_pct"
            )
            .map_err(|e| e.to_string())?;
        }
        let Some(point) = self.history.back() else {
            return Ok(());
        };
        let line = format!(
            "{},0x{:02X},{}",
            point.sample_time,
            point.profile_id,
            self.csv_string(point)
        );
        file.write_all(line.as_bytes()).map_err(|e| e.to_string())
    }

    fn export_csv(&self, path: &PathBuf) {
        let result = (|| -> Result<(), String> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = String::new();
            out.push_str(&format!(
                "# GaleDeck telemetry export | backend={} | model={} | samples={}\n",
                self.caps.backend,
                self.caps.model,
                self.history.len()
            ));
            out.push_str("time,awcc_profile,cpu_temp_c,gpu_temp_c,fan_rpms,fan_duty_targets_pct,cpu_usage_pct,gpu_usage_pct,gpu_power_w,battery_pct\n");
            for point in &self.history {
                let row = self.csv_string(point);
                out.push_str(&format!(
                    "{},0x{:02X},{}",
                    point.sample_time, point.profile_id, row
                ));
            }
            fs::write(path, out).map_err(|e| e.to_string())
        })();
        match result {
            Ok(()) => self.log(
                LogLevel::Good,
                format!(
                    "已导出 {} 条遥测样本 → {}",
                    self.history.len(),
                    path.display()
                ),
            ),
            Err(e) => self.log(LogLevel::Error, format!("导出失败：{e}")),
        }
    }

    fn export_preset(&self, path: &PathBuf) {
        match self.cfg.export_preset(path) {
            Ok(()) => self.log(
                LogLevel::Good,
                format!(
                    "预设已导出 → {}（{} 条游戏规则；不包含机器专属回滚快照）",
                    path.display(),
                    self.cfg.game_processes.len()
                ),
            ),
            Err(e) => self.log(LogLevel::Error, format!("导出预设失败：{e}")),
        }
    }

    fn import_preset(&mut self, path: &PathBuf) {
        let imported = match Config::import_preset(path) {
            Ok(cfg) => cfg,
            Err(e) => {
                self.log(LogLevel::Error, e);
                self.emit_snapshot();
                return;
            }
        };
        let label = format!(
            "{} 调校 · {} 条游戏规则 · 自动托管 {}",
            match imported.fan_mode {
                FanMode::Firmware => "固件",
                FanMode::Adaptive => "智能闭环",
                FanMode::Manual => "手动定速",
                FanMode::Extreme => "G 模式",
            },
            imported.game_processes.len(),
            if imported.auto_enabled { "开" } else { "关" }
        );
        let imported_mode = imported.fan_mode;
        let imported_power = imported.power_tuning.clone().clamped();
        let keep_theme = self.cfg.theme.clone();
        // This is an explicit user import: replace preferences, then apply the
        // profile's tuning. Always re-clamp at the hardware boundary. Appearance
        // is local UI state and is not part of a tuning preset.
        self.cfg = imported;
        self.cfg.theme = keep_theme;
        self.last_rule_key = None;
        self.pending_rule = None;
        self.auto_pending = None;
        let mut problems = Vec::new();
        let fan_result = match imported_mode {
            FanMode::Firmware => self.activate_scenario(ScenarioId::Balanced, "导入预设：固件正常"),
            mode => self.activate_fan_mode(mode),
        };
        if let Err(e) = fan_result {
            problems.push(format!("散热应用：{e}"));
        }
        match self.backend.write_power(&imported_power) {
            Ok(()) => {
                self.power = imported_power.clone();
                self.power_ok = true;
                self.cfg.power_tuning = imported_power;
            }
            Err(e) => problems.push(format!("电源调校：{e}")),
        }
        if let Err(e) = self.save_cfg() {
            problems.push(format!("保存配置：{e}"));
        }
        // An explicit import is a manual choice in the current power/game
        // context. Only a later context transition may trigger auto rules.
        self.last_rule_key = self.current_rule_key();
        if problems.is_empty() {
            self.log(
                LogLevel::Good,
                format!("预设已导入并应用：{label}。预设不含旧机器的回滚快照"),
            );
        } else {
            self.log(
                LogLevel::Warn,
                format!("预设已载入，但部分调校未生效：{}", problems.join("；")),
            );
        }
        self.emit_snapshot();
    }

    /// Only used by an explicit QuitGracefully. Ordinary WorkerHandle::join
    /// keeps its non-restoring CLI semantics.
    fn shutdown_release(&mut self) {
        if self.owned || self.rollback_captured {
            self.restore_baseline();
        } else {
            if self.cfg.auto_enabled {
                self.cfg.auto_enabled = false;
                let _ = self.save_cfg();
            }
            self.log(LogLevel::Info, "退出：没有待交还的硬件接管，固件保持原状态");
        }
    }

    fn apply_power_manual(&mut self, settings: PowerSettings) -> Result<(), String> {
        let p = settings.clamped();
        self.ensure_rollback()?;
        self.backend
            .write_power(&p)
            .map_err(|e| format!("应用 Windows 电源调校失败：{e}"))?;
        self.power = p.clone();
        self.power_ok = true;
        self.cfg.power_tuning = p.clone();
        self.owned = true;
        if let Err(e) = self.save_cfg() {
            self.log(LogLevel::Warn, e);
        }
        self.log(
            LogLevel::Good,
            format!(
                "深度调校已生效：插电 睿频[{}] EPP {} 上限 {}% · 电池 睿频[{}] EPP {} 上限 {}%",
                boost_name(p.boost_ac),
                p.epp_ac,
                p.max_ac,
                boost_name(p.boost_dc),
                p.epp_dc,
                p.max_dc
            ),
        );
        self.last_rule_key = self.current_rule_key();
        Ok(())
    }

    fn restore_baseline(&mut self) {
        match Rollback::load(&self.paths) {
            Some(rb) => {
                let mut ok = true;
                if let Err(e) = self.backend.set_profile(rb.profile_id) {
                    ok = false;
                    self.log(LogLevel::Error, format!("恢复 AWCC 配置失败：{e}"));
                }
                if ok {
                    self.last_thermal.profile_id = rb.profile_id;
                }
                if rb.profile_id == CUSTOM_PROFILE {
                    for (fan_id, duty) in &rb.fan_boost {
                        if let Err(e) = self.backend.set_fan_percent(*fan_id, *duty) {
                            ok = false;
                            self.log(LogLevel::Error, format!("恢复风扇 {fan_id} 失败：{e}"));
                        }
                    }
                }
                if rb.power_valid {
                    if let Err(e) = self.backend.write_power(&rb.power) {
                        ok = false;
                        self.log(LogLevel::Error, format!("恢复 Windows 电源策略失败：{e}"));
                    } else {
                        self.power = rb.power.clone();
                        self.power_ok = true;
                    }
                }
                if rb.gpu_valid {
                    let original = GpuOffsets {
                        core_mhz: rb.gpu_core_offset_mhz,
                        mem_mhz: rb.gpu_mem_offset_mhz,
                    };
                    match self.backend.write_gpu_offsets(original) {
                        Ok(()) => {
                            self.gpu.current = original;
                            self.gpu.applied = false;
                            self.gpu.error = None;
                        }
                        Err(e) => {
                            ok = false;
                            self.log(LogLevel::Error, format!("恢复 GPU 驱动偏移失败：{e}"));
                        }
                    }
                }
                if ok {
                    Rollback::remove(&self.paths);
                    self.rollback_captured = false;
                    self.owned = false;
                    self.fan_mode = FanMode::Firmware;
                    self.active_scenario = None;
                    self.targets.clear();
                    self.last_applied.clear();
                    self.failsafe_active = false;
                    self.last_rule_key = None;
                    self.clear_fan_guard();
                    self.smart_status = None;
                    self.last_smart_at = None;
                    self.smart = SmartController::default();
                    self.pending_rule = None;
                    self.auto_pending = None;
                    self.cfg.auto_enabled = false;
                    self.cfg.fan_mode = FanMode::Firmware;
                    let _ = self.save_cfg();
                    self.log(
                        LogLevel::Good,
                        format!(
                            "已恢复接管前状态：AWCC 0x{:02X}{}；自动切换已暂停",
                            rb.profile_id,
                            format!(
                                "{}，{}",
                                if rb.power_valid {
                                    "，Windows 电源策略已还原"
                                } else {
                                    "，电源策略未改动"
                                },
                                if rb.gpu_valid {
                                    "GPU 偏移已还原"
                                } else {
                                    "GPU 偏移未改动"
                                }
                            )
                        ),
                    );
                } else {
                    self.log(
                        LogLevel::Warn,
                        "恢复未全部完成，回滚快照仍保留，可再次点击恢复",
                    );
                }
            }
            None => {
                // Nothing was captured: return thermal control to a safe, known firmware profile.
                match self
                    .backend
                    .set_profile(self.caps.balanced_profile)
                    .and_then(|_| {
                        self.last_thermal.profile_id = self.caps.balanced_profile;
                        self.cfg.auto_enabled = false;
                        self.cfg.fan_mode = FanMode::Firmware;
                        self.save_cfg()
                    }) {
                    Ok(()) => {
                        self.fan_mode = FanMode::Firmware;
                        self.active_scenario = None;
                        self.targets.clear();
                        self.last_applied.clear();
                        self.owned = false;
                        self.last_rule_key = None;
                        self.clear_fan_guard();
                        self.pending_rule = None;
                        self.auto_pending = None;
                        self.log(
                            LogLevel::Good,
                            format!(
                                "未发现接管记录：已将 AWCC 热策略恢复到均衡配置 0x{:02X}，电源策略保持原样",
                                self.caps.balanced_profile
                            ),
                        );
                    }
                    Err(e) => self.log(LogLevel::Error, format!("恢复固件均衡配置失败：{e}")),
                }
            }
        }
        self.emit_snapshot();
    }

    fn emit_snapshot(&self) {
        let mut memory = self.memory.status.clone();
        memory.auto_enabled = self.cfg.memory_auto;
        memory.threshold_pct = self.cfg.memory_threshold;
        memory.interval_min = self.cfg.memory_interval_min;
        memory.mask = self.cfg.memory_mask;
        memory.next_clean_ms = self
            .memory
            .cooldown_remaining_ms(self.cfg.memory_interval_min)
            .map(|ms| unix_ms().saturating_add(ms));
        let snap = Snapshot {
            seq: self.seq,
            wall_ms: unix_ms(),
            uptime_ms: self.start.elapsed().as_millis() as u64,
            caps: self.caps.clone(),
            thermal: self.last_thermal.clone(),
            system: self.last_system.clone(),
            power: self.power.clone(),
            active_scenario: self.active_scenario,
            fan_mode: self.fan_mode,
            targets: self
                .targets
                .iter()
                .map(|(fan_id, percent)| FanTarget {
                    fan_id: *fan_id,
                    percent: *percent,
                })
                .collect(),
            owned: self.owned,
            telemetry_ok: self.telem_ok,
            error: self.last_error.clone(),
            latency_ms: self.latency_ms,
            auto_enabled: self.cfg.auto_enabled,
            auto_game: self.cfg.auto_game,
            auto_battery: self.cfg.auto_battery,
            power_link: self.cfg.power_link,
            curve: self.cfg.curve.clone(),
            manual: vec![self.cfg.manual_cpu, self.cfg.manual_gpu],
            telemetry_log: self.cfg.telemetry_log,
            rollback_available: self.rollback_captured,
            fan_alert: self.fan_alert.clone(),
            fan_verified: self.fan_verified,
            auto_pending: self.auto_pending.clone(),
            close_to_tray: self.cfg.close_to_tray,
            game_processes: self.cfg.game_processes.clone(),
            auto_delay_ms: self.cfg.auto_delay_ms,
            gpu: self.gpu.clone(),
            smart: self.smart_status.clone(),
            notice: None,
            control_mode: if self.cfg.auto_enabled {
                ControlMode::Auto
            } else {
                ControlMode::Manual
            },
            theme: self.cfg.theme.clone(),
            memory,
        };
        let _ = self.tx.send(Event::Snapshot(Box::new(snap)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockBackend;
    use std::sync::mpsc;

    fn temp_paths(tag: &str) -> AppPaths {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!(
                "galedeck-test-{tag}-{}-{}",
                std::process::id(),
                unix_ms()
            ));
        AppPaths::from_base(base)
    }

    fn make_agent(tag: &str) -> (Agent, Receiver<Event>) {
        let paths = temp_paths(tag);
        let cfg = Config::default();
        let (tx, rx) = mpsc::channel();
        let agent = Agent::new(Box::new(MockBackend::new()), cfg, paths, tx).unwrap();
        (agent, rx)
    }

    #[test]
    fn scenario_writes_profile_power_and_captures_rollback() {
        let (mut a, _rx) = make_agent("scenario");
        a.tick();
        a.activate_scenario(ScenarioId::GMode, "test").unwrap();
        assert_eq!(a.last_thermal.profile_id, CUSTOM_PROFILE);
        assert_eq!(a.fan_mode, FanMode::Extreme);
        assert_eq!(a.active_scenario, Some(ScenarioId::GMode));
        assert_eq!(a.targets, vec![(50, 100), (51, 100)]);
        assert_eq!(a.power.boost_ac, 5);
        assert!(a.rollback_captured);
        assert!(Rollback::load(&a.paths).is_some());
        assert_eq!(
            Rollback::load(&a.paths).unwrap().profile_id,
            BALANCED_PROFILE
        );
    }

    #[test]
    fn g_extreme_reapplies_full_fans_and_recovers_drift() {
        let (mut a, _rx) = make_agent("g-extreme-pump");
        a.tick();
        a.activate_fan_mode(FanMode::Extreme).unwrap();
        let first_write = a.last_fan_write.expect("first G write");
        std::thread::sleep(Duration::from_millis(2));
        a.tick();
        // Identical targets must still be pushed again to keep the EC awake.
        assert!(a.last_fan_write.expect("keep-alive write") > first_write);
        assert_eq!(a.targets, vec![(50, 100), (51, 100)]);
        assert_eq!(a.backend.read_thermal().unwrap().profile_id, CUSTOM_PROFILE);
        // An external profile change is pulled back to Custom on the next tick.
        a.backend.set_profile(G_MODE_PROFILE).unwrap();
        a.tick();
        assert_eq!(a.fan_mode, FanMode::Extreme);
        assert_eq!(a.backend.read_thermal().unwrap().profile_id, CUSTOM_PROFILE);
        assert_eq!(a.targets, vec![(50, 100), (51, 100)]);
        // Leaving G returns to the normal firmware policy.
        a.activate_scenario(ScenarioId::Balanced, "test").unwrap();
        assert_eq!(a.fan_mode, FanMode::Firmware);
        assert!(a.targets.is_empty());
        assert_eq!(
            a.backend.read_thermal().unwrap().profile_id,
            BALANCED_PROFILE
        );
    }

    #[test]
    fn manual_fans_use_custom_and_restore_returns_to_baseline() {
        let (mut a, _rx) = make_agent("manual");
        a.tick();
        a.handle(Command::SetManualFans { cpu: 72, gpu: 64 });
        assert_eq!(a.fan_mode, FanMode::Manual);
        assert_eq!(a.active_scenario, Some(ScenarioId::Manual));
        assert_eq!(a.last_thermal.profile_id, CUSTOM_PROFILE);
        assert_eq!(a.targets, vec![(50, 72), (51, 64)]);
        a.tick();
        assert_eq!(a.last_applied, vec![(50, 72), (51, 64)]);
        a.restore_baseline();
        assert_eq!(a.last_thermal.profile_id, BALANCED_PROFILE);
        assert!(!a.rollback_captured);
        assert_eq!(a.fan_mode, FanMode::Firmware);
    }

    #[test]
    fn curve_mode_reacts_to_temperature_and_clamps() {
        let (mut a, _rx) = make_agent("curve");
        a.tick();
        a.activate_fan_mode(FanMode::Adaptive).unwrap();
        assert_eq!(a.fan_mode, FanMode::Adaptive);
        assert_eq!(a.last_thermal.profile_id, CUSTOM_PROFILE);
        let expected = eval_curve(&a.cfg.curve, a.last_thermal.sensor(257).unwrap());
        assert_eq!(a.active_scenario, Some(ScenarioId::Smart));
        assert!(a.smart_status.is_some());
        // The temperature curve is the floor; measured demand may add more
        // airflow immediately through feed-forward.
        assert!(a.targets[0].1 >= expected && a.targets[0].1 <= 100);
        // Very low, dangerous manual commands must still clamp to 30%.
        a.handle(Command::SetManualFans { cpu: 1, gpu: 0 });
        assert_eq!(a.last_applied, vec![(50, 30), (51, 30)]);
    }

    #[test]
    fn curve_failsafe_forces_full_speed() {
        let caps = MockBackend::new().probe().unwrap();
        let thermal = ThermalReading {
            profile_id: 0,
            fans: vec![],
            sensors: vec![
                SensorReading {
                    id: 257,
                    celsius: Some(95.0),
                },
                SensorReading {
                    id: 262,
                    celsius: Some(60.0),
                },
            ],
        };
        let out =
            compute_fan_targets(&caps, &thermal, FanMode::Adaptive, &CURVE_QUIET, &[]).unwrap();
        assert_eq!(out, vec![(50, 100), (51, 100)]);
    }

    #[test]
    fn config_roundtrip() {
        let paths = temp_paths("config");
        let mut cfg = Config::default();
        cfg.curve = vec![31, 35, 49, 61, 80, 99];
        cfg.manual_cpu = 77;
        cfg.auto_enabled = true;
        cfg.theme = "ember".into();
        cfg.power_tuning.epp_ac = 12;
        cfg.save(&paths).unwrap();
        let got = Config::load(&paths);
        assert_eq!(got.curve, cfg.curve);
        assert_eq!(got.manual_cpu, 77);
        assert!(got.auto_enabled);
        assert_eq!(got.theme, "ember");
        assert_eq!(got.power_tuning.epp_ac, 12);
    }

    #[test]
    fn curve_interpolation_boundaries_and_bad_input() {
        let curve = [30, 40, 50, 60, 70, 100];
        assert_eq!(eval_curve(&curve, f32::NAN), 30);
        assert_eq!(eval_curve(&curve, 20.0), 30);
        assert_eq!(eval_curve(&curve, 40.0), 30);
        assert_eq!(eval_curve(&curve, 46.0), 35);
        assert_eq!(eval_curve(&curve, 96.0), 100);
        assert_eq!(eval_curve(&curve, 110.0), 100);
        // Malformed curves fail loudly toward maximum cooling.
        assert_eq!(eval_curve(&curve[..3], 60.0), 100);
        // Below 35/25% would be clamped, never written as zero.
        let low = [0, 1, 2, 3, 4, 5];
        assert_eq!(eval_curve(&low, 20.0), 30);
        assert_eq!(eval_curve(&low, 100.0), 30);
    }

    #[test]
    fn power_settings_are_bounded_before_apply() {
        let wild = PowerSettings {
            boost_ac: 99,
            boost_dc: 7,
            epp_ac: 250,
            epp_dc: 0,
            max_ac: 5,
            max_dc: 240,
        }
        .clamped();
        assert_eq!(wild.boost_ac, 6);
        assert_eq!(wild.boost_dc, 6);
        assert_eq!(wild.epp_ac, 100);
        assert_eq!(wild.epp_dc, 0);
        assert_eq!(wild.max_ac, 25);
        assert_eq!(wild.max_dc, 100);
        let (mut a, _rx) = make_agent("power-clamp");
        a.tick();
        a.handle(Command::ApplyPower(wild));
        assert_eq!(a.power, a.cfg.power_tuning);
        assert_eq!(a.cfg.power_tuning.max_ac, 25);
    }

    #[test]
    fn worker_applies_batched_commands_in_order_and_exports_valid_csv() {
        use std::sync::mpsc::RecvTimeoutError;
        let paths = temp_paths("worker");
        let worker = spawn_worker(Box::new(MockBackend::new()), paths.clone());
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut latest: Option<Snapshot> = None;
        while latest.is_none() && Instant::now() < deadline {
            if let Some(ev) = worker.recv_timeout(Duration::from_millis(200)) {
                if let Event::Snapshot(s) = ev {
                    latest = Some(*s);
                }
            }
        }
        let first_seq = latest.expect("initial snapshot").seq;
        let duties = vec![34, 40, 48, 60, 76, 100];
        assert!(worker.send(Command::SetCurve {
            duties: duties.clone(),
            name: "test".into()
        }));
        assert!(worker.send(Command::SetFanMode(FanMode::Adaptive)));
        assert!(worker.send(Command::Tick));
        assert!(worker.send(Command::Barrier { id: 7 }));
        let mut latest: Option<Snapshot> = None;
        let mut synced = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !synced && Instant::now() < deadline {
            match worker.recv_timeout(Duration::from_millis(200)) {
                Some(Event::Snapshot(s)) => latest = Some(*s),
                Some(Event::Barrier(7)) => synced = true,
                Some(Event::Fatal(e)) => panic!("worker fatal: {e}"),
                Some(_) => {}
                None => {}
            }
        }
        assert!(synced, "barrier ack");
        let snap = latest.expect("updated snapshot");
        assert!(snap.seq > first_seq);
        assert_eq!(snap.fan_mode, FanMode::Adaptive);
        assert_eq!(snap.active_scenario, Some(ScenarioId::Smart));
        assert!(snap.smart.is_some());
        assert!(snap.owned && snap.rollback_available);
        assert_eq!(snap.curve, duties);
        assert_eq!(snap.targets.len(), 2);
        assert!(snap.targets.iter().all(|t| (30..=100).contains(&t.percent)));

        let export = paths.exports_dir().join("worker.csv");
        assert!(worker.send(Command::ExportCsv {
            path: export.clone()
        }));
        assert!(worker.send(Command::Barrier { id: 8 }));
        let mut synced = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !synced && Instant::now() < deadline {
            if let Some(Event::Barrier(8)) = worker.recv_timeout(Duration::from_millis(200)) {
                synced = true;
            }
        }
        worker.join();
        assert!(synced, "export barrier ack");
        let text = fs::read_to_string(&export).expect("export written");
        let rows: Vec<Vec<&str>> = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .map(|l| l.split(',').collect())
            .collect();
        assert!(rows.len() >= 2, "header and at least one sample");
        assert_eq!(rows[0].len(), 10);
        assert_eq!(rows[0][0], "time");
        assert_eq!(rows[0][9], "battery_pct");
        for row in &rows[1..] {
            assert_eq!(row.len(), 10, "aligned row: {row:?}");
            row[2].parse::<f32>().expect("cpu temp numeric");
            row[3].parse::<f32>().expect("gpu temp numeric");
            assert!(row[1].starts_with("0x"));
        }
        assert_eq!(rows.last().unwrap()[1], "0x00");
        let _ = RecvTimeoutError::Timeout;
    }

    #[test]
    fn automation_debounces_game_launches_and_keeps_manual_choice() {
        let (mut a, _rx) = make_agent("automation-dwell");
        a.tick();
        a.cfg.auto_enabled = true;
        a.cfg.auto_game = true;
        a.cfg.auto_battery = true;
        a.cfg.auto_delay_ms = 45;
        a.last_system.on_ac = true;
        a.last_system.foreground_exe = Some("cyberpunk2077.exe".into());
        a.run_automation();
        assert!(a.active_scenario.is_none());
        assert!(a.pending_rule.is_some());
        assert!(a.auto_pending.is_some());

        // Replacing the foreground game restarts the dwell timer. A quick
        // alt-tab sequence must not repeatedly reprogram the firmware.
        a.last_system.foreground_exe = Some("GTA5.exe".into());
        a.run_automation();
        assert!(a.active_scenario.is_none());
        thread::sleep(Duration::from_millis(12));
        a.run_automation();
        assert!(a.active_scenario.is_none());
        assert!(a.pending_rule.is_some());

        // Once the same context has survived the full window, G is applied.
        if let Some((_, since)) = a.pending_rule.as_mut() {
            *since = Instant::now() - Duration::from_millis(100);
        }
        a.run_automation();
        assert_eq!(a.active_scenario, Some(ScenarioId::GMode));
        assert_eq!(a.fan_mode, FanMode::Extreme);

        // A deliberate manual override hard-locks Manual mode: neither the next
        // tick nor a later power/game context change may steal it back.
        a.handle(Command::SetScenario(ScenarioId::Quiet));
        assert_eq!(a.active_scenario, Some(ScenarioId::Quiet));
        assert!(!a.cfg.auto_enabled);
        a.last_system.foreground_exe = Some("galedeck.exe".into());
        a.run_automation();
        assert_eq!(a.active_scenario, Some(ScenarioId::Quiet));
        assert_ne!(a.fan_mode, FanMode::Extreme);
        a.last_system.on_ac = false;
        a.run_automation();
        assert_eq!(a.active_scenario, Some(ScenarioId::Quiet));

        // Re-enabling Auto applies the current context immediately. On battery
        // with light load it settles on Quiet, then debounces back to Balanced
        // on AC and to G when a game returns to the foreground.
        a.last_system.cpu_usage_pct = 15.0;
        a.last_system.gpu = None;
        a.handle(Command::SetAuto {
            enabled: true,
            game: true,
            battery: true,
        });
        assert!(a.cfg.auto_enabled);
        assert_eq!(a.active_scenario, Some(ScenarioId::Quiet));

        a.last_system.on_ac = true;
        a.run_automation();
        if let Some((_, since)) = a.pending_rule.as_mut() {
            *since = Instant::now() - Duration::from_millis(100);
        }
        a.run_automation();
        assert_eq!(a.active_scenario, Some(ScenarioId::Balanced));

        a.last_system.foreground_exe = Some("cyberpunk2077.exe".into());
        a.run_automation();
        if let Some((_, since)) = a.pending_rule.as_mut() {
            *since = Instant::now() - Duration::from_millis(100);
        }
        a.run_automation();
        assert_eq!(a.active_scenario, Some(ScenarioId::GMode));
        assert_eq!(a.fan_mode, FanMode::Extreme);
    }

    #[test]
    fn auto_card_enables_auto_mode_and_manual_choice_locks_it() {
        let (mut a, _rx) = make_agent("auto-card-lock");
        a.tick();
        a.last_system.on_ac = true;
        a.last_system.foreground_exe = Some("galedeck.exe".into());
        a.last_system.cpu_usage_pct = 15.0;
        a.last_system.gpu = None;
        a.handle(Command::SetScenario(ScenarioId::Smart));
        assert!(a.cfg.auto_enabled);
        assert_eq!(a.active_scenario, Some(ScenarioId::Balanced));

        // Manual scenario, fan mode and manual fan values each lock Auto off.
        a.handle(Command::SetScenario(ScenarioId::Quiet));
        assert!(!a.cfg.auto_enabled);
        assert_eq!(a.active_scenario, Some(ScenarioId::Quiet));

        a.handle(Command::SetScenario(ScenarioId::Smart));
        assert!(a.cfg.auto_enabled);
        a.handle(Command::SetFanMode(FanMode::Manual));
        assert!(!a.cfg.auto_enabled);
        assert_eq!(a.fan_mode, FanMode::Manual);

        a.handle(Command::SetScenario(ScenarioId::Smart));
        assert!(a.cfg.auto_enabled);
        a.handle(Command::SetManualFans { cpu: 61, gpu: 59 });
        assert!(!a.cfg.auto_enabled);
        assert_eq!(a.fan_mode, FanMode::Manual);
    }

    #[test]
    fn theme_command_persists_and_emits_snapshot() {
        let (mut a, rx) = make_agent("theme-command");
        a.handle(Command::SetTheme("红蓝".into()));
        assert_eq!(a.cfg.theme, "crimson");
        let mut saw = false;
        while let Ok(ev) = rx.try_recv() {
            if let Event::Snapshot(s) = ev {
                saw = true;
                assert_eq!(s.theme, "crimson");
                assert_eq!(s.control_mode, ControlMode::Manual);
            }
        }
        assert!(saw, "theme change must emit a snapshot");
        a.handle(Command::SetTheme("ember".into()));
        assert_eq!(a.cfg.theme, "ember");
        a.handle(Command::SetTheme("unknown".into()));
        assert_eq!(a.cfg.theme, "cool");
    }

    #[test]
    fn fan_feedback_threshold_scales_with_advertised_ceiling() {
        assert_eq!(required_fan_rpm(1_500, Some(4_800)), 3_840);
        assert_eq!(required_fan_rpm(3_700, Some(4_800)), 4_000);
        // At high RPM there is little headroom: do not invent an impossible rise.
        assert_eq!(required_fan_rpm(4_500, Some(4_800)), 4_260);
        // Unknown or implausible ceilings fall back to a measured rise.
        assert_eq!(required_fan_rpm(1_500, None), 1_800);
        assert_eq!(required_fan_rpm(1_500, Some(0xFFFF_FFFF)), 1_800);
    }

    #[test]
    fn g_feedback_requires_both_fans_and_warns_while_keepalive_continues() {
        let (mut a, _rx) = make_agent("g-feedback");
        a.tick();
        a.activate_fan_mode(FanMode::Extreme).unwrap();
        let base: Vec<u32> = {
            let guard = a.fan_guard.as_ref().expect("verification guard");
            assert_eq!(guard.peak.len(), 2);
            guard.peak.iter().map(|(_, rpm)| *rpm).collect()
        };
        assert!(base.iter().all(|rpm| *rpm < 3500));
        // The grace period must never report success from the command alone.
        a.observe_fan_feedback(Instant::now());
        assert!(!a.fan_verified && a.fan_alert.is_none());
        let now = Instant::now();
        a.fan_guard.as_mut().unwrap().started =
            now - Duration::from_millis(FAN_VERIFY_DELAY_MS + 100);
        a.last_thermal.fans[0].rpm = Some(base[0] + 100);
        a.last_thermal.fans[1].rpm = Some(base[1] + 90);
        a.observe_fan_feedback(now);
        assert!(!a.fan_verified);
        let alert = a.fan_alert.clone().expect("stalled fans are surfaced");
        assert!(
            alert.contains("CPU 风扇") && alert.contains("GPU 风扇"),
            "{alert}"
        );
        // The warning does not stop the periodic 100% writes.
        let before = a.last_fan_write.expect("G write timestamp");
        thread::sleep(Duration::from_millis(2));
        a.run_extreme_policy();
        assert_eq!(a.fan_mode, FanMode::Extreme);
        assert_eq!(a.targets, vec![(50, 100), (51, 100)]);
        assert!(a.last_fan_write.unwrap() > before);
        assert!(a.fan_alert.is_some());
        // Independent RPM increases on both fans clear the warning.
        let cpu_target = required_fan_rpm(base[0], a.caps.fans[0].max_rpm);
        let gpu_target = required_fan_rpm(base[1], a.caps.fans[1].max_rpm);
        a.last_thermal.fans[0].rpm = Some(cpu_target + 80);
        a.last_thermal.fans[1].rpm = Some(gpu_target + 80);
        a.observe_fan_feedback(Instant::now());
        assert!(a.fan_verified && a.fan_alert.is_none());
        // Leaving G clears the verification state for the next session.
        a.activate_scenario(ScenarioId::Balanced, "test").unwrap();
        assert!(!a.fan_verified && a.fan_alert.is_none());
    }

    #[test]
    fn presets_roundtrip_without_rollback_and_reject_bad_files() {
        let paths = temp_paths("preset-io");
        let out = paths.exports_dir().join("portable.galedeck.ini");
        paths.ensure().unwrap();
        let (mut a, _rx) = make_agent("preset-import");
        a.tick();
        a.cfg.auto_enabled = true;
        a.cfg.auto_delay_ms = 1800;
        a.cfg.close_to_tray = false;
        a.cfg.fan_mode = FanMode::Manual;
        a.cfg.manual_cpu = 63;
        a.cfg.manual_gpu = 71;
        a.cfg.curve = vec![34, 39, 47, 60, 78, 96];
        a.cfg.curve_name = "便携测试".into();
        a.cfg.game_processes.push("MyIndie.exe".into());
        a.cfg.power_tuning = PowerSettings {
            boost_ac: 5,
            boost_dc: 3,
            epp_ac: 15,
            epp_dc: 42,
            max_ac: 88,
            max_dc: 80,
        };
        a.cfg.export_preset(&out).unwrap();
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("# GaleDeck preset v1\npreset_version=1\n"));
        assert!(!text.contains("rollback") && !text.contains("profile_id"));
        let got = Config::import_preset(&out).unwrap();
        assert_eq!(got.manual_gpu, 71);
        assert_eq!(got.auto_delay_ms, 1800);
        assert!(!got.close_to_tray);
        assert_eq!(got.curve, a.cfg.curve);
        assert_eq!(got.curve_name, "便携测试");
        assert!(got.game_processes.iter().any(|g| g == "MyIndie.exe"));
        assert_eq!(got.power_tuning.epp_dc, 42);
        assert_eq!(got.power_tuning.max_ac, 88);

        // Importing is applied through the same bounded hardware path.
        a.activate_scenario(ScenarioId::Balanced, "baseline")
            .unwrap();
        a.handle(Command::ImportPreset { path: out.clone() });
        assert_eq!(a.cfg.manual_cpu, 63);
        assert_eq!(a.fan_mode, FanMode::Manual);
        assert_eq!(a.last_thermal.profile_id, CUSTOM_PROFILE);
        assert_eq!(a.targets, vec![(50, 63), (51, 71)]);
        assert_eq!(a.power.epp_dc, 42);
        // Applying imported tuning is an explicit choice in this context;
        // automation must not immediately overwrite it with Balanced.
        assert_eq!(a.last_rule_key.as_deref(), Some("AC"));
        a.run_automation();
        assert_eq!(a.fan_mode, FanMode::Manual);
        let saved = Config::load(&a.paths);
        assert_eq!(saved.manual_gpu, 71);
        assert_eq!(saved.auto_delay_ms, 1800);

        let not_preset = paths.exports_dir().join("foreign.ini");
        fs::write(&not_preset, "# another app\nfan_mode=manual\n").unwrap();
        assert!(Config::import_preset(&not_preset).is_err());
        let incomplete = paths.exports_dir().join("incomplete.ini");
        fs::write(&incomplete, text.replace("fan_mode=manual\n", "")).unwrap();
        assert!(Config::import_preset(&incomplete)
            .unwrap_err()
            .contains("缺少字段"));
    }

    #[test]
    fn gpu_offsets_follow_g_mode_manual_apply_and_graceful_rollback() {
        let (mut a, _rx) = make_agent("gpu-offsets");
        a.tick();
        a.activate_scenario(ScenarioId::GMode, "test").unwrap();
        assert!(a.gpu.supported && a.gpu.applied);
        assert_eq!(
            a.gpu.current,
            GpuOffsets {
                core_mhz: GPU_DEFAULT_CORE_MHZ,
                mem_mhz: GPU_DEFAULT_MEM_MHZ
            }
        );
        assert_eq!(a.backend.read_gpu_offsets().unwrap(), a.gpu.current);
        let rb = Rollback::load(&a.paths).unwrap();
        assert!(rb.gpu_valid);
        assert_eq!(rb.gpu_core_offset_mhz, 0);
        assert_eq!(rb.gpu_mem_offset_mhz, 0);

        // Non-G scenarios restore the original driver offsets.
        a.activate_scenario(ScenarioId::Balanced, "test").unwrap();
        assert!(!a.gpu.applied);
        assert_eq!(a.backend.read_gpu_offsets().unwrap(), GpuOffsets::default());

        // Manual tuning is immediate, bounded, persisted and read back.
        a.handle(Command::ApplyGpuTuning {
            enabled: true,
            core_mhz: 80,
            mem_mhz: -100,
        });
        assert!(a.gpu.applied);
        assert_eq!(
            a.gpu.current,
            GpuOffsets {
                core_mhz: 80,
                mem_mhz: -100
            }
        );
        assert_eq!(Config::load(&a.paths).gpu_core_mhz, 80);
        a.handle(Command::ApplyGpuTuning {
            enabled: true,
            core_mhz: 9999,
            mem_mhz: 0,
        });
        assert_eq!(
            a.gpu.current,
            GpuOffsets {
                core_mhz: 80,
                mem_mhz: -100
            }
        );

        // Graceful GUI exit hands the driver offsets back.
        a.shutdown_release();
        assert!(!a.gpu.applied);
        assert_eq!(a.backend.read_gpu_offsets().unwrap(), GpuOffsets::default());
        assert!(Rollback::load(&a.paths).is_none());

        // Disabling GPU tuning leaves G cooling intact but restores offsets.
        a.activate_scenario(ScenarioId::GMode, "test").unwrap();
        assert!(a.gpu.applied);
        a.handle(Command::ApplyGpuTuning {
            enabled: false,
            core_mhz: 120,
            mem_mhz: 300,
        });
        assert!(!a.cfg.gpu_tuning && !a.gpu.applied);
        assert_eq!(a.fan_mode, FanMode::Extreme);
        assert_eq!(a.backend.read_gpu_offsets().unwrap(), GpuOffsets::default());
    }

    #[test]
    fn smart_mode_adapts_fans_and_promotes_and_releases_tuning_with_load() {
        let (mut a, _rx) = make_agent("smart-closed-loop");
        a.tick();
        a.activate_scenario(ScenarioId::Smart, "test").unwrap();
        assert_eq!(a.active_scenario, Some(ScenarioId::Smart));
        assert_eq!(a.fan_mode, FanMode::Adaptive);
        assert_eq!(a.last_thermal.profile_id, CUSTOM_PROFILE);
        assert_eq!(a.power.boost_ac, 2);
        assert!(!a.gpu.applied);

        // Simulate a sustained heavy CPU+GPU workload with deterministic 1 s
        // controller steps. Three seconds crosses the 2.5 s confirmation
        // window and must apply verified CPU/GPU tuning as well as more airflow.
        a.last_system.cpu_usage_pct = 95.0;
        if let Some(gpu) = a.last_system.gpu.as_mut() {
            gpu.util_pct = Some(95.0);
        }
        a.smart.reset(&[(50, 30), (51, 30)], 0.0);
        a.targets = vec![(50, 30), (51, 30)];
        let quiet_duty = a.targets[0].1;
        let mut smart_targets = a.targets.clone();
        for _ in 0..6 {
            a.last_smart_at = Some(Instant::now() - Duration::from_secs(1));
            smart_targets = a.smart_targets(60.0);
        }
        let status = a.smart_status.clone().expect("smart status");
        assert!(status.performance, "{}", status.reason);
        assert!(smart_targets[0].1 > quiet_duty);
        assert_eq!(a.power.boost_ac, 5);
        assert_eq!(a.power.epp_ac, 0);
        assert!(a.gpu.applied);
        assert_eq!(a.gpu.current, a.gpu.requested);
        assert!(a.rollback_captured);

        // Low load exits promotion immediately (after filtering), restores
        // driver offsets and normal CPU policy, but fans decay smoothly.
        a.last_system.cpu_usage_pct = 0.0;
        if let Some(gpu) = a.last_system.gpu.as_mut() {
            gpu.util_pct = Some(0.0);
        }
        let hot_duty = smart_targets[0].1;
        for _ in 0..2 {
            a.last_smart_at = Some(Instant::now() - Duration::from_secs(1));
            smart_targets = a.smart_targets(60.0);
        }
        let status = a.smart_status.clone().expect("smart status");
        assert!(!status.performance, "{}", status.reason);
        assert_eq!(a.power.boost_ac, 2);
        assert!(!a.gpu.applied);
        assert_eq!(a.gpu.current, GpuOffsets::default());
        assert!(smart_targets[0].1 < hot_duty);
        assert!(smart_targets[0].1 >= 30);

        // Battery always exits the boosted tier even under full load.
        a.last_system.cpu_usage_pct = 95.0;
        if let Some(gpu) = a.last_system.gpu.as_mut() {
            gpu.util_pct = Some(95.0);
        }
        for _ in 0..6 {
            a.last_smart_at = Some(Instant::now() - Duration::from_secs(1));
            let _ = a.smart_targets(60.0);
        }
        assert!(a.smart_status.as_ref().unwrap().performance);
        assert!(a.gpu.applied);
        a.last_system.on_ac = false;
        a.last_smart_at = Some(Instant::now() - Duration::from_secs(1));
        smart_targets = a.smart_targets(60.0);
        let status = a.smart_status.clone().expect("smart status");
        assert!(!status.performance);
        assert!(status.reason.contains("电池供电"));
        assert!(!a.gpu.applied);
        assert_eq!(a.power.boost_ac, 2);
        assert!(smart_targets[0].1 >= 30);
    }

    #[test]
    fn degraded_backend_starts_and_keeps_power_and_gpu_control_independent() {
        let paths = temp_paths("degraded");
        let (tx, rx) = mpsc::channel();
        let mut agent = Agent::new(
            Box::new(MockBackend::degraded()),
            Config::default(),
            paths,
            tx,
        )
        .expect("degraded backend must still start");
        assert!(!agent.caps.thermal_api);
        assert!(agent.caps.fans.is_empty());
        assert!(agent
            .caps
            .notes
            .iter()
            .any(|n| n.contains("固件热控接口不可用")));

        agent.tick();
        assert!(!agent.telem_ok);
        assert!(
            agent.power_ok,
            "Windows power must remain readable without a thermal interface"
        );
        assert!(agent
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("固件热控接口不可用"));

        let mut wanted = agent.power.clone();
        wanted.boost_ac = if wanted.boost_ac == 5 { 4 } else { 5 };
        agent.handle(Command::ApplyPower(wanted.clone()));
        assert!(agent.power_ok);
        assert_eq!(agent.power.boost_ac, wanted.boost_ac);

        agent.handle(Command::ApplyGpuTuning {
            enabled: true,
            core_mhz: 90,
            mem_mhz: 200,
        });
        assert_eq!(agent.gpu.requested.core_mhz, 90);
        assert_eq!(agent.gpu.requested.mem_mhz, 200);

        let events: Vec<Event> = rx.try_iter().collect();
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::Snapshot(s) if !s.telemetry_ok)));
    }

    #[test]
    fn memory_auto_policy_needs_opt_in_uses_safe_mask_and_honors_cooldown() {
        let (mut a, rx) = make_agent("memory-policy");
        a.tick();
        a.memory.set_simulated_usage(95);
        a.cfg.memory_auto = false;
        a.tick();
        assert!(a.memory.status.last_result.is_none());

        a.cfg.memory_auto = true;
        a.cfg.memory_threshold = 90;
        a.cfg.memory_interval_min = 30;
        a.cfg.memory_mask = MASK_ALL;
        a.tick();
        let report = a.memory.status.last_result.clone().expect("auto clean");
        assert!(report.ok && report.simulated);
        assert_eq!(report.trigger, CleanTrigger::Auto);
        assert_eq!(report.applied_mask, crate::memory::MASK_DEFAULT);
        assert_eq!(a.cfg.memory_mask, MASK_ALL);
        assert!(rx.try_iter().any(|e| matches!(
            e,
            Event::Snapshot(s)
                if s.memory.mask == MASK_ALL && s.memory.last_result.as_ref().is_some_and(
                    |r| r.trigger == CleanTrigger::Auto && r.applied_mask == crate::memory::MASK_DEFAULT
                )
        )));

        // Physical memory is still above the threshold, but the cooldown blocks
        // another cleanup until the configured interval has elapsed.
        a.memory.set_simulated_usage(96);
        let first_clean = a.memory.last_clean_at();
        a.tick();
        assert_eq!(a.memory.last_clean_at(), first_clean);
    }
}
