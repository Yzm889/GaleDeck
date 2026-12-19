//! Line-oriented bridge to Windows PowerShell's `System.Management` WMI stack.
//!
//! On several Dell G-series firmwares the ACPI WMI provider rejects methods
//! invoked through a regular application COM proxy (`WBEM_E_ACCESS_DENIED`),
//! while the managed `ManagementObject` path works reliably. One hidden,
//! long-lived PowerShell process owns that proxy; every AWCC read/write goes
//! through it. Other telemetry and power settings stay entirely native.

use crate::config::{local_times, AppPaths};
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Embedded at compile time: the release executable is self-contained and does
/// not need a loose script next to it or a writable temporary directory.
const EMBEDDED_SCRIPT: &str = include_str!("awcc_bridge.ps1");

/// PowerShell's `-EncodedCommand` reads UTF-16LE bytes encoded as standard
/// base64. Keeping the script on the command line avoids writing code to disk.
fn encode_powershell(command: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut utf16 = Vec::with_capacity(command.len() * 2);
    for unit in command.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity(utf16.len().div_ceil(3) * 4);
    for chunk in utf16.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 0x03) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b & 0x0F) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(c & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn open_bridge_stderr() -> Stdio {
    let paths = AppPaths::default_dir();
    if std::fs::create_dir_all(paths.logs_dir()).is_ok() {
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.bridge_stderr_log())
        {
            let (date, time, _) = local_times();
            let _ = writeln!(
                file,
                "[{date} {time}] GaleDeck {} bridge connect attempt (pid {})",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            );
            let _ = file.flush();
            return Stdio::from(file);
        }
    }
    Stdio::null()
}

pub struct AwccBridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    instance: String,
}

impl AwccBridge {
    pub fn connect() -> Result<Self, String> {
        let shell = std::env::var_os("GALEDECK_POWERSHELL")
            .unwrap_or_else(|| OsString::from("powershell.exe"));
        let mut command = Command::new(shell);
        command.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ]);
        if let Some(explicit) = std::env::var_os("GALEDECK_AWCC_SCRIPT") {
            // Test hook for protocol fakes; production uses the embedded text.
            let script = PathBuf::from(explicit);
            if !script.is_file() {
                return Err(format!("AWCC 桥接脚本不存在：{}", script.display()));
            }
            command.arg("-File").arg(script);
        } else {
            command
                .arg("-EncodedCommand")
                .arg(encode_powershell(EMBEDDED_SCRIPT));
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(open_bridge_stderr())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_script_uses_power_shell_utf16_base64() {
        assert_eq!(encode_powershell("A"), "QQA=");
        assert_eq!(encode_powershell("AB"), "QQBCAA==");
        assert!(!EMBEDDED_SCRIPT.is_empty());
        assert!(EMBEDDED_SCRIPT.contains("AWCCWmiMethodFunction"));
        let encoded = encode_powershell(EMBEDDED_SCRIPT);
        assert!(encoded.len() > 4096 && encoded.len() % 4 == 0);
        assert!(encoded
            .bytes()
            .all(|b| { b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=') }));
    }
}
