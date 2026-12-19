//! Real Windows backend: Dell AWCC WMI (via the managed bridge that works on
//! G-series ACPI providers), Windows power processor settings, CPU/battery
//! telemetry, foreground process detection and optional nvidia-smi.

use super::awcc_bridge::AwccBridge;
use super::nvml::Nvml;
use super::Backend;
use crate::domain::*;
use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::process::Command as ProcessCommand;
use std::time::{Duration, Instant};
use windows::core::{w, GUID, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WIN32_ERROR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const SUB_PROCESSOR: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
const PERFBOOSTMODE: GUID = GUID::from_u128(0xbe337238_0d82_4146_a960_4f3749d470c7);
const PERFEPP: GUID = GUID::from_u128(0x36687f9e_e3a5_4dbf_b1dc_15eb381c6863);
const PROCTHROTTLEMAX: GUID = GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ec);

/// The first ACPI WMI reads can transiently lose to Dell/AWCC components while
/// they initialize or release the provider. Only classify read/startup
/// failures; write commands must never be retried automatically.
fn transient_awcc_probe_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    [
        "access denied",
        "access is denied",
        "拒绝访问",
        "0x80041003",
        "0x80070005",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// A denied method call can leave the managed WMI object or its PowerShell
/// bridge in a bad state. Startup recovery therefore recreates the whole
/// bridge, and also retries a bridge that exited during initialization.
fn transient_awcc_startup_error(error: &str) -> bool {
    if transient_awcc_probe_error(error) {
        return true;
    }
    let lower = error.to_ascii_lowercase();
    [
        "awcc wmi 桥接进程已退出",
        "awcc wmi 桥接初始化失败",
        "读取 awcc 桥接失败",
        "写入 awcc 桥接失败",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn retry_awcc_startup<T>(
    mut connect: impl FnMut() -> Result<T, String>,
    mut sleep: impl FnMut(Duration),
) -> Result<T, String> {
    const RETRY_DELAYS: [Duration; 5] = [
        Duration::from_millis(300),
        Duration::from_millis(700),
        Duration::from_secs(1),
        Duration::from_secs(2),
        Duration::from_secs(3),
    ];
    let mut retries = 0;
    loop {
        match connect() {
            Ok(value) => return Ok(value),
            Err(error) if retries < RETRY_DELAYS.len() && transient_awcc_startup_error(&error) => {
                sleep(RETRY_DELAYS[retries]);
                retries += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod awcc_probe_tests {
    use super::{retry_awcc_startup, transient_awcc_probe_error, transient_awcc_startup_error};
    use std::time::Duration;

    #[test]
    fn only_access_denied_probe_errors_are_retryable() {
        assert!(transient_awcc_probe_error(
            "Thermal_Information(0x00000002) 调用失败：invoke: Access denied"
        ));
        assert!(transient_awcc_probe_error(
            "WBEM_E_ACCESS_DENIED 0x80041003"
        ));
        assert!(transient_awcc_probe_error("调用失败：拒绝访问"));
        assert!(!transient_awcc_probe_error("AWCC 资源枚举不完整"));
        assert!(!transient_awcc_probe_error("AWCC WMI 桥接进程已退出"));
    }

    #[test]
    fn dead_or_unreadable_startup_bridge_is_retryable() {
        assert!(transient_awcc_startup_error("AWCC WMI 桥接进程已退出"));
        assert!(transient_awcc_startup_error(
            "读取 AWCC 桥接失败：broken pipe"
        ));
        assert!(!transient_awcc_startup_error("AWCC 资源枚举不完整"));
        assert!(!transient_awcc_startup_error("AWCC 返回了异常的能力描述"));
    }

    #[test]
    fn startup_retry_rebuilds_until_the_successful_connection() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        let value = retry_awcc_startup(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err("invoke: Access denied".into())
                } else {
                    Ok(0x0400_0202)
                }
            },
            |delay| delays.push(delay),
        )
        .expect("third connection succeeds");
        assert_eq!(value, 0x0400_0202);
        assert_eq!(attempts, 3);
        assert_eq!(
            delays,
            [Duration::from_millis(300), Duration::from_millis(700)]
        );
    }

    #[test]
    fn startup_retry_recreates_a_dead_bridge() {
        let mut attempts = 0;
        retry_awcc_startup(
            || {
                attempts += 1;
                if attempts < 2 {
                    Err("AWCC WMI 桥接进程已退出".into())
                } else {
                    Ok(())
                }
            },
            |_| {},
        )
        .expect("a fresh bridge succeeds");
        assert_eq!(attempts, 2);
    }

    #[test]
    fn startup_does_not_retry_unrelated_errors() {
        let mut attempts = 0;
        let error = retry_awcc_startup(
            || -> Result<(), String> {
                attempts += 1;
                Err("AWCC 资源枚举不完整".into())
            },
            |_| panic!("unrelated errors must not sleep"),
        )
        .expect_err("original error is preserved");
        assert_eq!(attempts, 1);
        assert_eq!(error, "AWCC 资源枚举不完整");
    }
}

struct WmiAwcc {
    bridge: AwccBridge,
    fan_ids: Vec<u32>,
    sensor_ids: Vec<u32>,
    fan_sensor_map: Vec<(u8, Vec<u32>)>,
}

impl WmiAwcc {
    fn read_startup_info(&mut self) -> Result<u32, String> {
        self.call_raw("Thermal_Information", 0x02)
    }

    fn connect_once() -> Result<Self, String> {
        let bridge = AwccBridge::connect()?;
        let mut this = Self {
            bridge,
            fan_ids: Vec::new(),
            sensor_ids: Vec::new(),
            fan_sensor_map: Vec::new(),
        };
        let info = this.read_startup_info()?;
        let fan_count = (info & 0xFF) as usize;
        let sensor_count = ((info >> 8) & 0xFF) as usize;
        let unknown_count = ((info >> 16) & 0xFF) as usize;
        let profile_count = ((info >> 24) & 0xFF) as usize;
        if fan_count == 0 || fan_count > 16 || sensor_count > 32 || profile_count > 24 {
            return Err(format!("AWCC 返回了异常的能力描述 0x{info:08X}"));
        }
        let total = fan_count + sensor_count + unknown_count + profile_count;
        let mut ids = Vec::new();
        for idx in 0..total {
            let val = this.call_raw("Thermal_Information", 0x03 | ((idx as u32) << 8))?;
            if val == 0xFFFF_FFFF || val == 0xFFFF_FFFE {
                break;
            }
            ids.push(val);
        }
        if ids.len() < fan_count + sensor_count {
            return Err(format!(
                "AWCC 资源枚举不完整：期望至少 {} 项，仅得到 {} 项",
                fan_count + sensor_count,
                ids.len()
            ));
        }
        this.fan_ids = ids[..fan_count].to_vec();
        this.sensor_ids = ids[fan_count..fan_count + sensor_count].to_vec();
        for fan in &this.fan_ids {
            if !(49..=99).contains(fan) {
                return Err(format!("AWCC 返回异常风扇 ID：{fan}"));
            }
        }
        for fan_id in this.fan_ids.clone() {
            let mut linked = Vec::new();
            if let Ok(count) = this.call_raw("GetFanSensors", 0x01 | ((fan_id as u32) << 8)) {
                if count <= 16 {
                    for i in 0..count {
                        if let Ok(sid) = this
                            .call_raw("GetFanSensors", 0x02 | ((fan_id as u32) << 8) | (i << 16))
                        {
                            if this.sensor_ids.contains(&sid) && !linked.contains(&sid) {
                                linked.push(sid);
                            }
                        }
                    }
                }
            }
            this.fan_sensor_map.push((fan_id as u8, linked));
        }
        Ok(this)
    }

    fn connect() -> Result<Self, String> {
        retry_awcc_startup(Self::connect_once, std::thread::sleep)
    }

    fn call_raw(&mut self, method: &str, arg2: u32) -> Result<u32, String> {
        self.bridge.call(method, arg2)
    }
    fn info(&mut self, arg: u32) -> Result<u32, String> {
        self.call_raw("Thermal_Information", arg)
    }

    fn read(&mut self) -> Result<ThermalReading, String> {
        let mut out = ThermalReading::default();
        out.profile_id = self.info(0x0B)?;
        for fan in self.fan_ids.clone() {
            let id = fan as u8;
            let rpm = self
                .info(0x05 | (fan << 8))
                .ok()
                .filter(|v| *v != 0xFFFF_FFFF && *v != 0xFFFF_FFFE);
            let boost = self
                .info(0x0C | (fan << 8))
                .ok()
                .filter(|v| *v <= 100)
                .map(|v| v);
            out.fans.push(FanReading {
                id,
                rpm,
                boost_percent: boost,
            });
        }
        for sensor in self.sensor_ids.clone() {
            let temp = self
                .info(0x04 | (sensor << 8))
                .ok()
                .filter(|v| *v != 0xFFFF_FFFF && *v != 0xFFFF_FFFE && *v < 200)
                .map(|v| v as f32);
            out.sensors.push(SensorReading {
                id: sensor,
                celsius: temp,
            });
        }
        Ok(out)
    }

    fn probe(&mut self) -> Result<DeviceCapabilities, String> {
        let info = self.info(0x02)?;
        let fan_count = (info & 0xFF) as usize;
        let sensor_count = ((info >> 8) & 0xFF) as usize;
        let unknown_count = ((info >> 16) & 0xFF) as usize;
        let profile_count = ((info >> 24) & 0xFF) as usize;
        let total = fan_count + sensor_count + unknown_count + profile_count;
        let mut ids = Vec::new();
        for idx in 0..total {
            let v = self.info(0x03 | ((idx as u32) << 8))?;
            if v == 0xFFFF_FFFF || v == 0xFFFF_FFFE {
                break;
            }
            ids.push(v);
        }
        let mut profiles: Vec<ProfileInfo> = ids
            .iter()
            .skip(fan_count + sensor_count + unknown_count)
            .map(|id| ProfileInfo::from_id(*id))
            .collect();
        // G-Mode is not always listed by Thermal_Information but is valid on
        // G-Series firmware. Never issue a write while probing: detect the
        // series/model from the SMBIOS strings exposed in the registry.
        let product = reg_bios_string(w!("SystemProductName")).unwrap_or_default();
        let family = reg_bios_string(w!("SystemFamily")).unwrap_or_default();
        // SMBIOS families vary between "GSeries", "G Series" and "G-Series".
        let family_key: String = family
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_uppercase();
        let product_key = product.to_ascii_uppercase();
        let is_gseries = product_key.starts_with('G')
            || product_key.contains("DELL G")
            || family_key.starts_with("GSERIES");
        let gmode_profile = if is_gseries {
            if !profiles.iter().any(|p| p.id == G_MODE_PROFILE) {
                profiles.push(ProfileInfo::from_id(G_MODE_PROFILE));
            }
            Some(G_MODE_PROFILE)
        } else {
            None
        };
        // Prefer the vendor-reported balanced id; fall back to USTT balanced.
        let balanced = self
            .info(0x0A)
            .ok()
            .filter(|id| profiles.iter().any(|p| p.id == *id))
            .unwrap_or(BALANCED_PROFILE);
        // Thermal_Information(0x09 | fan << 8) is the firmware's advertised
        // per-fan RPM ceiling. Cache it with the probe: no extra WMI traffic
        // on every telemetry tick. Unsupported or implausible values stay None.
        let mut max_rpms = Vec::new();
        for fan in self.fan_ids.clone() {
            let max_rpm = self
                .info(0x09 | (fan << 8))
                .ok()
                .filter(|v| (2_000..=12_000).contains(v));
            max_rpms.push(max_rpm);
        }
        let fans = self
            .fan_ids
            .iter()
            .enumerate()
            .map(|(i, id)| FanInfo {
                id: *id as u8,
                label: if i == 0 {
                    "CPU 风扇".into()
                } else {
                    format!("GPU / 系统风扇 {}", i)
                },
                sensor_temp_id: self
                    .fan_sensor_map
                    .iter()
                    .find(|(fid, _)| *fid == *id as u8)
                    .and_then(|(_, s)| s.first().copied()),
                max_rpm: max_rpms.get(i).copied().flatten(),
            })
            .collect();
        let sensors = self
            .sensor_ids
            .iter()
            .enumerate()
            .map(|(i, id)| SensorInfo {
                id: *id,
                label: if i == 0 {
                    "CPU 封装温度".into()
                } else {
                    "GPU / 系统温度".into()
                },
            })
            .collect();
        let model = if product.is_empty() {
            std::env::var("GALEDECK_MODEL").unwrap_or_else(|_| "Dell G 系列".into())
        } else {
            product.clone()
        };
        let manufacturer =
            reg_bios_string(w!("SystemManufacturer")).unwrap_or_else(|_| "Dell Inc.".into());
        let bios = reg_bios_string(w!("BIOSVersion")).unwrap_or_default();
        Ok(DeviceCapabilities {
            vendor: manufacturer,
            model,
            bios,
            backend: "Dell AWCC WMI".into(),
            admin: is_elevated(),
            thermal_api: true,
            power_api: true,
            fans,
            sensors,
            profiles,
            balanced_profile: balanced,
            gmode_profile,
            power_read_error: None,
            notes: vec![
                format!("AWCC 实例：{}", self.bridge.instance()),
                format!(
                    "固件关联：{}",
                    self.fan_sensor_map
                        .iter()
                        .map(|(f, s)| format!("风扇{f}→传感器{s:?}"))
                        .collect::<Vec<_>>()
                        .join("，")
                ),
            ],
        })
    }
}

fn check(err: WIN32_ERROR, what: &str) -> Result<(), String> {
    if err.0 == 0 {
        Ok(())
    } else {
        Err(format!("{what} 失败（Win32 错误 {}）", err.0))
    }
}

/// Read a REG_SZ value below HKLM\\HARDWARE\\DESCRIPTION\\System\\BIOS.
fn reg_bios_string(name: windows::core::PCWSTR) -> Result<String, String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    unsafe {
        let mut buf = [0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        let err = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\BIOS"),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut bytes),
        );
        if err.0 != 0 {
            return Err(format!("RegGetValueW 失败（{}）", err.0));
        }
        let len = (bytes as usize / 2).saturating_sub(1).min(buf.len());
        Ok(String::from_utf16_lossy(&buf[..len])
            .trim_matches('\0')
            .to_string())
    }
}

fn active_scheme() -> Result<GUID, String> {
    unsafe {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        let err = PowerGetActiveScheme(None, &mut ptr);
        check(err, "PowerGetActiveScheme")?;
        if ptr.is_null() {
            return Err("当前电源方案为空".into());
        }
        let scheme = *ptr;
        CoTaskMemFree(Some(ptr as *const c_void));
        Ok(scheme)
    }
}

fn read_power() -> Result<PowerSettings, String> {
    let scheme = active_scheme()?;
    unsafe {
        let mut boost_ac = 0u32;
        let mut boost_dc = 0u32;
        let mut epp_ac = 0u32;
        let mut epp_dc = 0u32;
        let mut max_ac = 0u32;
        let mut max_dc = 0u32;
        check(
            PowerReadACValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PERFBOOSTMODE),
                &mut boost_ac,
            ),
            "读取 AC 睿频策略",
        )?;
        check(
            WIN32_ERROR(PowerReadDCValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PERFBOOSTMODE),
                &mut boost_dc,
            )),
            "读取电池睿频策略",
        )?;
        check(
            PowerReadACValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PERFEPP),
                &mut epp_ac,
            ),
            "读取 AC 能效偏好",
        )?;
        check(
            WIN32_ERROR(PowerReadDCValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PERFEPP),
                &mut epp_dc,
            )),
            "读取电池能效偏好",
        )?;
        check(
            PowerReadACValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PROCTHROTTLEMAX),
                &mut max_ac,
            ),
            "读取 AC 最大频率",
        )?;
        check(
            WIN32_ERROR(PowerReadDCValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_PROCESSOR),
                Some(&PROCTHROTTLEMAX),
                &mut max_dc,
            )),
            "读取电池最大频率",
        )?;
        Ok(PowerSettings {
            boost_ac,
            boost_dc,
            epp_ac,
            epp_dc,
            max_ac,
            max_dc,
        })
    }
}

fn write_power(s: &PowerSettings) -> Result<(), String> {
    let s = s.clone().clamped();
    let scheme = active_scheme()?;
    unsafe {
        check(
            PowerWriteACValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PERFBOOSTMODE),
                s.boost_ac,
            ),
            "写入 AC 睿频策略",
        )?;
        check(
            WIN32_ERROR(PowerWriteDCValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PERFBOOSTMODE),
                s.boost_dc,
            )),
            "写入电池睿频策略",
        )?;
        check(
            PowerWriteACValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PERFEPP),
                s.epp_ac,
            ),
            "写入 AC 能效偏好",
        )?;
        check(
            WIN32_ERROR(PowerWriteDCValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PERFEPP),
                s.epp_dc,
            )),
            "写入电池能效偏好",
        )?;
        check(
            PowerWriteACValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PROCTHROTTLEMAX),
                s.max_ac,
            ),
            "写入 AC 最大频率",
        )?;
        check(
            WIN32_ERROR(PowerWriteDCValueIndex(
                None,
                &scheme,
                Some(&SUB_PROCESSOR),
                Some(&PROCTHROTTLEMAX),
                s.max_dc,
            )),
            "写入电池最大频率",
        )?;
        // Refresh the active scheme so changes take effect immediately.
        check(
            PowerSetActiveScheme(None, Some(&scheme)),
            "刷新当前电源方案",
        )?;
    }
    Ok(())
}

fn is_elevated() -> bool {
    unsafe {
        use windows::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(token);
        ok.is_ok() && elevation.TokenIsElevated != 0
    }
}

fn filetime_u64(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

fn foreground_exe() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        if ok.is_err() {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/']).next().map(|s| s.to_string())
    }
}

fn parse_opt_f32(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok()
}
fn parse_opt_u32(s: &str) -> Option<u32> {
    s.trim().parse::<f32>().ok().map(|v| v.round() as u32)
}

fn poll_nvidia_smi() -> Option<GpuStats> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = ProcessCommand::new("nvidia-smi.exe")
        .args([
            "--query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw,power.limit,clocks.current.graphics,clocks.current.memory,pstate",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?;
    let cols: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
    if cols.len() < 10 {
        return None;
    }
    Some(GpuStats {
        temp_c: parse_opt_f32(cols[1]),
        util_pct: parse_opt_f32(cols[2]),
        mem_used_mb: parse_opt_u32(cols[3]),
        mem_total_mb: parse_opt_u32(cols[4]),
        power_w: parse_opt_f32(cols[5]),
        power_limit_w: parse_opt_f32(cols[6]),
        gfx_clock_mhz: parse_opt_u32(cols[7]),
        mem_clock_mhz: parse_opt_u32(cols[8]),
        pstate: if cols[9].is_empty() || cols[9].contains("N/A") {
            None
        } else {
            Some(cols[9].to_string())
        },
    })
}

fn fallback_caps(error: &str) -> DeviceCapabilities {
    let product = reg_bios_string(w!("SystemProductName")).unwrap_or_default();
    let model = if product.is_empty() {
        std::env::var("GALEDECK_MODEL").unwrap_or_else(|_| "Dell G 系列".into())
    } else {
        product
    };
    let manufacturer =
        reg_bios_string(w!("SystemManufacturer")).unwrap_or_else(|_| "Dell Inc.".into());
    let bios = reg_bios_string(w!("BIOSVersion")).unwrap_or_default();
    DeviceCapabilities {
        vendor: manufacturer,
        model,
        bios,
        backend: "Windows 原生（固件热控不可用）".into(),
        admin: is_elevated(),
        thermal_api: false,
        power_api: true,
        fans: Vec::new(),
        sensors: Vec::new(),
        profiles: Vec::new(),
        balanced_profile: BALANCED_PROFILE,
        gmode_profile: None,
        power_read_error: None,
        notes: vec![
            format!("固件热控接口不可用：{error}"),
            "风扇与热策略控制已禁用；Windows 电源与 GPU 调校仍可使用".into(),
        ],
    }
}

pub struct RealBackend {
    awcc: Result<WmiAwcc, String>,
    caps_model: String,
    last_cpu: Option<(u64, u64, u64)>,
    last_gpu: Option<GpuStats>,
    last_gpu_poll: Option<Instant>,
    gpu_available: bool,
    power_cache: Result<PowerSettings, String>,
    nvml: Result<Nvml, String>,
}

// SAFETY: see `unsafe impl Send for WmiAwcc` above; all fields are plain data
// owned by the single agent thread.
unsafe impl Send for RealBackend {}

impl RealBackend {
    fn new_with_awcc(awcc: Result<WmiAwcc, String>) -> Self {
        let model = std::env::var("GALEDECK_MODEL").unwrap_or_else(|_| "Dell G 系列".into());
        Self {
            awcc,
            caps_model: model,
            last_cpu: None,
            last_gpu: None,
            last_gpu_poll: None,
            gpu_available: true,
            power_cache: read_power(),
            nvml: Nvml::open(),
        }
    }

    pub fn new() -> Result<Self, String> {
        // A missing or denied Dell ACPI-WMI thermal interface must not make the
        // whole application unusable: Windows power and NVIDIA tuning remain
        // independent capabilities and are still available in degraded mode.
        Ok(Self::new_with_awcc(WmiAwcc::connect()))
    }

    fn awcc_mut(&mut self) -> Result<&mut WmiAwcc, String> {
        match &mut self.awcc {
            Ok(awcc) => Ok(awcc),
            Err(error) => Err(format!("固件热控接口不可用：{error}")),
        }
    }
}

impl Backend for RealBackend {
    fn probe(&mut self) -> Result<DeviceCapabilities, String> {
        let result = match &mut self.awcc {
            Ok(awcc) => awcc.probe(),
            Err(error) => Err(error.clone()),
        };
        let mut caps = match result {
            Ok(caps) => caps,
            Err(error) => {
                if self.awcc.is_ok() {
                    self.awcc = Err(error.clone());
                }
                fallback_caps(&error)
            }
        };
        caps.model = self.caps_model.clone();
        caps.power_read_error = self.power_cache.as_ref().err().cloned();
        caps.power_api = self.power_cache.is_ok();
        Ok(caps)
    }

    fn read_thermal(&mut self) -> Result<ThermalReading, String> {
        self.awcc_mut()?.read()
    }

    fn set_profile(&mut self, profile_id: u32) -> Result<(), String> {
        let arg = 0x01 | (profile_id << 8);
        let ret = self.awcc_mut()?.call_raw("Thermal_Control", arg)?;
        if ret == 0 {
            Ok(())
        } else {
            Err(format!(
                "Thermal_Control(profile=0x{profile_id:02X}) 返回 0x{ret:08X}"
            ))
        }
    }

    fn set_fan_percent(&mut self, fan_id: u8, percent: u8) -> Result<(), String> {
        if !(49..=99).contains(&fan_id) {
            return Err(format!("拒绝写入非法风扇 ID {fan_id}"));
        }
        let percent = percent.min(100) as u32;
        let arg = 0x02 | ((fan_id as u32) << 8) | (percent << 16);
        let ret = self.awcc_mut()?.call_raw("Thermal_Control", arg)?;
        if ret == 0 {
            Ok(())
        } else {
            Err(format!(
                "Thermal_Control(fan={fan_id}, {percent}%) 返回 0x{ret:08X}"
            ))
        }
    }

    fn read_power(&mut self) -> Result<PowerSettings, String> {
        self.power_cache = read_power();
        self.power_cache.clone()
    }

    fn write_power(&mut self, settings: &PowerSettings) -> Result<(), String> {
        write_power(settings)?;
        self.power_cache = Ok(settings.clone().clamped());
        Ok(())
    }

    fn read_gpu_offsets(&mut self) -> Result<GpuOffsets, String> {
        match &self.nvml {
            Ok(nvml) => nvml.read(),
            Err(error) => Err(error.clone()),
        }
    }

    fn write_gpu_offsets(&mut self, offsets: GpuOffsets) -> Result<(), String> {
        match &self.nvml {
            Ok(nvml) => {
                nvml.write(offsets)?;
                Ok(())
            }
            Err(error) => Err(error.clone()),
        }
    }

    fn sample_system(&mut self) -> SystemSample {
        let mut out = SystemSample::default();
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let now = (
                    filetime_u64(&idle),
                    filetime_u64(&kernel),
                    filetime_u64(&user),
                );
                if let Some((pi, pk, pu)) = self.last_cpu {
                    let di = now.0.saturating_sub(pi);
                    let dk = now.1.saturating_sub(pk) + now.2.saturating_sub(pu);
                    if dk > 0 {
                        out.cpu_usage_pct =
                            ((dk.saturating_sub(di)) as f32 / dk as f32 * 100.0).clamp(0.0, 100.0);
                    }
                }
                self.last_cpu = Some(now);
            }
            let mut status = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut status).is_ok() {
                out.on_ac = match status.ACLineStatus {
                    1 => true,
                    0 => false,
                    _ => true,
                };
                out.battery_pct = if status.BatteryLifePercent <= 100 {
                    Some(status.BatteryLifePercent as f32)
                } else {
                    None
                };
            }
        }
        out.foreground_exe = foreground_exe();
        if self.gpu_available {
            let due = self
                .last_gpu_poll
                .map(|t| t.elapsed().as_millis() >= 2400)
                .unwrap_or(true);
            if due {
                self.last_gpu_poll = Some(Instant::now());
                match poll_nvidia_smi() {
                    Some(gpu) => self.last_gpu = Some(gpu),
                    None => {
                        self.gpu_available = false;
                        self.last_gpu = None;
                    }
                }
            }
        }
        out.gpu = self.last_gpu.clone();
        out
    }
}

#[cfg(test)]
mod degraded_backend_tests {
    use super::*;

    #[test]
    fn missing_awcc_starts_degraded_instead_of_failing_backend() {
        let mut backend = RealBackend::new_with_awcc(Err("invoke: Access denied".into()));
        let caps = backend.probe().expect("degraded probe must still succeed");
        assert!(!caps.thermal_api);
        assert!(caps.fans.is_empty());
        assert!(caps.sensors.is_empty());
        assert!(caps.profiles.is_empty());
        assert!(caps.backend.contains("固件热控不可用"));
        assert!(caps.notes.iter().any(|n| n.contains("Access denied")));

        let thermal_err = backend.read_thermal().unwrap_err();
        assert!(thermal_err.contains("固件热控接口不可用"));
        let profile_err = backend.set_profile(BALANCED_PROFILE).unwrap_err();
        assert!(profile_err.contains("固件热控接口不可用"));
        let fan_err = backend.set_fan_percent(50, 60).unwrap_err();
        assert!(fan_err.contains("固件热控接口不可用"));
    }

    #[test]
    fn degraded_mode_keeps_independent_windows_capabilities_alive() {
        let mut backend = RealBackend::new_with_awcc(Err("AWCC WMI 桥接进程已退出".into()));
        let caps = backend.probe().expect("degraded probe must still succeed");
        // Power and GPU paths must remain callable without the Dell thermal interface.
        assert_eq!(caps.power_api, backend.power_cache.is_ok());
        assert_eq!(backend.read_power().is_ok(), backend.power_cache.is_ok());
        let _ = backend.read_gpu_offsets();
        let _ = backend.sample_system();
    }
}
