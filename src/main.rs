// Release GUI has no console. Debug builds keep it attached for diagnostics.
#![cfg_attr(
    all(feature = "windows-gui", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! GaleDeck entrypoint: native windowed GUI, or console control client with
//! `--no-default-features`.

use galedeck::config::unix_ms;
use galedeck::gui::{self, args::GuiArgs};
use galedeck::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const HELP: &str = "\
GaleDeck · 游匣性能中枢

用法:
  galedeck [gui] [--simulate] [--page home|cooling|scenarios|tuning|diagnostics|rules]
                  [--width 1440 --height 900] [--data-dir DIR]
                  [--screenshot PNG --exit-after-ms MS --demo-action NAME --demo-history N]
  galedeck status [--json]                 查看设备、温度、风扇、场景与电源状态
  galedeck doctor [--json]                 逐项自检固件接口、权限与遥测
  galedeck tcc-probe [--json]              只读探测 TCC 接口（不写入任何硬件）
  galedeck scenario <quiet|balanced|gmode|smart|manual>   静音 / 正常 / G / 智能 / 手动
  galedeck fan firmware
  galedeck fan curve [--preset quiet|balanced|performance] [--duties a,b,c,d,e,f]  智能闭环
  galedeck fan manual <cpu%> <gpu%>
  galedeck power [show]
  galedeck power preset <quiet|balanced|gmode|saver>
  galedeck power set [--boost-ac N] [--boost-dc N] [--epp-ac N] [--epp-dc N]
                     [--max-ac N] [--max-dc N]
  galedeck gpu [show]                      查看 NVIDIA 驱动频率偏移
  galedeck gpu set <core_mhz> <mem_mhz>    应用偏移（核心 -100..200 / 显存 -200..600）
  galedeck gpu off                         还原核心与显存偏移
  galedeck auto show
  galedeck auto main <on|off>
  galedeck auto game <on|off>
  galedeck auto battery <on|off>
  galedeck auto link <on|off>
  galedeck telemetry <on|off>
  galedeck rollback                       恢复接管前基线
  galedeck export [--output FILE.csv]     导出遥测 CSV
  galedeck version | help

通用选项: --simulate 使用内置模拟后端; --data-dir DIR 指定配置与日志目录。
不带子命令或首参数以 - 开头时启动原生图形界面。";

#[cfg(any(feature = "windows-gui", test))]
fn is_gui_invocation(args: &[String]) -> bool {
    args.is_empty() || args[0] == "gui" || args[0].starts_with('-')
}

#[cfg(any(feature = "windows-gui", test))]
fn should_offer_startup_retry(args: &[String]) -> bool {
    is_gui_invocation(args)
        && !args
            .iter()
            .any(|a| matches!(a.as_str(), "--simulate" | "--demo" | "--screenshot"))
}

#[cfg(any(feature = "windows-gui", test))]
fn startup_error_text(
    error: &str,
    log_path: Option<&std::path::Path>,
    offer_retry: bool,
) -> String {
    let log_note = match log_path {
        Some(path) => format!(
            "诊断日志已写入：\n{}\n同一目录下的 awcc-bridge-stderr.log 记录了 AWCC 桥接输出。",
            path.display()
        ),
        None => "诊断日志写入失败（日志目录不可写）。".to_string(),
    };
    if offer_retry {
        format!(
            "GaleDeck 启动遇到问题：\n\n{error}\n\n{log_note}\n\n点击“重试”重新初始化硬件接口；点击“取消”退出。"
        )
    } else {
        format!("GaleDeck 遇到问题：\n\n{error}\n\n{log_note}")
    }
}

#[cfg(feature = "windows-gui")]
fn append_startup_error_entry(
    path: &std::path::Path,
    date: &str,
    time: &str,
    version: &str,
    exe: &str,
    cwd: &str,
    error: &str,
) -> std::io::Result<()> {
    use std::io::Write;
    let entry = format!(
        "[{date} {time}] GaleDeck {version}\n  exe: {exe}\n  cwd: {cwd}\n  error: {error}\n\n"
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(entry.as_bytes())
}

#[cfg(feature = "windows-gui")]
fn write_startup_error_log(error: &str) -> Option<std::path::PathBuf> {
    use galedeck::config::{local_times, AppPaths};
    let paths = AppPaths::default_dir();
    std::fs::create_dir_all(paths.logs_dir()).ok()?;
    let path = paths.startup_log();
    let (date, time, _) = local_times();
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "<unknown>".into());
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "<unknown>".into());
    append_startup_error_entry(
        &path,
        &date,
        &time,
        env!("CARGO_PKG_VERSION"),
        &exe,
        &cwd,
        error,
    )
    .ok()?;
    Some(path)
}

#[cfg(feature = "windows-gui")]
fn show_startup_error_dialog(
    error: &str,
    log_path: Option<&std::path::Path>,
    offer_retry: bool,
) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDRETRY, MB_ICONERROR, MB_OK, MB_RETRYCANCEL,
    };
    let text: Vec<u16> = startup_error_text(error, log_path, offer_retry)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let caption: Vec<u16> = "GaleDeck · 游匣性能中枢"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let flags = if offer_retry {
        MB_RETRYCANCEL | MB_ICONERROR
    } else {
        MB_OK | MB_ICONERROR
    };
    let result =
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(caption.as_ptr()), flags) };
    offer_retry && result == IDRETRY
}

#[cfg(feature = "windows-gui")]
fn show_plain_error_dialog(error: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text: Vec<u16> = format!("GaleDeck 遇到问题：\n\n{error}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let caption: Vec<u16> = "GaleDeck · 游匣性能中枢"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn main() {
    #[cfg(feature = "windows-gui")]
    let raw: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "windows-gui")]
    let gui_launch = is_gui_invocation(&raw);
    #[cfg(feature = "windows-gui")]
    let offer_retry = should_offer_startup_retry(&raw);
    loop {
        if let Err(e) = run() {
            #[cfg(feature = "windows-gui")]
            {
                if gui_launch {
                    let log_path = write_startup_error_log(&e);
                    if show_startup_error_dialog(&e, log_path.as_deref(), offer_retry) {
                        continue;
                    }
                } else {
                    show_plain_error_dialog(&e);
                }
            }
            #[cfg(not(feature = "windows-gui"))]
            eprintln!("GaleDeck: {e}");
            std::process::exit(2);
        }
        return;
    }
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(first) = raw.first() else {
        return launch_gui(&raw);
    };
    match first.as_str() {
        "gui" => launch_gui(&raw[1..]),
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("GaleDeck {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "status" => cmd_status(&raw[1..]),
        "doctor" => cmd_doctor(&raw[1..]),
        "tcc-probe" => cmd_tcc_probe(&raw[1..]),
        "scenario" => cmd_scenario(&raw[1..]),
        "fan" => cmd_fan(&raw[1..]),
        "power" => cmd_power(&raw[1..]),
        "gpu" => cmd_gpu(&raw[1..]),
        "auto" => cmd_auto(&raw[1..]),
        "telemetry" => cmd_telemetry(&raw[1..]),
        "rollback" => cmd_rollback(&raw[1..]),
        "export" => cmd_export(&raw[1..]),
        _ if first.starts_with('-') => launch_gui(&raw),
        other => Err(format!("未知子命令 `{other}`，运行 galedeck help 查看用法")),
    }
}

fn launch_gui(raw: &[String]) -> Result<(), String> {
    let mut a = GuiArgs::default();
    let mut i = 0;
    while i < raw.len() {
        let flag = raw[i].as_str();
        let mut value = |name: &str| -> Result<String, String> {
            i += 1;
            raw.get(i)
                .cloned()
                .ok_or_else(|| format!("{name} 缺少参数"))
        };
        match flag {
            "--simulate" | "--demo" => a.simulate = true,
            "--page" => a.page = Some(value("--page")?),
            "--screenshot" => a.screenshot = Some(PathBuf::from(value("--screenshot")?)),
            "--data-dir" => a.data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--demo-action" => a.demo_action = Some(value("--demo-action")?),
            "--exit-after-ms" => {
                a.exit_after_ms = Some(
                    value("--exit-after-ms")?
                        .parse()
                        .map_err(|_| "--exit-after-ms 需要整数".to_string())?,
                )
            }
            "--demo-history" => {
                a.demo_history = value("--demo-history")?
                    .parse()
                    .map_err(|_| "--demo-history 需要整数".to_string())?
            }
            "--width" => {
                a.width = value("--width")?
                    .parse()
                    .map_err(|_| "--width 需要整数".to_string())?
            }
            "--height" => {
                a.height = value("--height")?
                    .parse()
                    .map_err(|_| "--height 需要整数".to_string())?
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            other => {
                return Err(format!(
                    "未知 GUI 参数 `{other}`，运行 galedeck help 查看用法"
                ))
            }
        }
        i += 1;
    }
    #[cfg(all(windows, feature = "windows-gui"))]
    if !a.simulate && !gui_process_is_elevated() {
        // Check before asking for UAC, so launching a second time while the
        // real instance is already running does not prompt for elevation.
        if gui::instance::already_running()? {
            gui::instance::notify_existing_instance();
            return Ok(());
        }
        // Real firmware control needs an elevated token. Request it directly
        // from the windowed executable: no console window, no launcher script.
        // The probe above is released before relaunch; the elevated child
        // acquires the real guard in the block below.
        return relaunch_gui_elevated().map_err(|e| {
            format!(
                "需要管理员权限才能启用真实硬件控制。\n\n请在弹出的 Windows“用户帐户控制”窗口选择“是”后重试。\n模拟模式（--simulate）无需管理员权限。\n\n详细信息：{e}"
            )
        });
    }
    // Hold ownership for the complete GUI lifetime, including a later UAC
    // relaunch when this process was already elevated. Dropping the guard
    // closes the kernel mutex; a crash releases it automatically.
    #[cfg(all(windows, feature = "windows-gui"))]
    let _instance_guard = if a.simulate && a.screenshot.is_some() {
        // Hidden, isolated screenshot runs must not activate a real instance.
        None
    } else {
        Some(match gui::instance::InstanceGuard::acquire()? {
            Some(guard) => {
                // A v0.6.1 or older instance has no mutex. Do not let an upgrade
                // run beside it and fight over firmware or GPU offsets.
                if gui::instance::legacy_window_present() {
                    drop(guard);
                    gui::instance::notify_existing_instance();
                    return Ok(());
                }
                guard
            }
            None => {
                gui::instance::notify_existing_instance();
                return Ok(());
            }
        })
    };
    gui::run(a)
}

#[cfg(all(windows, feature = "windows-gui"))]
fn gui_process_is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let result = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        let _ = CloseHandle(token);
        result.is_ok() && elevation.TokenIsElevated != 0
    }
}

#[cfg(all(windows, feature = "windows-gui"))]
fn relaunch_gui_elevated() -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("定位 GaleDeck.exe：{e}"))?;
    let exe_w: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // Re-quote the original Unicode arguments using the CommandLineToArgvW
    // backslash/quote rules, so paths with spaces and Chinese names survive.
    let mut params: Vec<u16> = Vec::new();
    for (index, arg) in std::env::args_os().skip(1).enumerate() {
        if index > 0 {
            params.push(b' ' as u16);
        }
        let needs_quotes = arg.is_empty()
            || arg
                .encode_wide()
                .any(|ch| ch == b' ' as u16 || ch == b'\t' as u16 || ch == b'"' as u16);
        if needs_quotes {
            params.push(b'"' as u16);
        }
        let mut backslashes = 0usize;
        for ch in arg.encode_wide() {
            if ch == b'\\' as u16 {
                backslashes += 1;
            } else if ch == b'"' as u16 {
                params.extend(std::iter::repeat(b'\\' as u16).take(backslashes * 2 + 1));
                params.push(ch);
                backslashes = 0;
            } else {
                params.extend(std::iter::repeat(b'\\' as u16).take(backslashes));
                backslashes = 0;
                params.push(ch);
            }
        }
        if needs_quotes {
            params.extend(std::iter::repeat(b'\\' as u16).take(backslashes * 2));
            params.push(b'"' as u16);
        } else {
            params.extend(std::iter::repeat(b'\\' as u16).take(backslashes));
        }
    }
    params.push(0);
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(params.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else if code == 5 {
        Err("用户取消了管理员授权（UAC）".into())
    } else {
        Err(format!("请求管理员授权失败（ShellExecuteW={code}）"))
    }
}

struct CliOptions {
    simulate: bool,
    json: bool,
    data_dir: Option<PathBuf>,
    positional: Vec<String>,
    flags: Vec<(String, String)>,
}

impl CliOptions {
    fn parse(args: &[String], value_flags: &[&str], bool_flags: &[&str]) -> Result<Self, String> {
        let mut out = CliOptions {
            simulate: false,
            json: false,
            data_dir: None,
            positional: Vec::new(),
            flags: Vec::new(),
        };
        let mut i = 0;
        while i < args.len() {
            let tok = &args[i];
            if tok == "--simulate" || tok == "-s" || tok == "--demo" {
                out.simulate = true;
            } else if tok == "--json" {
                out.json = true;
            } else if tok == "--data-dir" || tok == "-d" {
                i += 1;
                out.data_dir = Some(PathBuf::from(args.get(i).ok_or("--data-dir 缺少目录")?));
            } else if let Some(v) = tok.strip_prefix("--data-dir=") {
                out.data_dir = Some(PathBuf::from(v));
            } else if let Some(name) = tok.strip_prefix("--") {
                let (key, inline) = match name.split_once('=') {
                    Some((k, v)) => (k.to_string(), Some(v.to_string())),
                    None => (name.to_string(), None),
                };
                if bool_flags.contains(&key.as_str()) {
                    let val = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            args.get(i)
                                .cloned()
                                .ok_or_else(|| format!("--{key} 缺少值"))?
                        }
                    };
                    out.flags.push((key, val));
                } else if value_flags.contains(&key.as_str()) {
                    let val = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            args.get(i)
                                .cloned()
                                .ok_or_else(|| format!("--{key} 缺少值"))?
                        }
                    };
                    out.flags.push((key, val));
                } else {
                    return Err(format!("未知选项 --{key}"));
                }
            } else {
                out.positional.push(tok.clone());
            }
            i += 1;
        }
        Ok(out)
    }

    fn flag(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    #[allow(dead_code)]
    fn on_off(s: &str) -> Result<bool, String> {
        match s.to_ascii_lowercase().as_str() {
            "on" | "true" | "1" | "enable" | "enabled" | "开" | "开启" => Ok(true),
            "off" | "false" | "0" | "disable" | "disabled" | "关" | "关闭" => Ok(false),
            _ => Err(format!("需要 on 或 off，得到 `{s}`")),
        }
    }
}

struct Session {
    worker: Option<WorkerHandle>,
    paths: AppPaths,
    logs: Vec<LogEntry>,
    snap: Snapshot,
    next_barrier: u64,
}

impl Session {
    fn open(opts: &CliOptions) -> Result<Self, String> {
        let simulate = opts.simulate;
        let backend: Box<dyn Backend> = if simulate {
            Box::new(MockBackend::new())
        } else {
            Box::new(RealBackend::new()?)
        };
        let paths = if let Some(dir) = &opts.data_dir {
            AppPaths::from_base(dir.clone())
        } else if simulate {
            AppPaths::from_base(std::env::temp_dir().join("galedeck-cli-simulation"))
        } else {
            AppPaths::default_dir()
        };
        let worker = spawn_worker(backend, paths.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut logs = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("等待控制线程首个快照超时".into());
            }
            match worker.recv_timeout(left) {
                Some(Event::Snapshot(s)) => {
                    return Ok(Self {
                        worker: Some(worker),
                        paths,
                        logs,
                        snap: *s,
                        next_barrier: 1,
                    });
                }
                Some(Event::Log(l)) => logs.push(l),
                Some(Event::Fatal(e)) => return Err(e),
                Some(Event::Barrier(_)) => {}
                Some(Event::Stopped) => return Err("控制线程在首个快照前退出".into()),
                None => {}
            }
        }
    }

    fn wait_snapshot(&mut self, barrier: Option<u64>) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("等待控制线程响应超时".into());
            }
            let w = self.worker.as_ref().ok_or("会话已关闭")?;
            match w.recv_timeout(left) {
                Some(Event::Snapshot(s)) => {
                    self.snap = *s;
                    if barrier.is_none() {
                        return Ok(());
                    }
                }
                Some(Event::Log(l)) => self.logs.push(l),
                Some(Event::Fatal(e)) => return Err(e),
                Some(Event::Barrier(id)) if barrier == Some(id) => return Ok(()),
                Some(Event::Barrier(_)) => {}
                Some(Event::Stopped) => return Err("控制线程已退出".into()),
                None => {}
            }
        }
    }

    fn exec(&mut self, cmds: &[Command]) -> Result<(), String> {
        let barrier = self.next_barrier;
        self.next_barrier += 1;
        {
            let w = self.worker.as_ref().ok_or("会话已关闭")?;
            for cmd in cmds {
                if !w.send(cmd.clone()) {
                    return Err("控制线程未响应".into());
                }
            }
            listend(&w.send(Command::Tick));
            if !w.send(Command::Barrier { id: barrier }) {
                return Err("控制线程未能接收同步栅栏".into());
            }
        }
        self.wait_snapshot(Some(barrier))
    }

    fn close(mut self) {
        if let Some(w) = self.worker.take() {
            w.join();
        }
    }
}

fn listend(sent: &bool) {
    if !sent {
        eprintln!("GaleDeck: 控制线程未能接收刷新命令");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.join();
        }
    }
}

fn fmt_temp(v: Option<f32>) -> String {
    v.map(|x| format!("{x:.0}°C"))
        .unwrap_or_else(|| "--".into())
}

fn fmt_rpm(v: Option<u32>) -> String {
    v.map(|x| format!("{x} RPM")).unwrap_or_else(|| "--".into())
}

fn fmt_power(p: &PowerSettings) -> String {
    format!(
        "AC: 睿频档 {} / EPP {} / 上限 {}%   DC: 睿频档 {} / EPP {} / 上限 {}%",
        p.boost_ac, p.epp_ac, p.max_ac, p.boost_dc, p.epp_dc, p.max_dc
    )
}

fn print_status(s: &Snapshot) {
    let caps = &s.caps;
    println!(
        "设备    {} {}  (BIOS {})",
        caps.vendor, caps.model, caps.bios
    );
    println!(
        "后端    {}  |  管理员: {}  |  热策略 API: {}  |  电源 API: {}",
        caps.backend,
        yesno(caps.admin),
        yesno(caps.thermal_api),
        yesno(caps.power_api)
    );
    let scenario = s
        .active_scenario
        .map(|x| format!("{} ({})", x.name(), x.key()))
        .unwrap_or_else(|| "手动/固件探测".into());
    println!(
        "场景    {scenario}  |  风扇模式: {}  |  遥测: {}",
        s.fan_mode.name(),
        if s.telemetry_ok { "正常" } else { "异常" }
    );
    let profile = ProfileInfo::from_id(s.thermal.profile_id);
    println!(
        "热策略  0x{:02X} {}  |  硬件由 GaleDeck 接管: {}  |  回滚基线: {}",
        s.thermal.profile_id,
        profile.name,
        yesno(s.owned),
        yesno(s.rollback_available)
    );
    println!(
        "系统    CPU {:.0}%{}  |  {}",
        s.system.cpu_usage_pct,
        s.system
            .gpu
            .as_ref()
            .and_then(|g| g.util_pct)
            .map(|u| format!(" · GPU {u:.0}%"))
            .unwrap_or_default(),
        if s.system.on_ac {
            "接通电源"
        } else {
            "电池供电"
        }
    );
    print!("温度   ");
    if caps.sensors.is_empty() {
        print!(" 固件未报告传感器");
    } else {
        for info in &caps.sensors {
            print!("  {} {}", info.label, fmt_temp(s.thermal.sensor(info.id)));
        }
    }
    println!();
    print!("风扇   ");
    if caps.fans.is_empty() {
        print!(" 固件未报告可控风扇");
    } else {
        for fan in &caps.fans {
            let rpm = s
                .thermal
                .fans
                .iter()
                .find(|f| f.id == fan.id)
                .and_then(|f| f.rpm);
            let target = s
                .targets
                .iter()
                .find(|t| t.fan_id == fan.id)
                .map(|t| format!(" → 目标 {}%", t.percent))
                .unwrap_or_default();
            print!("  {} {}{}", fan.label, fmt_rpm(rpm), target);
        }
    }
    println!();
    println!("电源    {}", fmt_power(&s.power));
    print_gpu_line(&s.gpu);
    if let Some(smart) = &s.smart {
        println!(
            "智能    负载 {:.0}% · 前馈 {}% · {} · {}",
            smart.load_pct,
            smart.feedforward_pct,
            if smart.performance {
                "高性能档"
            } else {
                "日常档"
            },
            smart.reason
        );
    }
    println!(
        "策略    自动托管 {} · 游戏自动 {} · 离电自动 {} · 场景联动电源 {}",
        yesno(s.auto_enabled),
        yesno(s.auto_game),
        yesno(s.auto_battery),
        yesno(s.power_link)
    );
    println!(
        "采样    SEQ {} · {} ms{}",
        s.seq,
        s.latency_ms,
        s.error
            .as_ref()
            .map(|e| format!(" · 错误: {e}"))
            .unwrap_or_default()
    );
    if let Some(e) = &caps.power_read_error {
        println!("提示    电源读数: {e}");
    }
    for n in &caps.notes {
        println!("备注    {n}");
    }
}

fn yesno(v: bool) -> &'static str {
    if v {
        "是"
    } else {
        "否"
    }
}

fn print_gpu_line(gpu: &GpuTuning) {
    if gpu.supported {
        println!(
            "GPU     核心 {:+#} MHz · 显存 {:+#} MHz  |  驱动调频{}  |  G 模式自动应用 {}",
            gpu.current.core_mhz,
            gpu.current.mem_mhz,
            if gpu.applied {
                "生效中"
            } else {
                "未激活"
            },
            if gpu.enabled { "开" } else { "关" }
        );
    } else {
        println!(
            "GPU     驱动调频不可用：{}",
            gpu.error.as_deref().unwrap_or("未检测到 NVIDIA 设备")
        );
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn print_json(s: &Snapshot) {
    let caps = &s.caps;
    let sensors: Vec<String> = caps
        .sensors
        .iter()
        .map(|info| {
            let t = s
                .thermal
                .sensor(info.id)
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "null".into());
            format!(
                "{{\"id\":{},\"label\":\"{}\",\"celsius\":{t}}}",
                info.id,
                json_escape(&info.label)
            )
        })
        .collect();
    let fans: Vec<String> = caps
        .fans
        .iter()
        .map(|fan| {
            let rpm = s
                .thermal
                .fans
                .iter()
                .find(|f| f.id == fan.id)
                .and_then(|f| f.rpm)
                .map(|v| v.to_string())
                .unwrap_or_else(|| "null".into());
            let target = s
                .targets
                .iter()
                .find(|t| t.fan_id == fan.id)
                .map(|t| t.percent.to_string())
                .unwrap_or_else(|| "null".into());
            format!(
                "{{\"id\":{},\"label\":\"{}\",\"rpm\":{rpm},\"target_percent\":{target}}}",
                fan.id,
                json_escape(&fan.label)
            )
        })
        .collect();
    let gpu = s.system.gpu.as_ref();
    let gt = &s.gpu;
    let gpu_tuning = format!(
        "{{\"supported\":{},\"core_offset_mhz\":{},\"mem_offset_mhz\":{},\"enabled\":{},\"applied\":{},\"requested_core_mhz\":{},\"requested_mem_mhz\":{},\"error\":{}}}",
        gt.supported,
        gt.current.core_mhz,
        gt.current.mem_mhz,
        gt.enabled,
        gt.applied,
        gt.requested.core_mhz,
        gt.requested.mem_mhz,
        gt.error.as_ref().map(|x| format!("\"{}\"", json_escape(x))).unwrap_or_else(|| "null".into()),
    );
    let p = &s.power;
    let smart = s
        .smart
        .as_ref()
        .map(|v| {
            format!(
                "{{\"load_percent\":{:.1},\"feedforward_percent\":{},\"performance\":{},\"waiting\":{},\"reason\":\"{}\"}}",
                v.load_pct,
                v.feedforward_pct,
                v.performance,
                v.waiting,
                json_escape(&v.reason)
            )
        })
        .unwrap_or_else(|| "null".into());
    println!(
        "{{\"device\":{{\"vendor\":\"{}\",\"model\":\"{}\",\"bios\":\"{}\",\"backend\":\"{}\",\"admin\":{},\"thermal_api\":{},\"power_api\":{}}},\"telemetry_ok\":{},\"owned\":{},\"rollback_available\":{},\"active_scenario\":{},\"fan_mode\":\"{}\",\"profile_id\":{},\"profile_name\":\"{}\",\"sensors\":[{}],\"fans\":[{}],\"system\":{{\"on_ac\":{},\"battery_percent\":{},\"cpu_usage_percent\":{:.1},\"gpu_util_percent\":{},\"gpu_power_w\":{}}},\"power\":{{\"boost_ac\":{},\"boost_dc\":{},\"epp_ac\":{},\"epp_dc\":{},\"max_ac\":{},\"max_dc\":{}}},\"gpu_tuning\":{},\"smart\":{},\"auto\":{{\"enabled\":{},\"game\":{},\"battery\":{},\"power_link\":{}}},\"latency_ms\":{},\"error\":{},\"notice\":{}}}",
        json_escape(&caps.vendor), json_escape(&caps.model), json_escape(&caps.bios), json_escape(&caps.backend), caps.admin, caps.thermal_api, caps.power_api,
        s.telemetry_ok, s.owned, s.rollback_available,
        s.active_scenario.map(|x| format!("\"{}\"", x.key())).unwrap_or_else(|| "null".into()),
        s.fan_mode.key(), s.thermal.profile_id, json_escape(&ProfileInfo::from_id(s.thermal.profile_id).name),
        sensors.join(","), fans.join(","),
        s.system.on_ac,
        s.system.battery_pct.map(|v| format!("{v:.1}")).unwrap_or_else(|| "null".into()),
        s.system.cpu_usage_pct,
        gpu.and_then(|g| g.util_pct).map(|v| format!("{v:.1}")).unwrap_or_else(|| "null".into()),
        gpu.and_then(|g| g.power_w).map(|v| format!("{v:.1}")).unwrap_or_else(|| "null".into()),
        p.boost_ac, p.boost_dc, p.epp_ac, p.epp_dc, p.max_ac, p.max_dc, gpu_tuning, smart,
        s.auto_enabled, s.auto_game, s.auto_battery, s.power_link, s.latency_ms,
        s.error.as_ref().map(|x| format!("\"{}\"", json_escape(x))).unwrap_or_else(|| "null".into()),
        s.notice.as_ref().map(|x| format!("\"{}\"", json_escape(x))).unwrap_or_else(|| "null".into()),
    );
}

fn cmd_status(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let session = Session::open(&opts)?;
    let s = &session.snap;
    if opts.json {
        print_json(s);
    } else {
        print_status(s);
    }
    Ok(())
}

fn cmd_doctor(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let session = Session::open(&opts)?;
    let s = &session.snap;
    let c = &s.caps;
    if opts.json {
        let json_text = |value: Option<&str>| {
            value
                .map(|x| format!("\"{}\"", json_escape(x)))
                .unwrap_or_else(|| "null".into())
        };
        println!(
            "{{\"device\":{{\"vendor\":\"{}\",\"model\":\"{}\",\"bios\":\"{}\",\"backend\":\"{}\",\"admin\":{}}},\"capabilities\":{{\"thermal\":{{\"available\":{},\"profile_control\":{},\"fan_control\":{},\"fan_count\":{},\"reason\":{}}},\"power\":{{\"available\":{},\"reason\":{}}},\"gpu_tuning\":{{\"available\":{},\"reason\":{}}},\"telemetry\":{{\"available\":{},\"reason\":{}}}}},\"rollback_available\":{},\"error\":{}}}",
            json_escape(&c.vendor),
            json_escape(&c.model),
            json_escape(&c.bios),
            json_escape(&c.backend),
            c.admin,
            c.thermal_api,
            !c.profiles.is_empty(),
            !c.fans.is_empty(),
            c.fans.len(),
            json_text(c.notes.first().map(String::as_str)),
            c.power_api,
            json_text(c.power_read_error.as_deref()),
            s.gpu.supported,
            json_text(s.gpu.error.as_deref()),
            s.telemetry_ok,
            json_text(s.error.as_deref()),
            s.rollback_available,
            json_text(s.error.as_deref()),
        );
        return Ok(());
    }
    println!("GaleDeck 诊断报告");
    print_status(s);
    println!("\n自检项");
    let row = |ok: bool, label: &str, detail: &str| {
        println!("  [{}] {label}  {detail}", if ok { "PASS" } else { "WARN" });
    };
    row(true, "后端初始化", &c.backend);
    row(
        c.admin,
        "管理员权限",
        if c.admin {
            "可写入固件热策略与风扇"
        } else {
            "固件写入可能被拒绝"
        },
    );
    row(
        c.thermal_api,
        "AWCC 热接口",
        if c.thermal_api {
            "可读取热策略与风扇"
        } else {
            "未发现可用接口，将依赖电源策略"
        },
    );
    row(
        c.power_api,
        "Windows 电源接口",
        if c.power_api {
            "可读写处理器电源设置"
        } else {
            "电源方案不可写"
        },
    );
    row(
        s.telemetry_ok,
        "遥测采样",
        if s.telemetry_ok {
            "新鲜"
        } else {
            "读数陈旧或无有效传感器"
        },
    );
    let fresh = c
        .sensors
        .iter()
        .filter(|i| s.thermal.sensor(i.id).is_some())
        .count();
    row(
        fresh > 0,
        "温度传感器",
        &format!("{fresh}/{} 个有有效读数", c.sensors.len()),
    );
    let spinnable = c
        .fans
        .iter()
        .filter(|f| {
            s.thermal
                .fans
                .iter()
                .any(|x| x.id == f.id && x.rpm.is_some())
        })
        .count();
    row(
        spinnable > 0,
        "风扇转速",
        &format!("{spinnable}/{} 个可读", c.fans.len()),
    );
    row(true, "防过热保护", "任一热区达到 92°C 时风扇强制 100%");
    row(
        s.gpu.supported,
        "NVIDIA 驱动调频",
        &if s.gpu.supported {
            format!(
                "NVML 可读写，当前核心 {:+#} MHz / 显存 {:+#} MHz",
                s.gpu.current.core_mhz, s.gpu.current.mem_mhz
            )
        } else {
            s.gpu
                .error
                .clone()
                .unwrap_or_else(|| "未检测到支持的 NVIDIA 设备".into())
        },
    );
    if s.rollback_available {
        println!("  回滚基线已保存，可通过 galedeck rollback 还原。");
    }
    if let Some(e) = &s.error {
        println!("  最近错误: {e}");
    }
    for n in &c.notes {
        println!("  {n}");
    }
    Ok(())
}

fn cmd_tcc_probe(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let report = galedeck::tcc_probe::run_read_only_probe()?;
    if opts.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_text());
    }
    Ok(())
}

fn parse_scenario(s: &str) -> Result<ScenarioId, String> {
    let id = ScenarioId::parse(s).ok_or_else(|| format!("未知场景 `{s}`"))?;
    if id == ScenarioId::Custom {
        return Err("自定义模式请用 `galedeck fan curve` 或 `galedeck fan manual` 进入".into());
    }
    Ok(id)
}

fn print_effect(s: &Snapshot, sion: &str) {
    println!("{sion}");
    println!(
        "  场景: {}  |  风扇模式: {}",
        s.active_scenario
            .map(|x| x.name())
            .unwrap_or("手动/固件探测"),
        s.fan_mode.name()
    );
    println!(
        "  固件热策略: {} (0x{:02X})  |  接管: {}",
        ProfileInfo::from_id(s.thermal.profile_id).name,
        s.thermal.profile_id,
        yesno(s.owned)
    );
    let targets: Vec<String> = s
        .targets
        .iter()
        .map(|t| format!("#{}→{}%", t.fan_id, t.percent))
        .collect();
    if !targets.is_empty() {
        println!("  风扇目标: {}", targets.join("  "));
    }
    println!("  电源策略: {}", fmt_power(&s.power));
    if s.gpu.supported {
        println!(
            "  GPU 偏移: 核心 {:+#} MHz / 显存 {:+#} MHz（{}）",
            s.gpu.current.core_mhz,
            s.gpu.current.mem_mhz,
            if s.gpu.applied {
                "驱动已确认"
            } else {
                "未激活"
            }
        );
    } else if let Some(error) = &s.gpu.error {
        println!("  GPU 调频: 不可用 · {error}");
    }
    if let Some(n) = &s.notice {
        println!("  提示: {n}");
    }
    if let Some(e) = &s.error {
        println!("  错误: {e}");
    }
}

fn cmd_scenario(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let name = opts
        .positional
        .first()
        .ok_or("用法: galedeck scenario <gmode|balanced|quiet|smart|manual>")?;
    let id = parse_scenario(name)?;
    let mut session = Session::open(&opts)?;
    session.exec(&[Command::SetScenario(id)])?;
    let s = session.snap.clone();
    print_effect(&s, &format!("已切换场景 → {}", id.name()));
    session.close();
    Ok(())
}

fn cmd_fan(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &["preset", "duties", "name", "cpu", "gpu"], &[])?;
    let action = opts
        .positional
        .first()
        .map(String::as_str)
        .ok_or("用法: galedeck fan <firmware|curve|manual> ...")?;
    let mut session = Session::open(&opts)?;
    match action {
        "firmware" => session.exec(&[Command::SetFanMode(FanMode::Firmware)])?,
        "curve" => {
            let (duties, name) = if let Some(raw) = opts.flag("duties") {
                let vals: Vec<u8> = raw
                    .split(',')
                    .map(|x| {
                        x.trim()
                            .parse::<u8>()
                            .map_err(|_| format!("无效占空比 `{x}`"))
                    })
                    .collect::<Result<_, _>>()?;
                if vals.len() != CURVE_TEMPS.len() {
                    return Err(format!(
                        "--duties 需要 {} 个 30–100 的整数",
                        CURVE_TEMPS.len()
                    ));
                }
                if vals.iter().any(|v| *v < MIN_USER_FAN || *v > 100) {
                    return Err(format!("占空比下限为 {MIN_USER_FAN}%，上限 100%"));
                }
                (vals, opts.flag("name").unwrap_or("自定义").to_string())
            } else {
                let preset = opts.flag("preset").unwrap_or("balanced");
                let (name, vals): (&str, [u8; 6]) = match preset.to_ascii_lowercase().as_str() {
                    "quiet" | "silent" | "静音" | "安静" => ("静音", CURVE_QUIET),
                    "balanced" | "balance" | "均衡" | "正常" => ("正常", CURVE_BALANCED),
                    "performance" | "perf" | "strong" | "强劲" | "性能" => {
                        ("强冷", CURVE_PERFORMANCE)
                    }
                    _ => return Err(format!("未知曲线预设 `{preset}`")),
                };
                (vals.to_vec(), name.to_string())
            };
            let disp = format!(
                "{name} [{}]",
                duties
                    .iter()
                    .map(|d| format!("{d}%"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            session.exec(&[
                Command::SetCurve { duties, name },
                Command::SetFanMode(FanMode::Adaptive),
            ])?;
            let s = session.snap.clone();
            print_effect(&s, &format!("已启用智能闭环 → {disp}"));
            for l in session
                .logs
                .iter()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                if matches!(
                    l.level,
                    LogLevel::Warn | LogLevel::Error | LogLevel::Good | LogLevel::Action
                ) {
                    println!("  [{}] {}", l.time, l.message);
                }
            }
            session.close();
            return Ok(());
        }
        "manual" => {
            let cpu_raw = opts
                .flag("cpu")
                .map(str::to_string)
                .or_else(|| opts.positional.get(1).cloned())
                .ok_or("manual 需要 CPU 占空比")?;
            let gpu_raw = opts
                .flag("gpu")
                .map(str::to_string)
                .or_else(|| opts.positional.get(2).cloned())
                .ok_or("manual 需要 GPU 占空比")?;
            let cpu: u8 = cpu_raw
                .parse()
                .map_err(|_| format!("无效 CPU 占空比 `{cpu_raw}`"))?;
            let gpu: u8 = gpu_raw
                .parse()
                .map_err(|_| format!("无效 GPU 占空比 `{gpu_raw}`"))?;
            if cpu > 100 || gpu > 100 {
                return Err("占空比上限 100%".into());
            }
            session.exec(&[Command::SetManualFans { cpu, gpu }])?;
        }
        other => return Err(format!("未知风扇子命令 `{other}`")),
    }
    let s = session.snap.clone();
    print_effect(&s, &format!("风扇模式 → {}", s.fan_mode.name()));
    session.close();
    Ok(())
}

fn parse_power_setting(s: &str, key: &str, p: &mut PowerSettings) -> Result<(), String> {
    let v: u32 = s.parse().map_err(|_| format!("--{key} 需要整数"))?;
    match key {
        "boost-ac" => p.boost_ac = v,
        "boost-dc" => p.boost_dc = v,
        "epp-ac" => p.epp_ac = v,
        "epp-dc" => p.epp_dc = v,
        "max-ac" => p.max_ac = v,
        "max-dc" => p.max_dc = v,
        _ => {}
    }
    Ok(())
}

fn cmd_power(args: &[String]) -> Result<(), String> {
    let keys = [
        "boost-ac", "boost-dc", "epp-ac", "epp-dc", "max-ac", "max-dc",
    ];
    let opts = CliOptions::parse(args, &keys, &[])?;
    let sub = opts
        .positional
        .first()
        .map(String::as_str)
        .unwrap_or("show");
    match sub {
        "show" => {
            let session = Session::open(&opts)?;
            let p = &session.snap.power;
            println!("当前电源策略 (后端 {})", session.snap.caps.backend);
            print_power(p, &session.snap);
            Ok(())
        }
        "preset" => {
            let name = opts
                .positional
                .get(1)
                .ok_or("用法: galedeck power preset <quiet|balanced|gmode|saver>")?;
            let id = parse_scenario(name)?;
            let p = id.power().ok_or("该场景没有电源预设")?.clamped();
            let mut session = Session::open(&opts)?;
            session.exec(&[Command::ApplyPower(p)])?;
            let s = session.snap.clone();
            print_effect(&s, &format!("已应用电源预设 → {}", id.name()));
            session.close();
            Ok(())
        }
        "set" => {
            let mut session = Session::open(&opts)?;
            let mut p = session.snap.power.clone();
            if opts.flags.is_empty() {
                return Err("power set 至少提供一个 --boost-ac/--boost-dc/--epp-ac/--epp-dc/--max-ac/--max-dc".into());
            }
            for (key, val) in &opts.flags {
                parse_power_setting(val, key, &mut p)?;
            }
            let p = p.clamped();
            session.exec(&[Command::ApplyPower(p.clone())])?;
            let s = session.snap.clone();
            print_effect(&s, &format!("已写入电源策略 → {}", fmt_power(&p)));
            if !session.logs.iter().any(|l| l.message.contains("电源")) && !s.power.eq(&p) {
                println!("  注意: 读回的数值与写入不完全一致，可能受固件或当前电源方案限制。");
            }
            session.close();
            Ok(())
        }
        other => Err(format!("未知 power 子命令 `{other}`")),
    }
}

fn print_power(p: &PowerSettings, s: &Snapshot) {
    println!(
        "  AC: 睿频档 {} / EPP {} / 最大频率 {}%",
        p.boost_ac, p.epp_ac, p.max_ac
    );
    println!(
        "  DC: 睿频档 {} / EPP {} / 最大频率 {}%",
        p.boost_dc, p.epp_dc, p.max_dc
    );
    println!("  当前供电: {}", if s.system.on_ac { "AC" } else { "DC" });
}

fn on_off(s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "enable" | "enabled" | "开" | "开启" => Ok(true),
        "off" | "false" | "0" | "disable" | "disabled" | "关" | "关闭" => Ok(false),
        _ => Err(format!("需要 on 或 off，得到 `{s}`")),
    }
}

fn cmd_auto(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let sub = opts
        .positional
        .first()
        .map(String::as_str)
        .unwrap_or("show");
    let mut session = Session::open(&opts)?;
    let s = &session.snap;
    let (main, game, battery) = (s.auto_enabled, s.auto_game, s.auto_battery);
    match sub {
        "show" => {
            println!("自动托管: {}", yesno(main));
            println!("游戏自动 G 模式: {}", yesno(game));
            println!("离电自动智能: {}", yesno(battery));
            println!("场景联动电源策略: {}", yesno(s.power_link));
            Ok(())
        }
        "main" => {
            let v = on_off(
                opts.positional
                    .get(1)
                    .ok_or("用法: galedeck auto main <on|off>")?,
            )?;
            session.exec(&[Command::SetAuto {
                enabled: v,
                game,
                battery,
            }])?;
            println!("自动托管 → {}", yesno(v));
            session.close();
            Ok(())
        }
        "game" => {
            let v = on_off(
                opts.positional
                    .get(1)
                    .ok_or("用法: galedeck auto game <on|off>")?,
            )?;
            session.exec(&[Command::SetAuto {
                enabled: main,
                game: v,
                battery,
            }])?;
            println!("游戏自动 G 模式 → {}", yesno(v));
            session.close();
            Ok(())
        }
        "battery" => {
            let v = on_off(
                opts.positional
                    .get(1)
                    .ok_or("用法: galedeck auto battery <on|off>")?,
            )?;
            session.exec(&[Command::SetAuto {
                enabled: main,
                game,
                battery: v,
            }])?;
            println!("离电自动智能 → {}", yesno(v));
            session.close();
            Ok(())
        }
        "link" => {
            let v = on_off(
                opts.positional
                    .get(1)
                    .ok_or("用法: galedeck auto link <on|off>")?,
            )?;
            session.exec(&[Command::SetPowerLink(v)])?;
            println!("场景联动电源策略 → {}", yesno(v));
            session.close();
            Ok(())
        }
        other => Err(format!("未知 auto 子命令 `{other}`")),
    }
}

fn cmd_telemetry(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let v = on_off(
        opts.positional
            .first()
            .ok_or("用法: galedeck telemetry <on|off>")?,
    )?;
    let mut session = Session::open(&opts)?;
    session.exec(&[Command::SetTelemetry(v)])?;
    println!("周期遥测 CSV 记录 → {}", if v { "开启" } else { "暂停" });
    if let Some(p) = session.paths.config().parent() {
        println!("数据目录: {}", p.display());
    }
    session.close();
    Ok(())
}

fn cmd_gpu(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let action = opts
        .positional
        .first()
        .map(String::as_str)
        .unwrap_or("show");
    let mut session = Session::open(&opts)?;
    match action {
        "show" | "status" => print_status(&session.snap),
        "off" | "reset" => {
            let desired = session.snap.gpu.requested;
            session.exec(&[Command::ApplyGpuTuning {
                enabled: false,
                core_mhz: desired.core_mhz,
                mem_mhz: desired.mem_mhz,
            }])?;
            if session.snap.gpu.applied {
                return Err(session
                    .snap
                    .gpu
                    .error
                    .clone()
                    .unwrap_or_else(|| "GPU 偏移还原未确认".into()));
            }
            print_effect(&session.snap, "已关闭 GPU 驱动调频");
        }
        "set" => {
            if opts.positional.len() != 3 {
                return Err(
                    "用法: galedeck gpu set <core_mhz> <mem_mhz>（单位 MHz，可带正负号）".into(),
                );
            }
            let core: i32 = opts.positional[1]
                .parse()
                .map_err(|_| "核心偏移需要整数 MHz".to_string())?;
            let mem: i32 = opts.positional[2]
                .parse()
                .map_err(|_| "显存偏移需要整数 MHz".to_string())?;
            session.exec(&[Command::ApplyGpuTuning {
                enabled: true,
                core_mhz: core,
                mem_mhz: mem,
            }])?;
            let gpu = &session.snap.gpu;
            if !gpu.applied
                || gpu.current
                    != (GpuOffsets {
                        core_mhz: core,
                        mem_mhz: mem,
                    })
            {
                return Err(gpu
                    .error
                    .clone()
                    .unwrap_or_else(|| "GPU 驱动未确认请求的偏移".into()));
            }
            print_effect(&session.snap, "NVIDIA 驱动偏移已应用并回读确认");
        }
        other => return Err(format!("未知 gpu 子命令 `{other}`，可用 show | set | off")),
    }
    session.close();
    Ok(())
}

fn cmd_rollback(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &[], &[])?;
    let mut session = Session::open(&opts)?;
    session.exec(&[Command::Restore])?;
    let s = session.snap.clone();
    print_effect(&s, "已恢复接管前基线");
    session.close();
    Ok(())
}

fn cmd_export(args: &[String]) -> Result<(), String> {
    let opts = CliOptions::parse(args, &["output"], &[])?;
    let mut session = Session::open(&opts)?;
    let path = match opts.flag("output") {
        Some(p) => PathBuf::from(p),
        None => session
            .paths
            .exports_dir()
            .join(format!("galedeck-cli-{}.csv", unix_ms())),
    };
    let abs = if path.is_absolute() {
        path.clone()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(&path)
    };
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建导出目录失败: {e}"))?;
    }
    session.exec(&[Command::ExportCsv { path: abs.clone() }])?;
    if abs.exists() {
        println!("已导出遥测 CSV → {}", abs.display());
        Ok(())
    } else {
        let logs: Vec<String> = session
            .logs
            .iter()
            .rev()
            .take(5)
            .map(|l| l.message.clone())
            .collect();
        Err(format!("导出文件未生成。最近日志: {}", logs.join(" | ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn gui_launch_detection_matches_entry_rules() {
        assert!(is_gui_invocation(&v(&[])));
        assert!(is_gui_invocation(&v(&["gui"])));
        assert!(is_gui_invocation(&v(&["--page", "cooling"])));
        assert!(!is_gui_invocation(&v(&["doctor"])));
        assert!(!is_gui_invocation(&v(&["status", "--json"])));
    }

    #[test]
    fn retry_is_offered_only_for_interactive_gui_launches() {
        assert!(should_offer_startup_retry(&v(&[])));
        assert!(should_offer_startup_retry(&v(&["gui", "--page", "home"])));
        assert!(!should_offer_startup_retry(&v(&["gui", "--simulate"])));
        assert!(!should_offer_startup_retry(&v(&[
            "--screenshot",
            "shot.png"
        ])));
        assert!(!should_offer_startup_retry(&v(&["doctor"])));
    }

    #[test]
    fn startup_error_text_contains_log_path_and_retry_action() {
        let text = startup_error_text(
            "AWCC 拒绝访问",
            Some(Path::new(
                r"C:\Users\me\AppData\Local\GaleDeck\logs\startup.log",
            )),
            true,
        );
        assert!(text.contains("AWCC 拒绝访问"));
        assert!(text.contains("startup.log"));
        assert!(text.contains("重试"));
        assert!(text.contains("awcc-bridge-stderr.log"));

        let no_retry = startup_error_text("bad", Some(Path::new("startup.log")), false);
        assert!(!no_retry.contains("点击“重试”"));
    }

    #[cfg(feature = "windows-gui")]
    #[test]
    fn startup_log_appends_multiple_attempts_with_context() {
        let path = std::env::temp_dir().join(format!(
            "galedeck-startup-log-test-{}-{}.log",
            std::process::id(),
            unix_ms()
        ));
        let _ = std::fs::remove_file(&path);
        append_startup_error_entry(
            &path,
            "2026-12-19",
            "10:20:30",
            "0.7.0",
            r"C:\Apps\GaleDeck.exe",
            r"C:\Users\me",
            "AWCC Access denied",
        )
        .unwrap();
        append_startup_error_entry(
            &path,
            "2026-12-19",
            "10:21:00",
            "0.7.0",
            r"C:\Apps\GaleDeck.exe",
            r"C:\Users\me",
            "bridge exited",
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("2026-12-19 10:20:30"));
        assert!(text.contains("AWCC Access denied"));
        assert!(text.contains("bridge exited"));
        assert!(text.contains(r"exe: C:\Apps\GaleDeck.exe"));
        assert_eq!(text.matches("GaleDeck 0.7.0").count(), 2);
    }
}
