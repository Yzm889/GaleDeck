//! Phase 2 read-only TCC feasibility probe.
//!
//! This module never writes firmware, BIOS attributes, MSRs or power settings.
//! It only inspects which user-mode interfaces exist on the current machine so
//! the unified thermal engine can decide whether TCC is a safe runtime actuator
//! or a BIOS-only/diagnostic reference.

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Strictly read-only PowerShell probe. Keep it ASCII-only so output does not
/// depend on the console code page. It intentionally never invokes a CIM/WMI
/// method, edits registry keys, or restarts services.
pub const PROBE_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
function Emit([string]$k, [object]$v) {
    $s = if ($null -eq $v) { '' } else { [string]$v }
    $s = $s -replace "`r", ' ' -replace "`n", ' '
    Write-Output ($k + '=' + $s)
}
$cpu = (Get-CimInstance -ClassName Win32_Processor | Select-Object -First 1).Name
Emit 'cpu' $cpu
$bios = (Get-CimInstance -ClassName Win32_BIOS | Select-Object -First 1).SMBIOSBIOSVersion
Emit 'bios' $bios

$dcim = @(Get-CimClass -Namespace 'root\dcim\sysman' -ErrorAction SilentlyContinue)
Emit 'dcim_sysman_present' $(if ($dcim.Count -gt 0) { 'true' } else { 'false' })
$biosEnum = Get-CimClass -Namespace 'root\dcim\sysman' -ClassName 'DCIM_BIOSEnumeration' -ErrorAction SilentlyContinue
Emit 'dcim_bios_enumeration_present' $(if ($biosEnum) { 'true' } else { 'false' })
if ($biosEnum) {
    $attrs = @(Get-CimInstance -Namespace 'root\dcim\sysman' -ClassName 'DCIM_BIOSEnumeration' -ErrorAction SilentlyContinue | Where-Object { ([string]$_.AttributeName) -match 'TCC|Thermal|Fan|Performance' -or ([string]$_.InstanceName) -match 'TCC' })
    Emit 'dcim_bios_attr_count' $attrs.Count
    Emit 'dcim_bios_attrs' (($attrs | ForEach-Object { ([string]$_.AttributeName) + '=' + ([string]$_.CurrentValue) }) -join '; ')
    Emit 'dcim_bios_tcc_possible' (($attrs | Where-Object { ([string]$_.AttributeName) -match 'TCC' } | ForEach-Object { ([string]$_.AttributeName) + ':' + (($_.PossibleValues | ForEach-Object { [string]$_ }) -join ',') }) -join '; ')
}
$thermClass = Get-CimClass -Namespace 'root\dcim\sysman' -ClassName 'DCIM_ThermalInformation' -ErrorAction SilentlyContinue
Emit 'dcim_thermal_information_present' $(if ($thermClass) { 'true' } else { 'false' })
if ($thermClass) {
    $therm = @(Get-CimInstance -Namespace 'root\dcim\sysman' -ClassName 'DCIM_ThermalInformation' -ErrorAction SilentlyContinue | Where-Object { ([string]$_.AttributeName) -match 'TCC' -or ([string]$_.InstanceName) -match 'TCC' })
    Emit 'dcim_thermal_tcc_attrs' (($therm | ForEach-Object { ([string]$_.AttributeName) + '=' + ([string]$_.CurrentValue) }) -join '; ')
}

$awcc = Get-CimClass -Namespace 'root\wmi' -ClassName 'AWCCWmiMethodFunction' -ErrorAction SilentlyContinue
Emit 'awcc_wmi_present' $(if ($awcc) { 'true' } else { 'false' })
if ($awcc) {
    Emit 'awcc_thermal_methods' ((($awcc.CimClassMethods | Where-Object { $_.Name -match 'Thermal|TCC|BIOSOC' } | ForEach-Object { $_.Name })) -join ',')
}
$tz = Get-CimClass -Namespace 'root\wmi' -ClassName 'MSAcpi_ThermalZoneTemperature' -ErrorAction SilentlyContinue
Emit 'acpi_thermal_zone_present' $(if ($tz) { 'true' } else { 'false' })

$svc = @(Get-Service | Where-Object { $_.Name -match 'AWCC|Dell' -or $_.DisplayName -match 'Alienware|Dell Command' })
Emit 'dell_services' (($svc | ForEach-Object { $_.Name + '=' + ([string]$_.Status) }) -join '; ')
$uninstall = @()
foreach ($p in @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*')) {
    $uninstall += @(Get-ItemProperty -Path $p -ErrorAction SilentlyContinue | Where-Object { ([string]$_.DisplayName) -match 'Dell Command|Alienware Command Center' } | ForEach-Object { [string]$_.DisplayName })
}
Emit 'installed_tools' (($uninstall | Select-Object -Unique) -join '; ')
Emit 'msr_probe' 'not_attempted_user_mode_only'
"#;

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
        out.push(TABLE[(((b & 0x0F) << 2) | (c >> 6)) as usize] as char);
        out.push(TABLE[(c & 0x3F) as usize] as char);
    }
    while out.ends_with('=') {
        out.pop();
    }
    out
}

fn split_items(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_bool(value: Option<&String>) -> bool {
    value
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TccProbeReport {
    pub cpu: String,
    pub bios: String,
    pub dcim_sysman_present: bool,
    pub dcim_bios_enumeration_present: bool,
    pub dcim_bios_attrs: Vec<String>,
    pub dcim_bios_tcc_possible: Vec<String>,
    pub dcim_thermal_information_present: bool,
    pub dcim_thermal_tcc_attrs: Vec<String>,
    pub awcc_wmi_present: bool,
    pub awcc_thermal_methods: Vec<String>,
    pub acpi_thermal_zone_present: bool,
    pub dell_services: Vec<String>,
    pub installed_tools: Vec<String>,
    pub msr_probe: String,
}

impl TccProbeReport {
    pub fn parse(output: &str) -> Self {
        let mut map = std::collections::BTreeMap::new();
        for line in output.lines() {
            if let Some((key, value)) = line.split_once('=') {
                map.insert(key.trim().to_string(), value.trim().to_string());
            }
        }
        let get = |key: &str| map.get(key);
        Self {
            cpu: get("cpu").cloned().unwrap_or_default(),
            bios: get("bios").cloned().unwrap_or_default(),
            dcim_sysman_present: parse_bool(get("dcim_sysman_present")),
            dcim_bios_enumeration_present: parse_bool(get("dcim_bios_enumeration_present")),
            dcim_bios_attrs: get("dcim_bios_attrs")
                .map(|v| split_items(v))
                .unwrap_or_default(),
            dcim_bios_tcc_possible: get("dcim_bios_tcc_possible")
                .map(|v| split_items(v))
                .unwrap_or_default(),
            dcim_thermal_information_present: parse_bool(get("dcim_thermal_information_present")),
            dcim_thermal_tcc_attrs: get("dcim_thermal_tcc_attrs")
                .map(|v| split_items(v))
                .unwrap_or_default(),
            awcc_wmi_present: parse_bool(get("awcc_wmi_present")),
            awcc_thermal_methods: get("awcc_thermal_methods")
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            acpi_thermal_zone_present: parse_bool(get("acpi_thermal_zone_present")),
            dell_services: get("dell_services")
                .map(|v| split_items(v))
                .unwrap_or_default(),
            installed_tools: get("installed_tools")
                .map(|v| split_items(v))
                .unwrap_or_default(),
            msr_probe: get("msr_probe").cloned().unwrap_or_default(),
        }
    }

    /// TCC-related BIOS attributes discovered through Dell Command | Monitor.
    pub fn tcc_bios_attributes(&self) -> Vec<&str> {
        self.dcim_bios_attrs
            .iter()
            .chain(self.dcim_thermal_tcc_attrs.iter())
            .filter(|a| a.to_ascii_lowercase().contains("tcc"))
            .map(String::as_str)
            .collect()
    }

    pub fn bios_tcc_attribute_found(&self) -> bool {
        !self.tcc_bios_attributes().is_empty()
    }

    /// Phase 2 has not found any documented, user-mode, runtime-writable TCC
    /// interface. A Dell Command | Monitor BIOS attribute (if present) is a
    /// BIOS-level setting requiring a reboot, not a runtime actuator.
    pub fn runtime_write_interface_verified(&self) -> bool {
        false
    }

    pub fn requires_reboot(&self) -> Option<bool> {
        if self.bios_tcc_attribute_found() {
            Some(true)
        } else {
            None
        }
    }

    pub fn conclusion(&self) -> String {
        if self.bios_tcc_attribute_found() {
            format!(
                "找到 BIOS 侧 TCC 相关属性：{}。它属于 BIOS/管理配置，预计需要重启生效，不是可安全调用的运行时执行器；本次未写入任何值，需人工确认后仅可作为“重启生效”的可选实验项。",
                self.tcc_bios_attributes().join("；")
            )
        } else if !self.dcim_bios_enumeration_present && !self.dcim_thermal_information_present {
            let dcim = if self.dcim_sysman_present {
                "root\\dcim\\sysman 存在但未暴露 DCIM_BIOSEnumeration / DCIM_ThermalInformation"
            } else {
                "root\\dcim\\sysman 不可用"
            };
            format!(
                "未发现可读写的运行时 TCC 接口：{dcim}；AWCC WMI 仅暴露 {}，没有独立 TCC 方法。Dell 文档说明 TCC offset 在 BIOS 中设置（0–15，需重启）；本项目不引入未签名内核驱动直读 MSR。因此 Phase 4 的 CPU 温度墙先走 Windows 电源/睿频上限兜底，TCC 仅保留诊断扩展点。",
                if self.awcc_thermal_methods.is_empty() {
                    "通用热控方法".to_string()
                } else {
                    self.awcc_thermal_methods.join("、")
                }
            )
        } else {
            "Dell 管理接口存在，但未发现 TCC 属性；不能假设 TCC 可运行时写入，Phase 4 按 Windows 电源限温兜底执行。"
                .to_string()
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("TCC 只读探测报告（不写入任何硬件）\n");
        out.push_str(&format!(
            "  CPU: {}\n  BIOS: {}\n",
            if self.cpu.is_empty() {
                "未知"
            } else {
                &self.cpu
            },
            if self.bios.is_empty() {
                "未知"
            } else {
                &self.bios
            }
        ));
        out.push_str(&format!(
            "  root\\dcim\\sysman: {}\n",
            if self.dcim_sysman_present {
                "存在（但可能无类）"
            } else {
                "不可用"
            }
        ));
        out.push_str(&format!(
            "  DCIM_BIOSEnumeration: {} | DCIM_ThermalInformation: {}\n",
            if self.dcim_bios_enumeration_present {
                "存在"
            } else {
                "不存在"
            },
            if self.dcim_thermal_information_present {
                "存在"
            } else {
                "不存在"
            }
        ));
        out.push_str(&format!(
            "  AWCC WMI: {} | 热控方法: {}\n",
            if self.awcc_wmi_present {
                "存在"
            } else {
                "不存在"
            },
            if self.awcc_thermal_methods.is_empty() {
                "无".to_string()
            } else {
                self.awcc_thermal_methods.join(", ")
            }
        ));
        out.push_str(&format!(
            "  BIOS 侧 TCC 属性: {}\n",
            if self.tcc_bios_attributes().is_empty() {
                "未发现".to_string()
            } else {
                self.tcc_bios_attributes().join("; ")
            }
        ));
        out.push_str(&format!(
            "  ACPI 热区类: {} | MSR 探测: {}\n",
            if self.acpi_thermal_zone_present {
                "存在"
            } else {
                "不存在"
            },
            if self.msr_probe.is_empty() {
                "未执行"
            } else {
                &self.msr_probe
            }
        ));
        if !self.installed_tools.is_empty() {
            out.push_str(&format!(
                "  已安装工具: {}\n",
                self.installed_tools.join("; ")
            ));
        }
        if !self.dell_services.is_empty() {
            out.push_str(&format!("  戴尔服务: {}\n", self.dell_services.join("; ")));
        }
        out.push_str(&format!(
            "  运行时 TCC 写入接口: {}\n  结论: {}\n",
            if self.runtime_write_interface_verified() {
                "已确认"
            } else {
                "未发现/未验证"
            },
            self.conclusion()
        ));
        out
    }

    pub fn to_json(&self) -> String {
        fn escape(s: &str) -> String {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                match c {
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
        fn arr(items: &[String]) -> String {
            let inner = items
                .iter()
                .map(|x| format!("\"{}\"", escape(x)))
                .collect::<Vec<_>>()
                .join(",");
            format!("[{inner}]")
        }
        let tcc_attrs = self
            .tcc_bios_attributes()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
        format!(
            "{{\"cpu\":\"{}\",\"bios\":\"{}\",\"interfaces\":{{\"dcim_sysman\":{},\"dcim_bios_enumeration\":{},\"dcim_thermal_information\":{},\"awcc_wmi\":{},\"awcc_thermal_methods\":{},\"acpi_thermal_zone\":{}}},\"tcc\":{{\"bios_attributes\":{},\"bios_possible_values\":{},\"runtime_write_verified\":{},\"requires_reboot\":{},\"msr_probe\":\"{}\"}},\"installed_tools\":{},\"dell_services\":{},\"conclusion\":\"{}\"}}",
            escape(&self.cpu),
            escape(&self.bios),
            self.dcim_sysman_present,
            self.dcim_bios_enumeration_present,
            self.dcim_thermal_information_present,
            self.awcc_wmi_present,
            arr(&self.awcc_thermal_methods),
            self.acpi_thermal_zone_present,
            arr(&tcc_attrs),
            arr(&self.dcim_bios_tcc_possible),
            self.runtime_write_interface_verified(),
            self.requires_reboot()
                .map(|b| b.to_string())
                .unwrap_or_else(|| "null".into()),
            escape(&self.msr_probe),
            arr(&self.installed_tools),
            arr(&self.dell_services),
            escape(&self.conclusion()),
        )
    }
}

/// Run the embedded read-only probe through Windows PowerShell.
pub fn run_read_only_probe() -> Result<TccProbeReport, String> {
    let shell =
        std::env::var_os("GALEDECK_POWERSHELL").unwrap_or_else(|| OsString::from("powershell.exe"));
    let encoded = encode_powershell(PROBE_SCRIPT);
    let output = Command::new(shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("启动只读 TCC 探测失败：{e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "只读 TCC 探测进程异常退出（{}）：{}",
            output.status,
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = TccProbeReport::parse(&stdout);
    if report.cpu.is_empty()
        && report.bios.is_empty()
        && !report.awcc_wmi_present
        && !report.dcim_sysman_present
    {
        return Err("只读 TCC 探测没有返回可识别的设备信息".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_NO_TCC: &str = "\
cpu=12th Gen Intel(R) Core(TM) i7-12700H
bios=1.44.0
dcim_sysman_present=true
dcim_bios_enumeration_present=false
dcim_thermal_information_present=false
awcc_wmi_present=true
awcc_thermal_methods=Thermal_Control,Thermal_Information,BIOSOCControl
acpi_thermal_zone_present=true
dell_services=DellClientManagementService=Running; DellTechHub=Running
installed_tools=
msr_probe=not_attempted_user_mode_only
";

    #[test]
    fn parses_read_only_probe_output() {
        let report = TccProbeReport::parse(SAMPLE_NO_TCC);
        assert_eq!(report.cpu, "12th Gen Intel(R) Core(TM) i7-12700H");
        assert_eq!(report.bios, "1.44.0");
        assert!(report.dcim_sysman_present);
        assert!(!report.dcim_bios_enumeration_present);
        assert!(report.awcc_wmi_present);
        assert_eq!(
            report.awcc_thermal_methods,
            ["Thermal_Control", "Thermal_Information", "BIOSOCControl"]
        );
        assert!(report.acpi_thermal_zone_present);
        assert_eq!(report.dell_services.len(), 2);
        assert!(report.dcim_bios_attrs.is_empty());
    }

    #[test]
    fn absent_interfaces_are_not_claimed_as_runtime_write_support() {
        let report = TccProbeReport::parse(SAMPLE_NO_TCC);
        assert!(!report.runtime_write_interface_verified());
        assert!(!report.bios_tcc_attribute_found());
        assert_eq!(report.requires_reboot(), None);
        let conclusion = report.conclusion();
        assert!(conclusion.contains("未发现可读写的运行时 TCC 接口"));
        assert!(conclusion.contains("Windows 电源"));
        assert!(!conclusion.contains("已确认可运行时写入"));
    }

    #[test]
    fn bios_attribute_is_reported_as_reboot_level_not_runtime_control() {
        let sample = format!(
            "{SAMPLE_NO_TCC}dcim_bios_enumeration_present=true\ndcim_bios_attrs=TccOffset=0; ThermalMode=Balanced\ndcim_bios_tcc_possible=TccOffset:0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15\n"
        );
        let report = TccProbeReport::parse(&sample);
        assert!(report.bios_tcc_attribute_found());
        assert_eq!(report.tcc_bios_attributes(), ["TccOffset=0"]);
        assert!(!report.runtime_write_interface_verified());
        assert_eq!(report.requires_reboot(), Some(true));
        let conclusion = report.conclusion();
        assert!(conclusion.contains("TccOffset=0"));
        assert!(conclusion.contains("重启"));
        assert!(!conclusion.contains("动态"));
    }

    #[test]
    fn json_output_is_well_formed_and_escapes_values() {
        let mut report = TccProbeReport::parse(SAMPLE_NO_TCC);
        report.installed_tools = vec!["Dell \"Command\" | Monitor".into()];
        let json = report.to_json();
        assert!(json.starts_with("{\"cpu\":"));
        assert!(json.contains("\"runtime_write_verified\":false"));
        assert!(json.contains("\"requires_reboot\":null"));
        assert!(json.contains("Dell \\\"Command\\\" | Monitor"));
        assert!(json.ends_with('}'));
    }

    #[test]
    fn embedded_probe_script_is_read_only() {
        for forbidden in [
            "Invoke-CimMethod",
            "Set-CimInstance",
            "Set-ItemProperty",
            "New-Item",
            "Remove-Item",
            "Restart-Computer",
            "Stop-Computer",
            "MSR",
        ] {
            assert!(
                !PROBE_SCRIPT.contains(forbidden),
                "probe script must not contain {forbidden}"
            );
        }
        assert!(PROBE_SCRIPT.contains("Get-CimClass"));
        assert!(PROBE_SCRIPT.contains("Get-CimInstance"));
    }
}
