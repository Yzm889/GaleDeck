//! Deterministic, self-contained simulator used by tests and `--simulate`.
//! It models two fans/sensors and an RTX-class GPU so the GUI can be evaluated
//! on any machine without touching vendor firmware.

use super::Backend;
use crate::domain::*;

pub struct MockBackend {
    pub tick: u64,
    profile: u32,
    overrides: Vec<(u8, u8)>,
    rpm: Vec<f32>,
    cpu_temp: f32,
    gpu_temp: f32,
    power: PowerSettings,
    gpu_offsets: GpuOffsets,
    pub on_ac: bool,
    pub foreground_game: Option<String>,
    /// Simulates a machine where the Dell ACPI-WMI thermal interface is missing
    /// or denied: thermal/fan control is unavailable while power and GPU
    /// tuning remain functional.
    pub thermal_available: bool,
}

impl MockBackend {
    pub fn new() -> Self {
        Self {
            tick: 0,
            profile: BALANCED_PROFILE,
            overrides: Vec::new(),
            rpm: vec![1550.0, 1480.0],
            cpu_temp: 54.0,
            gpu_temp: 48.0,
            power: ScenarioId::Balanced.power().unwrap_or_default(),
            gpu_offsets: GpuOffsets::default(),
            on_ac: true,
            foreground_game: None,
            thermal_available: true,
        }
    }

    pub fn degraded() -> Self {
        let mut backend = Self::new();
        backend.thermal_available = false;
        backend
    }

    fn thermal_unavailable(&self) -> Result<(), String> {
        if self.thermal_available {
            Ok(())
        } else {
            Err("固件热控接口不可用：模拟缺少 AWCC WMI 接口".into())
        }
    }

    fn caps(&self) -> DeviceCapabilities {
        let (fans, sensors, profiles) = if self.thermal_available {
            (
                vec![
                    FanInfo {
                        id: 50,
                        label: "CPU 风扇".into(),
                        sensor_temp_id: Some(257),
                        max_rpm: Some(4800),
                    },
                    FanInfo {
                        id: 51,
                        label: "GPU 风扇".into(),
                        sensor_temp_id: Some(262),
                        max_rpm: Some(4800),
                    },
                ],
                vec![
                    SensorInfo {
                        id: 257,
                        label: "CPU 封装".into(),
                    },
                    SensorInfo {
                        id: 262,
                        label: "GPU 核心".into(),
                    },
                ],
                [0xA0u32, 0xA1, 0xA5, 0xA3, 0xAB]
                    .into_iter()
                    .map(ProfileInfo::from_id)
                    .collect(),
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        DeviceCapabilities {
            vendor: "Dell Inc.".into(),
            model: "G15 5520".into(),
            bios: "1.44.0".into(),
            backend: if self.thermal_available {
                "GaleDeck 模拟引擎".into()
            } else {
                "GaleDeck 模拟引擎（固件热控不可用）".into()
            },
            admin: true,
            thermal_api: self.thermal_available,
            power_api: true,
            fans,
            sensors,
            profiles,
            balanced_profile: BALANCED_PROFILE,
            gmode_profile: self.thermal_available.then_some(G_MODE_PROFILE),
            power_read_error: None,
            notes: if self.thermal_available {
                vec!["模拟后端：不会读写真实硬件，用于演示与测试。".into()]
            } else {
                vec![
                    "固件热控接口不可用：模拟缺少 AWCC WMI 接口".into(),
                    "风扇与热策略控制已禁用；Windows 电源与 GPU 调校仍可使用".into(),
                ]
            },
        }
    }
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for MockBackend {
    fn probe(&mut self) -> Result<DeviceCapabilities, String> {
        Ok(self.caps())
    }

    fn read_thermal(&mut self) -> Result<ThermalReading, String> {
        self.thermal_unavailable()?;
        let caps = self.caps();
        Ok(ThermalReading {
            profile_id: self.profile,
            fans: caps
                .fans
                .iter()
                .enumerate()
                .map(|(i, f)| FanReading {
                    id: f.id,
                    rpm: Some(self.rpm[i].round() as u32),
                    boost_percent: Some(
                        self.overrides
                            .iter()
                            .find(|(id, _)| *id == f.id)
                            .map(|(_, d)| *d as u32)
                            .unwrap_or(0),
                    ),
                })
                .collect(),
            sensors: vec![
                SensorReading {
                    id: 257,
                    celsius: Some(self.cpu_temp),
                },
                SensorReading {
                    id: 262,
                    celsius: Some(self.gpu_temp),
                },
            ],
        })
    }

    fn set_profile(&mut self, profile_id: u32) -> Result<(), String> {
        self.thermal_unavailable()?;
        self.profile = profile_id;
        if profile_id != CUSTOM_PROFILE {
            self.overrides.clear();
        }
        Ok(())
    }

    fn set_fan_percent(&mut self, fan_id: u8, percent: u8) -> Result<(), String> {
        self.thermal_unavailable()?;
        if self.profile != CUSTOM_PROFILE {
            return Err("模拟器：手动转速仅在 Custom (0x00) 下生效".into());
        }
        let p = percent.clamp(MIN_USER_FAN, 100);
        if let Some(slot) = self.overrides.iter_mut().find(|(id, _)| *id == fan_id) {
            slot.1 = p;
        } else {
            self.overrides.push((fan_id, p));
        }
        Ok(())
    }

    fn read_power(&mut self) -> Result<PowerSettings, String> {
        Ok(self.power.clone())
    }

    fn write_power(&mut self, settings: &PowerSettings) -> Result<(), String> {
        self.power = settings.clone().clamped();
        Ok(())
    }

    fn sample_system(&mut self) -> SystemSample {
        // Advance the simulation at the telemetry cadence.
        self.tick += 1;
        let t = self.tick as f32;
        let perf = match self.profile {
            G_MODE_PROFILE => 1.0,
            0xA1 | 0x98 | 0xA4 => 0.65,
            0xA3 | 0x96 => -0.55,
            0xA5 => -0.8,
            _ => 0.0,
        };
        let wave = (t * 0.33).sin() * 0.5 + (t * 0.91 + 1.3).sin() * 0.23;
        let load = (0.33 + perf * 0.28 + wave * 0.16 + (t * 0.13).sin() * 0.08).clamp(0.08, 0.96);
        let gpu_load = (0.42 + perf * 0.37 + (t * 0.27 + 0.8).sin() * 0.18).clamp(0.05, 0.99);

        let firmware_duty = |temp: f32, delta: f32| -> f32 {
            let base = ((temp - 35.0) * 1.45 + delta).clamp(22.0, 100.0);
            base
        };
        let (d0, d1) = if self.profile == CUSTOM_PROFILE && !self.overrides.is_empty() {
            (
                self.overrides
                    .iter()
                    .find(|(id, _)| *id == 50)
                    .map(|(_, d)| *d as f32)
                    .unwrap_or(38.0),
                self.overrides
                    .iter()
                    .find(|(id, _)| *id == 51)
                    .map(|(_, d)| *d as f32)
                    .unwrap_or(38.0),
            )
        } else {
            let delta = perf * 16.0;
            (
                firmware_duty(self.cpu_temp, delta),
                firmware_duty(self.gpu_temp, delta),
            )
        };

        // First-order fan inertia + tiny mechanical jitter.
        let jitter = ((t * 1.77).sin() * 16.0) + ((t * 0.47).cos() * 10.0);
        self.rpm[0] += ((650.0 + d0 / 100.0 * 4150.0 + jitter) - self.rpm[0]) * 0.42;
        self.rpm[1] += ((620.0 + d1 / 100.0 * 4180.0 - jitter) - self.rpm[1]) * 0.38;

        // Thermal model: workload heats, airflow cools.
        let airflow0 = (self.rpm[0] - 1300.0) / 3100.0;
        let airflow1 = (self.rpm[1] - 1300.0) / 3100.0;
        let policy_heat = match self.profile {
            G_MODE_PROFILE => 8.5,
            0xA1 | 0xA4 | 0x98 => 4.0,
            0xA3 | 0x96 => -4.0,
            0xA5 => -7.0,
            _ => 0.0,
        };
        let target_cpu = (54.0 + policy_heat + perf * 7.0 + (load - 0.33) * 38.0
            - airflow0 * 9.5
            - airflow1 * 1.8
            + (t * 0.19).sin() * 1.6)
            .clamp(38.0, 98.0);
        let target_gpu = (47.0 + policy_heat * 0.8 + perf * 6.0 + (gpu_load - 0.42) * 34.0
            - airflow1 * 9.0
            - airflow0 * 1.4
            + (t * 0.23 + 0.6).sin() * 1.4)
            .clamp(36.0, 95.0);
        self.cpu_temp += (target_cpu - self.cpu_temp) * 0.16;
        self.gpu_temp += (target_gpu - self.gpu_temp) * 0.13;

        let gpu_power = 38.0 + gpu_load * 78.0 + if self.on_ac { 0.0 } else { -8.0 };
        let gpu = GpuStats {
            temp_c: Some(self.gpu_temp),
            util_pct: Some(gpu_load * 100.0),
            mem_used_mb: Some((1250.0 + gpu_load * 2950.0) as u32),
            mem_total_mb: Some(6144),
            power_w: Some(gpu_power),
            power_limit_w: Some(130.0),
            gfx_clock_mhz: Some(
                (980.0 + gpu_load * 880.0 + self.gpu_offsets.core_mhz as f32) as u32,
            ),
            mem_clock_mhz: Some((6001 + self.gpu_offsets.mem_mhz / 2) as u32),
            pstate: Some(if gpu_load > 0.25 {
                "P0".into()
            } else {
                "P8".into()
            }),
        };
        SystemSample {
            cpu_usage_pct: load * 100.0,
            gpu: Some(gpu),
            on_ac: self.on_ac,
            battery_pct: Some(if self.on_ac { 100.0 } else { 72.0 }),
            foreground_exe: self
                .foreground_game
                .clone()
                .or_else(|| Some("galedeck.exe".into())),
        }
    }

    fn read_gpu_offsets(&mut self) -> Result<GpuOffsets, String> {
        Ok(self.gpu_offsets)
    }

    fn write_gpu_offsets(&mut self, offsets: GpuOffsets) -> Result<(), String> {
        if !(GPU_CORE_MIN_MHZ..=GPU_CORE_MAX_MHZ).contains(&offsets.core_mhz)
            || !(GPU_MEM_MIN_MHZ..=GPU_MEM_MAX_MHZ).contains(&offsets.mem_mhz)
        {
            return Err("模拟器：GPU 偏移超出驱动允许范围".into());
        }
        self.gpu_offsets = offsets;
        Ok(())
    }
}
