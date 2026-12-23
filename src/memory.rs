//! Native Windows memory reclamation, inspired by henrypp/memreduct.
//!
//! The policy (threshold, cooldown, scope mask) is platform neutral and lives
//! here so the worker can be tested with the mock backend. The actual cleaner
//! calls the same undocumented-but-stable NtSetSystemInformation classes that
//! Mem Reduct uses. Releasing cached pages is a performance trade-off, not an
//! error fix: it never kills processes, and the page cache refills on demand.

use std::time::{Duration, Instant};

// Mirrors REDUCT_* in Mem Reduct's main.h. The default mask is its
// REDUCT_MASK_DEFAULT: system/working-set trimming and low-priority standby
// only. The full standby list and modified-page flush are opt-in ("freezes").
pub const MASK_WORKING_SET: u8 = 0x01;
pub const MASK_SYSTEM_FILE_CACHE: u8 = 0x02;
pub const MASK_LOW_PRIORITY_STANDBY: u8 = 0x04;
pub const MASK_STANDBY_LIST: u8 = 0x08;
pub const MASK_MODIFIED_LIST: u8 = 0x10;
pub const MASK_COMBINE_LISTS: u8 = 0x20;
pub const MASK_REGISTRY_CACHE: u8 = 0x40;
pub const MASK_VOLUME_CACHE: u8 = 0x80;
pub const MASK_FREEZES: u8 = MASK_STANDBY_LIST | MASK_MODIFIED_LIST;
pub const MASK_ALL: u8 = 0xff;
pub const MASK_DEFAULT: u8 = 0xe7;

pub const MEMORY_THRESHOLD_MIN: u8 = 60;
pub const MEMORY_THRESHOLD_MAX: u8 = 95;
pub const MEMORY_INTERVAL_MIN: u32 = 5;
pub const MEMORY_INTERVAL_MAX: u32 = 1440;
pub const DEFAULT_MEMORY_THRESHOLD: u8 = 90;
pub const DEFAULT_MEMORY_INTERVAL_MIN: u32 = 30;

/// Visible scopes, in the same order Mem Reduct applies them.
pub const SCOPES: [MemoryScope; 8] = [
    MemoryScope::WorkingSet,
    MemoryScope::SystemFileCache,
    MemoryScope::VolumeCache,
    MemoryScope::ModifiedList,
    MemoryScope::StandbyList,
    MemoryScope::LowPriorityStandby,
    MemoryScope::RegistryCache,
    MemoryScope::CombineLists,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryScope {
    WorkingSet,
    SystemFileCache,
    VolumeCache,
    ModifiedList,
    StandbyList,
    LowPriorityStandby,
    RegistryCache,
    CombineLists,
}

impl MemoryScope {
    pub const fn mask(self) -> u8 {
        match self {
            Self::WorkingSet => MASK_WORKING_SET,
            Self::SystemFileCache => MASK_SYSTEM_FILE_CACHE,
            Self::LowPriorityStandby => MASK_LOW_PRIORITY_STANDBY,
            Self::StandbyList => MASK_STANDBY_LIST,
            Self::ModifiedList => MASK_MODIFIED_LIST,
            Self::CombineLists => MASK_COMBINE_LISTS,
            Self::RegistryCache => MASK_REGISTRY_CACHE,
            Self::VolumeCache => MASK_VOLUME_CACHE,
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::WorkingSet => "工作集",
            Self::SystemFileCache => "系统文件缓存",
            Self::VolumeCache => "卷文件缓存",
            Self::ModifiedList => "修改页列表",
            Self::StandbyList => "待机列表（全量）",
            Self::LowPriorityStandby => "低优先级待机列表",
            Self::RegistryCache => "注册表缓存",
            Self::CombineLists => "合并内存列表",
        }
    }
    pub const fn detail(self) -> &'static str {
        match self {
            Self::WorkingSet => "收起进程空闲工作集，按需换回；不结束进程。",
            Self::SystemFileCache => "收缩系统文件缓存的工作集，读文件时自动重建。",
            Self::LowPriorityStandby => "只回收最低优先级待机页，适合自动清理。",
            Self::StandbyList => "清空全部待机页；重访文件需读盘，可能短暂卡顿。",
            Self::ModifiedList => "强制写回修改页，期间磁盘 I/O 会升高。",
            Self::CombineLists => "合并重复物理页并回收零页（Windows 10+）。",
            Self::RegistryCache => "触发注册表缓存一致性刷新（Windows 8.1+）。",
            Self::VolumeCache => "刷新已挂载卷的文件系统缓存，需要管理员权限。",
        }
    }
    /// Deep scopes are excluded from automatic cleanups. They remain available
    /// as an explicit manual action, and selecting them never affects only
    /// automatic runs silently: the UI labels the distinction.
    pub const fn is_deep(self) -> bool {
        matches!(self, Self::StandbyList | Self::ModifiedList)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanTrigger {
    Manual,
    Auto,
}

impl CleanTrigger {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "手动",
            Self::Auto => "自动",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CleanStep {
    pub scope: MemoryScope,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct CleanReport {
    pub at_ms: u64,
    pub trigger: CleanTrigger,
    pub requested_mask: u8,
    pub applied_mask: u8,
    pub before_used: u64,
    pub after_used: u64,
    /// Fall in physical memory in use immediately after the run. This is a
    /// conservative measurement and can be zero under concurrent allocation.
    pub released: u64,
    pub before_pct: f32,
    pub after_pct: f32,
    pub duration_ms: u64,
    pub steps: Vec<CleanStep>,
    pub ok: bool,
    pub simulated: bool,
}

impl CleanReport {
    pub fn failed_steps(&self) -> usize {
        self.steps.iter().filter(|s| !s.ok).count()
    }
    pub fn summary(&self) -> String {
        if self.simulated {
            return format!(
                "模拟清理完成，估算释放 {} · {} 项",
                format_bytes(self.released),
                self.steps.len()
            );
        }
        if self.ok {
            format!(
                "已释放 {}（{}% → {}%），{} 项完成",
                format_bytes(self.released),
                self.before_pct.round() as u8,
                self.after_pct.round() as u8,
                self.steps.len()
            )
        } else {
            format!(
                "部分完成：{} 项成功，{} 项失败；测得释放 {}",
                self.steps.len() - self.failed_steps(),
                self.failed_steps(),
                format_bytes(self.released)
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct MemoryStatus {
    pub supported: bool,
    pub simulated: bool,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub used_pct: f32,
    pub committed_bytes: u64,
    pub commit_limit_bytes: u64,
    pub cache_bytes: u64,
    pub auto_enabled: bool,
    pub threshold_pct: u8,
    pub interval_min: u32,
    pub mask: u8,
    pub last_clean_ms: Option<u64>,
    pub next_clean_ms: Option<u64>,
    pub last_result: Option<CleanReport>,
    pub error: Option<String>,
}

impl Default for MemoryStatus {
    fn default() -> Self {
        Self {
            supported: false,
            simulated: false,
            total_bytes: 0,
            available_bytes: 0,
            used_bytes: 0,
            used_pct: 0.0,
            committed_bytes: 0,
            commit_limit_bytes: 0,
            cache_bytes: 0,
            auto_enabled: false,
            threshold_pct: DEFAULT_MEMORY_THRESHOLD,
            interval_min: DEFAULT_MEMORY_INTERVAL_MIN,
            mask: MASK_DEFAULT,
            last_clean_ms: None,
            next_clean_ms: None,
            last_result: None,
            error: None,
        }
    }
}

impl MemoryStatus {
    pub fn commit_pct(&self) -> f32 {
        if self.commit_limit_bytes == 0 {
            0.0
        } else {
            self.committed_bytes as f32 * 100.0 / self.commit_limit_bytes as f32
        }
    }
    pub fn cache_pct(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            self.cache_bytes as f32 * 100.0 / self.total_bytes as f32
        }
    }
}

/// Mask the automatic policy is allowed to use. Deep "freeze" scopes are
/// stripped so an automatic tick during a game never purges its standby set.
pub fn automatic_mask(configured: u8) -> u8 {
    configured & MASK_ALL & !MASK_FREEZES
}

/// Percentage of physical memory in use, rounded to one decimal for display
/// while comparisons use the raw percentage.
pub fn used_percent(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        used.min(total) as f32 * 100.0 / total as f32
    }
}

/// True when the high-water trigger fires and the cooldown has elapsed.
pub fn should_auto_clean(
    used_pct: f32,
    threshold_pct: u8,
    last_clean_at: Option<Instant>,
    now: Instant,
    interval_min: u32,
) -> bool {
    if used_pct < threshold_pct as f32 {
        return false;
    }
    match last_clean_at {
        None => true,
        Some(last) => {
            now.saturating_duration_since(last)
                >= Duration::from_secs(interval_min.max(1) as u64 * 60)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct MemoryReading {
    total: u64,
    available: u64,
    used: u64,
    used_pct: f32,
    committed: u64,
    commit_limit: u64,
    cache: u64,
}

/// Owns the measured readings, last report and cooldown of the memory module.
/// The agent (single worker thread) is its only caller.
pub struct MemoryManager {
    pub status: MemoryStatus,
    last_clean_at: Option<Instant>,
    simulated: bool,
    simulated_used: u64,
}

impl MemoryManager {
    pub fn new(simulated: bool) -> Self {
        let status = MemoryStatus {
            simulated,
            ..MemoryStatus::default()
        };
        // A mock backend never touches physical memory. The synthetic machine
        // starts at a realistic idle load so simulated policy tests and the
        // screenshot workflow stay deterministic.
        let simulated_used = if simulated { 11 * 1024_u64.pow(3) } else { 0 };
        let mut manager = Self {
            status,
            last_clean_at: None,
            simulated,
            simulated_used,
        };
        manager.refresh();
        manager
    }

    fn reading(&self) -> Result<MemoryReading, String> {
        if self.simulated {
            let total = 16 * 1024_u64.pow(3);
            let used = self.simulated_used.min(total);
            let committed = (used + 1536 * 1024 * 1024).min(total * 2);
            return Ok(MemoryReading {
                total,
                available: total - used,
                used,
                used_pct: used_percent(used, total),
                committed,
                commit_limit: total * 2,
                cache: used / 4,
            });
        }
        read_system_memory()
    }

    /// Re-sample readings. Called before every policy check and after a clean.
    pub fn refresh(&mut self) {
        match self.reading() {
            Ok(r) => {
                self.status.supported = true;
                self.status.total_bytes = r.total;
                self.status.available_bytes = r.available;
                self.status.used_bytes = r.used;
                self.status.used_pct = r.used_pct;
                self.status.committed_bytes = r.committed;
                self.status.commit_limit_bytes = r.commit_limit;
                self.status.cache_bytes = r.cache;
                self.status.error = None;
            }
            Err(e) => {
                self.status.supported = false;
                self.status.error = Some(e);
            }
        }
    }

    pub fn last_clean_at(&self) -> Option<Instant> {
        self.last_clean_at
    }

    /// Starts the cooldown even when an attempt fails before reaching the
    /// native calls (for example a transient reading error), so the automatic
    /// policy never retries on every telemetry tick.
    pub fn defer_cooldown(&mut self) {
        self.last_clean_at = Some(Instant::now());
    }

    /// Milliseconds until another automatic run is permitted.
    pub fn cooldown_remaining_ms(&self, interval_min: u32) -> Option<u64> {
        let elapsed = self.last_clean_at?.elapsed();
        let interval = Duration::from_secs(interval_min.max(1) as u64 * 60);
        Some(interval.saturating_sub(elapsed).as_millis() as u64)
    }

    /// Run the requested scopes. `requested_mask` is exactly what the user
    /// selected; automatic trigger handling strips deep scopes before calling.
    pub fn clean(
        &mut self,
        requested_mask: u8,
        trigger: CleanTrigger,
    ) -> Result<CleanReport, String> {
        let mask = requested_mask & MASK_ALL;
        if mask == 0 {
            return Err("没有选择清理范围".into());
        }
        let before = self.reading()?;
        let started = Instant::now();
        let mut steps = Vec::new();
        if self.simulated {
            for scope in SCOPES.iter().copied().filter(|s| mask & s.mask() != 0) {
                steps.push(CleanStep {
                    scope,
                    ok: true,
                    detail: "模拟后端：未调用系统接口".into(),
                });
            }
        } else {
            prepare_cleanup()?;
            for scope in SCOPES.iter().copied().filter(|s| mask & s.mask() != 0) {
                let result = apply_scope(scope);
                steps.push(CleanStep {
                    scope,
                    ok: result.is_ok(),
                    detail: result.unwrap_or_else(|e| e),
                });
            }
        }
        if self.simulated {
            let released = simulated_release(mask).min(before.used);
            self.simulated_used = self.simulated_used.saturating_sub(released);
            self.refresh();
        } else {
            // Reclamation is asynchronous. A short settle keeps the "after"
            // reading from racing the kernel and reporting a misleading zero.
            std::thread::sleep(Duration::from_millis(180));
        }
        let after = self.reading().unwrap_or(before);
        let report = CleanReport {
            at_ms: crate::config::unix_ms(),
            trigger,
            requested_mask: requested_mask & MASK_ALL,
            applied_mask: mask,
            before_used: before.used,
            after_used: after.used,
            released: before.used.saturating_sub(after.used),
            before_pct: before.used_pct,
            after_pct: after.used_pct,
            duration_ms: started.elapsed().as_millis() as u64,
            ok: steps.iter().all(|s| s.ok),
            steps,
            simulated: self.simulated,
        };
        self.last_clean_at = Some(Instant::now());
        if !self.simulated {
            self.status.supported = true;
            self.status.total_bytes = after.total;
            self.status.available_bytes = after.available;
            self.status.used_bytes = after.used;
            self.status.used_pct = after.used_pct;
            self.status.committed_bytes = after.committed;
            self.status.commit_limit_bytes = after.commit_limit;
            self.status.cache_bytes = after.cache;
            self.status.error = None;
        }
        self.status.last_clean_ms = Some(report.at_ms);
        self.status.last_result = Some(report.clone());
        Ok(report)
    }

    #[cfg(test)]
    pub(crate) fn set_simulated_usage(&mut self, pct: u8) {
        let total = 16 * 1024_u64.pow(3);
        self.simulated_used = total / 100 * pct as u64;
        self.refresh();
    }
}

/// Simulated physical-memory drop for a mask, used only by MockBackend. The
/// numbers are deliberately modest and proportional to the selected scopes.
fn simulated_release(mask: u8) -> u64 {
    let mb = 1024_u64 * 1024;
    let mut released = 0;
    if mask & MASK_WORKING_SET != 0 {
        released += 164 * mb;
    }
    if mask & MASK_SYSTEM_FILE_CACHE != 0 {
        released += 132 * mb;
    }
    if mask & MASK_LOW_PRIORITY_STANDBY != 0 {
        released += 96 * mb;
    }
    if mask & MASK_STANDBY_LIST != 0 {
        released += 214 * mb;
    }
    if mask & MASK_MODIFIED_LIST != 0 {
        released += 74 * mb;
    }
    if mask & MASK_COMBINE_LISTS != 0 {
        released += 42 * mb;
    }
    if mask & MASK_REGISTRY_CACHE != 0 {
        released += 18 * mb;
    }
    if mask & MASK_VOLUME_CACHE != 0 {
        released += 27 * mb;
    }
    released
}

/// Human-readable binary size for the compact UI and logs.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.0} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use core::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, ERROR_NO_MORE_FILES, ERROR_NO_TOKEN,
        HANDLE, LUID,
    };
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_INCREASE_QUOTA_NAME,
        SE_PRIVILEGE_ENABLED, SE_PROF_SINGLE_PROCESS_NAME, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, FlushFileBuffers,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
    };

    // SYSTEM_INFORMATION_CLASS values. These classes are not in the public
    // headers but have been stable since Vista; Mem Reduct uses the same ones.
    const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 0x50;
    const SYSTEM_FILE_CACHE_INFORMATION_EX: u32 = 0x51;
    const SYSTEM_REGISTRY_RECONCILIATION_INFORMATION: u32 = 0x9b;
    const SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION: u32 = 0x82;
    const MEMORY_EMPTY_WORKING_SETS: u32 = 2;
    const MEMORY_FLUSH_MODIFIED_LIST: u32 = 3;
    const MEMORY_PURGE_STANDBY_LIST: u32 = 4;
    const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: u32 = 5;

    #[repr(C)]
    pub(super) struct SystemFileCacheInformation {
        current_size: usize,
        peak_size: usize,
        page_fault_count: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        current_size_including_transition_in_pages: usize,
        peak_size_including_transition_in_pages: usize,
        transition_repurpose_count: u32,
        flags: u32,
    }

    #[repr(C)]
    pub(super) struct MemoryCombineInformationEx {
        handle: *mut c_void,
        pages_combined: usize,
        flags: u32,
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetSystemInformation(class: u32, info: *mut c_void, length: u32) -> i32;
    }

    /// Mem Reduct enables these two privileges on its elevated token before any
    /// cleaner call (see `_r_sys_setprocessprivilege` in its main.c). Being an
    /// administrator is not sufficient by itself: the privileges stay disabled
    /// unless they are explicitly enabled on the token that the calling thread
    /// actually uses.
    pub fn prepare_cleanup() -> Result<(), String> {
        let mut token = HANDLE::default();
        // The Agent runs cleanup on a worker thread. If a host or thread has
        // an impersonation token, enabling the privilege on the process token
        // is not enough: the kernel checks the effective (thread) token.
        // Prefer it when present, and fall back to the process token for the
        // usual case.
        let thread_result = unsafe {
            OpenThreadToken(
                GetCurrentThread(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                true,
                &mut token,
            )
        };
        if let Err(e) = thread_result {
            if e.code() != ERROR_NO_TOKEN.to_hresult() {
                return Err(format!("打开线程令牌失败（需要管理员权限）：{e}"));
            }
            unsafe {
                OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                    &mut token,
                )
            }
            .map_err(|e| format!("打开进程令牌失败（需要管理员权限）：{e}"))?;
        }
        let result = (|| -> Result<(), String> {
            for (name, label) in [
                (
                    SE_PROF_SINGLE_PROCESS_NAME,
                    "SeProfileSingleProcessPrivilege",
                ),
                (SE_INCREASE_QUOTA_NAME, "SeIncreaseQuotaPrivilege"),
            ] {
                let mut luid = LUID::default();
                unsafe { LookupPrivilegeValueW(None, name, &mut luid) }
                    .map_err(|e| format!("查询特权 {label} 失败：{e}"))?;
                let privileges = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                unsafe {
                    AdjustTokenPrivileges(
                        token,
                        false,
                        Some(&privileges as *const TOKEN_PRIVILEGES),
                        0,
                        None,
                        None,
                    )
                }
                .map_err(|e| format!("启用特权 {label} 失败：{e}"))?;
                if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
                    return Err(format!(
                        "当前令牌不包含 {label}；请以管理员身份运行 GaleDeck"
                    ));
                }
            }
            Ok(())
        })();
        let _ = unsafe { CloseHandle(token) };
        result
    }

    pub fn read_system_memory() -> Result<MemoryReading, String> {
        let mut mem = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe {
            GlobalMemoryStatusEx(&mut mem).map_err(|e| format!("读取物理内存失败：{e}"))?;
        }
        let total = mem.ullTotalPhys;
        let available = mem.ullAvailPhys;
        let used = total.saturating_sub(available);
        let mut perf = PERFORMANCE_INFORMATION {
            cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        let (committed, commit_limit, cache) =
            match unsafe { GetPerformanceInfo(&mut perf, perf.cb) } {
                Ok(()) => {
                    let page = perf.PageSize as u64;
                    (
                        perf.CommitTotal as u64 * page,
                        perf.CommitLimit as u64 * page,
                        perf.SystemCache as u64 * page,
                    )
                }
                Err(_) => (0, 0, 0),
            };
        Ok(MemoryReading {
            total,
            available,
            used,
            used_pct: used_percent(used, total),
            committed,
            commit_limit,
            cache,
        })
    }

    fn set_info(class: u32, info: *mut c_void, len: u32) -> Result<(), String> {
        let status = unsafe { NtSetSystemInformation(class, info, len) };
        if status >= 0 {
            Ok(())
        } else {
            Err(describe_status(status))
        }
    }

    fn describe_status(status: i32) -> String {
        let hint = match status as u32 {
            0xC0000061 => "缺少内存清理特权（请以管理员身份运行）",
            0xC0000022 => "需要管理员权限",
            0xC0000002 => "当前 Windows 版本不支持",
            0xC000000D => "参数不被当前系统接受",
            0xC0000001 => "系统拒绝执行",
            _ => "系统调用失败",
        };
        format!("{hint}（NTSTATUS 0x{:08X}）", status as u32)
    }

    fn memory_list_command(command: u32) -> Result<(), String> {
        let mut command = command;
        set_info(
            SYSTEM_MEMORY_LIST_INFORMATION,
            (&mut command as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    }

    fn flush_volume_caches() -> Result<String, String> {
        let mut buf = [0u16; 1024];
        let find = match unsafe { FindFirstVolumeW(&mut buf) } {
            Ok(h) => h,
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => {
                return Ok("未发现可刷新的卷".into());
            }
            Err(e) => return Err(format!("枚举系统卷失败：{e}")),
        };
        let (mut seen, mut flushed) = (0u32, 0u32);
        loop {
            seen += 1;
            // FindFirstVolumeW returns `\\?\Volume{...}\` with a trailing
            // backslash. CreateFileW rejects that form with
            // ERROR_PATH_NOT_FOUND; open the volume GUID without the final
            // backslash instead.
            let mut path_len = buf.iter().position(|&unit| unit == 0).unwrap_or(buf.len());
            while path_len > 0 && buf[path_len - 1] == u16::from(b'\\') {
                path_len -= 1;
            }
            buf[path_len] = 0;
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(buf.as_ptr()),
                    0x4000_0000, // GENERIC_WRITE
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    Default::default(),
                    None,
                )
            };
            if let Ok(handle) = handle {
                if unsafe { FlushFileBuffers(handle) }.is_ok() {
                    flushed += 1;
                }
                let _ = unsafe { CloseHandle(handle) };
            }
            if unsafe { FindNextVolumeW(find, &mut buf) }.is_err() {
                break;
            }
        }
        let _ = unsafe { FindVolumeClose(find) };
        if flushed == 0 {
            return Err(format!(
                "未能刷新任何卷缓存（尝试 {seen} 个卷）；需要管理员权限，或卷为只读"
            ));
        }
        if flushed == seen {
            Ok(format!("已刷新 {flushed}/{seen} 个卷"))
        } else {
            Ok(format!(
                "已刷新 {flushed}/{seen} 个卷（其余卷无写入权限或为只读）"
            ))
        }
    }

    pub fn apply_scope(scope: MemoryScope) -> Result<String, String> {
        match scope {
            MemoryScope::WorkingSet => {
                memory_list_command(MEMORY_EMPTY_WORKING_SETS)?;
                Ok("已收起空闲工作集".into())
            }
            MemoryScope::SystemFileCache => {
                let mut info = SystemFileCacheInformation {
                    current_size: 0,
                    peak_size: 0,
                    page_fault_count: 0,
                    minimum_working_set: usize::MAX,
                    maximum_working_set: usize::MAX,
                    current_size_including_transition_in_pages: 0,
                    peak_size_including_transition_in_pages: 0,
                    transition_repurpose_count: 0,
                    flags: 0,
                };
                set_info(
                    SYSTEM_FILE_CACHE_INFORMATION_EX,
                    (&mut info as *mut SystemFileCacheInformation).cast(),
                    std::mem::size_of::<SystemFileCacheInformation>() as u32,
                )?;
                Ok("已收缩系统文件缓存".into())
            }
            MemoryScope::LowPriorityStandby => {
                memory_list_command(MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST)?;
                Ok("已回收低优先级待机页".into())
            }
            MemoryScope::StandbyList => {
                memory_list_command(MEMORY_PURGE_STANDBY_LIST)?;
                Ok("已清空待机页列表".into())
            }
            MemoryScope::ModifiedList => {
                memory_list_command(MEMORY_FLUSH_MODIFIED_LIST)?;
                Ok("已刷新修改页列表".into())
            }
            MemoryScope::CombineLists => {
                let mut info = MemoryCombineInformationEx {
                    handle: std::ptr::null_mut(),
                    pages_combined: 0,
                    flags: 0,
                };
                set_info(
                    SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION,
                    (&mut info as *mut MemoryCombineInformationEx).cast(),
                    std::mem::size_of::<MemoryCombineInformationEx>() as u32,
                )?;
                Ok("已请求合并物理页列表".into())
            }
            MemoryScope::RegistryCache => {
                set_info(
                    SYSTEM_REGISTRY_RECONCILIATION_INFORMATION,
                    std::ptr::null_mut(),
                    0,
                )?;
                Ok("已触发注册表缓存刷新".into())
            }
            MemoryScope::VolumeCache => flush_volume_caches(),
        }
    }
}

#[cfg(windows)]
use native::{apply_scope, prepare_cleanup, read_system_memory};

#[cfg(not(windows))]
fn prepare_cleanup() -> Result<(), String> {
    Err("原生内存清理仅支持 Windows".into())
}

#[cfg(not(windows))]
fn read_system_memory() -> Result<MemoryReading, String> {
    Err("原生内存清理仅支持 Windows".into())
}

#[cfg(not(windows))]
fn apply_scope(_scope: MemoryScope) -> Result<String, String> {
    Err("原生内存清理仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_matches_mem_reduct_safe_mask() {
        assert_eq!(MASK_DEFAULT, 0xe7);
        assert_eq!(automatic_mask(MASK_ALL), MASK_DEFAULT);
        assert_eq!(automatic_mask(MASK_WORKING_SET | MASK_STANDBY_LIST), 0x01);
        assert!(SCOPES.iter().any(|s| s.mask() == MASK_COMBINE_LISTS));
        assert_eq!(SCOPES.len(), 8);
    }

    #[test]
    fn threshold_and_cooldown_gate_automatic_cleaning() {
        let start = Instant::now();
        assert!(!should_auto_clean(89.9, 90, None, start, 30));
        assert!(should_auto_clean(90.0, 90, None, start, 30));
        assert!(!should_auto_clean(
            95.0,
            90,
            Some(start),
            start + Duration::from_secs(29 * 60),
            30
        ));
        assert!(should_auto_clean(
            95.0,
            90,
            Some(start),
            start + Duration::from_secs(30 * 60),
            30
        ));
    }

    #[test]
    fn simulated_cleaning_is_scoped_and_reports_release() {
        let mut m = MemoryManager::new(true);
        let before = m.status.used_bytes;
        let report = m
            .clean(MASK_WORKING_SET | MASK_STANDBY_LIST, CleanTrigger::Manual)
            .unwrap();
        assert!(report.ok && report.simulated);
        assert_eq!(report.steps.len(), 2);
        assert_eq!(report.applied_mask, MASK_WORKING_SET | MASK_STANDBY_LIST);
        assert!(report.released > 0);
        assert_eq!(m.status.used_bytes, before - report.released);
        assert!(m.status.last_clean_ms.is_some());
        assert!(m.clean(0, CleanTrigger::Manual).is_err());
    }

    #[test]
    fn automatic_callers_can_strip_deep_scopes_without_losing_manual_choice() {
        let mut m = MemoryManager::new(true);
        m.set_simulated_usage(93);
        let requested = MASK_ALL;
        let report = m
            .clean(automatic_mask(requested), CleanTrigger::Auto)
            .unwrap();
        assert_eq!(report.applied_mask, MASK_DEFAULT);
        assert!(!report.steps.iter().any(|s| s.scope.is_deep()));
        assert!(!report
            .steps
            .iter()
            .any(|s| s.scope == MemoryScope::StandbyList));
        // The configured mask is not mutated by the automatic path.
        assert_eq!(requested, MASK_ALL);
    }

    #[test]
    fn byte_formatter_is_binary() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(1024 * 1024 * 3 / 2), "2 MB");
        assert_eq!(format_bytes(1024_u64.pow(3) * 3 / 2), "1.5 GB");
    }
    #[cfg(windows)]
    #[test]
    fn native_abi_matches_routine_and_ntapi_layouts() {
        use super::native::{MemoryCombineInformationEx, SystemFileCacheInformation};
        let expected_file = if cfg!(target_pointer_width = "64") {
            64
        } else {
            40
        };
        let expected_combine = if cfg!(target_pointer_width = "64") {
            24
        } else {
            12
        };
        assert_eq!(
            std::mem::size_of::<SystemFileCacheInformation>(),
            expected_file
        );
        assert_eq!(
            std::mem::size_of::<MemoryCombineInformationEx>(),
            expected_combine
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "touches real system memory; run explicitly on an elevated Windows session"]
    fn native_low_priority_standby_smoke_test() {
        let mut manager = MemoryManager::new(false);
        assert!(
            manager.status.supported,
            "native memory reading failed: {:?}",
            manager.status.error
        );
        assert!(manager.status.total_bytes > 0);
        let report = manager
            .clean(MASK_LOW_PRIORITY_STANDBY, CleanTrigger::Manual)
            .unwrap();
        assert!(manager.status.supported);
        println!("{}", report.summary());
        for step in &report.steps {
            println!("{}: {} - {}", step.scope.label(), step.ok, step.detail);
        }
        assert!(
            report.ok,
            "low-priority standby cleanup failed: {:?}",
            report.steps
        );
    }
}
