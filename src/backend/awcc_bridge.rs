//! Line-oriented bridge to Windows PowerShell's `System.Management` WMI stack.
//!
//! On several Dell G-series firmwares the ACPI WMI provider rejects methods
//! invoked through a regular application COM proxy (`WBEM_E_ACCESS_DENIED`),
//! while the managed `ManagementObject` path works reliably. One hidden,
//! long-lived PowerShell process owns that proxy; every AWCC read/write goes
//! through it. Other telemetry and power settings stay entirely native.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SCRIPT_NAME: &str = "awcc_bridge.ps1";

/// The bridge script is shipped next to the executable. During `cargo run` or
/// `cargo test` it is also found in the source tree. Keeping it as a read-only
/// resource avoids extracting executable code into a shared temp directory.
fn locate_script() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(explicit) = std::env::var_os("GALEDECK_AWCC_SCRIPT") {
        candidates.push(PathBuf::from(explicit));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(SCRIPT_NAME));
            candidates.push(dir.join("backend").join(SCRIPT_NAME));
            if let Some(workspace) = dir.parent().and_then(|p| p.parent()) {
                candidates.push(workspace.join("src").join("backend").join(SCRIPT_NAME));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("src").join("backend").join(SCRIPT_NAME));
    }
    if let Some(found) = candidates.iter().find(|p| p.is_file()) {
        return Ok(found.clone());
    }
    Err(format!(
        "未找到 AWCC 桥接脚本 {SCRIPT_NAME}；请将它与 galedeck.exe 放在同一目录"
    ))
}

pub struct AwccBridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    instance: String,
}

impl AwccBridge {
    pub fn connect() -> Result<Self, String> {
        let script = locate_script()?;
        let shell = std::env::var_os("GALEDECK_POWERSHELL")
            .unwrap_or_else(|| OsString::from("powershell.exe"));
        let mut child = Command::new(shell)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("启动 AWCC WMI 桥接失败：{e}"))?;
        let stdin = child.stdin.take().ok_or("AWCC 桥接缺少 stdin")?;
        let stdout = child.stdout.take().ok_or("AWCC 桥接缺少 stdout")?;
        let mut bridge = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            instance: String::new(),
        };
        let banner = bridge.read_line()?;
        if let Some(rest) = banner.strip_prefix("READY ") {
            bridge.instance = rest.to_string();
            Ok(bridge)
        } else {
            Err(format!("AWCC WMI 桥接初始化失败：{banner}"))
        }
    }

    pub fn instance(&self) -> &str {
        &self.instance
    }

    pub fn call(&mut self, method: &str, arg: u32) -> Result<u32, String> {
        if !matches!(
            method,
            "Thermal_Information" | "Thermal_Control" | "GetFanSensors"
        ) {
            return Err(format!("不允许的 AWCC 方法：{method}"));
        }
        writeln!(self.stdin, "{method} {arg}").map_err(|e| format!("写入 AWCC 桥接失败：{e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("刷新 AWCC 桥接失败：{e}"))?;
        let reply = self.read_line()?;
        if let Some(hex) = reply.strip_prefix("OK ") {
            u32::from_str_radix(hex.trim(), 16)
                .map_err(|e| format!("AWCC 桥接返回了非法数值 {hex:?}：{e}"))
        } else {
            let reason = reply.strip_prefix("ERR ").unwrap_or(&reply);
            Err(format!("{method}(0x{arg:08X}) 调用失败：{reason}"))
        }
    }

    fn read_line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        let n = self
            .stdout
            .read_line(&mut line)
            .map_err(|e| format!("读取 AWCC 桥接失败：{e}"))?;
        if n == 0 {
            return Err("AWCC WMI 桥接进程已退出".into());
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_string())
    }
}

impl Drop for AwccBridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
