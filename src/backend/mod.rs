//! Hardware abstraction. The rest of GaleDeck never touches vendor WMI directly.

use crate::domain::*;

mod mock;
pub use mock::MockBackend;

#[cfg(windows)]
mod awcc_bridge;
#[cfg(windows)]
mod nvml;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::RealBackend;

/// A backend is owned by a single worker thread and therefore needs no locking.
pub trait Backend: Send {
    fn probe(&mut self) -> Result<DeviceCapabilities, String>;
    fn read_thermal(&mut self) -> Result<ThermalReading, String>;
    fn set_profile(&mut self, profile_id: u32) -> Result<(), String>;
    fn set_fan_percent(&mut self, fan_id: u8, percent: u8) -> Result<(), String>;
    fn read_power(&mut self) -> Result<PowerSettings, String>;
    fn write_power(&mut self, settings: &PowerSettings) -> Result<(), String>;
    fn sample_system(&mut self) -> SystemSample;
    /// Read the current per-device NVIDIA graphics/memory clock offsets.
    fn read_gpu_offsets(&mut self) -> Result<GpuOffsets, String> {
        Err("此后端未提供 GPU 频率调校".into())
    }
    /// Apply offsets through the vendor driver. Implementations verify the
    /// result by reading it back, and undo partial writes on failure.
    fn write_gpu_offsets(&mut self, _offsets: GpuOffsets) -> Result<(), String> {
        Err("此后端未提供 GPU 频率调校".into())
    }
}

/// Write all fan duties as a group. Dell firmware briefly rebalances fans when
/// only one is written, so both fans are refreshed together.
pub fn write_fan_group(
    backend: &mut dyn Backend,
    caps: &DeviceCapabilities,
    targets: &[(u8, u8)],
) -> Result<(), String> {
    let mut last_err = None;
    for fan in &caps.fans {
        if let Some((_, duty)) = targets.iter().find(|(id, _)| *id == fan.id) {
            let duty = (*duty).clamp(MIN_USER_FAN, 100);
            if let Err(e) = backend.set_fan_percent(fan.id, duty) {
                last_err = Some(format!("风扇 {} 写入失败：{e}", fan.id));
            }
        }
    }
    match last_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Resolve which temperature each fan should follow. Uses the firmware's
/// GetFanSensors mapping, falling back to the hottest sensor.
pub fn fan_control_temps(caps: &DeviceCapabilities, thermal: &ThermalReading) -> Vec<(u8, f32)> {
    let hottest = thermal.max_temp();
    caps.fans
        .iter()
        .map(|fan| {
            let t = fan
                .sensor_temp_id
                .and_then(|sid| thermal.sensor(sid))
                .or(hottest)
                .unwrap_or(60.0);
            (fan.id, t)
        })
        .collect()
}

/// Compute safe duty targets for the current reading. Returns `None` when a
/// curve is requested but no plausible temperature exists.
pub fn compute_fan_targets(
    caps: &DeviceCapabilities,
    thermal: &ThermalReading,
    mode: FanMode,
    curve: &[u8],
    manual: &[(u8, u8)],
) -> Option<Vec<(u8, u8)>> {
    if caps.fans.is_empty() {
        return None;
    }
    let max_t = thermal.max_temp();
    let failsafe = max_t.map(|t| t >= FAILSAFE_TEMP_C).unwrap_or(false);
    let mut out = Vec::with_capacity(caps.fans.len());
    let temps = fan_control_temps(caps, thermal);
    for fan in &caps.fans {
        let duty = match mode {
            FanMode::Adaptive => {
                if max_t.is_none() && temps.iter().all(|(_, t)| !t.is_finite()) {
                    return None;
                }
                let t = temps
                    .iter()
                    .find(|(id, _)| *id == fan.id)
                    .map(|(_, t)| *t)
                    .unwrap_or(60.0);
                eval_curve(curve, t)
            }
            FanMode::Manual => manual
                .iter()
                .find(|(id, _)| *id == fan.id)
                .map(|(_, d)| *d)
                .unwrap_or(60)
                .clamp(MIN_USER_FAN, 100),
            FanMode::Extreme => 100,
            FanMode::Firmware => continue,
        };
        out.push((fan.id, if failsafe { 100 } else { duty }));
    }
    Some(out)
}
