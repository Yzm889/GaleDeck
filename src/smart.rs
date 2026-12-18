//! Deterministic adaptive policy used by Smart mode.
//!
//! Fan control combines two signals:
//! * the user's temperature curve is the baseline and the hard lower bound;
//! * smoothed CPU/GPU demand raises fan duty *before* the temperature climbs.
//!
//! Duty rises immediately, falls at a bounded rate, and is never allowed below
//! the temperature curve. Performance promotion has separate load and thermal
//! hysteresis, requires AC, and is only a request: the Agent verifies every
//! hardware write and keeps the normal firmware rollback path.

use crate::domain::SmartStatus;

pub const SMART_LOAD_TAU_S: f32 = 1.5;
pub const SMART_FEEDFORWARD_BASE: f32 = 30.0;
pub const SMART_FEEDFORWARD_GAIN: f32 = 0.60;
pub const SMART_FEEDFORWARD_MAX: f32 = 90.0;
pub const SMART_DECAY_PER_S: f32 = 1.5;
pub const SMART_PERF_ENTER_LOAD: f32 = 70.0;
pub const SMART_PERF_EXIT_LOAD: f32 = 45.0;
pub const SMART_PERF_ENTER_S: f32 = 2.5;
pub const SMART_THERMAL_HOLD_ON_C: f32 = 88.0;
pub const SMART_THERMAL_HOLD_OFF_C: f32 = 82.0;

fn finite_clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        lo
    }
}

/// Maximum of the two available utilisation signals. Either processor can
/// raise cooling demand; averaging would hide a fully loaded GPU behind an
/// idle CPU (and vice versa).
pub fn smart_demand(cpu_pct: f32, gpu_pct: Option<f32>) -> f32 {
    let cpu = finite_clamp(cpu_pct, 0.0, 100.0);
    let gpu = gpu_pct.map(|v| finite_clamp(v, 0.0, 100.0)).unwrap_or(0.0);
    cpu.max(gpu)
}

pub fn smart_feedforward(load_pct: f32) -> u8 {
    (SMART_FEEDFORWARD_BASE + SMART_FEEDFORWARD_GAIN * finite_clamp(load_pct, 0.0, 100.0))
        .clamp(30.0, SMART_FEEDFORWARD_MAX)
        .round() as u8
}

#[derive(Clone, Debug)]
pub struct SmartUpdate {
    pub targets: Vec<(u8, u8)>,
    pub status: SmartStatus,
    /// Set only on the tick which requests a CPU/GPU tier transition.
    pub performance_changed: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct SmartController {
    load: f32,
    duties: Vec<(u8, f32)>,
    performance: bool,
    high_for_s: f32,
    thermal_hold: bool,
}

impl SmartController {
    /// Start a fresh observation window. `base` is the curve evaluated at the
    /// current temperatures; the first feed-forward sample uses `demand`.
    pub fn reset(&mut self, base: &[(u8, u8)], demand: f32) {
        self.load = finite_clamp(demand, 0.0, 100.0);
        self.duties = base.iter().map(|(id, duty)| (*id, *duty as f32)).collect();
        self.performance = false;
        self.high_for_s = 0.0;
        self.thermal_hold = false;
    }

    pub fn performance(&self) -> bool {
        self.performance
    }

    pub fn load(&self) -> f32 {
        self.load
    }

    pub fn update(
        &mut self,
        dt_s: f32,
        demand: f32,
        on_ac: bool,
        max_temp: f32,
        base: &[(u8, u8)],
    ) -> SmartUpdate {
        let dt = finite_clamp(dt_s, 0.0, 5.0);
        let demand = finite_clamp(demand, 0.0, 100.0);
        let alpha = 1.0 - (-dt / SMART_LOAD_TAU_S).exp();
        self.load += (demand - self.load) * alpha;
        self.load = finite_clamp(self.load, 0.0, 100.0);

        // Retreat early, resume only after real cooling headroom returns.
        if max_temp >= SMART_THERMAL_HOLD_ON_C {
            self.thermal_hold = true;
        } else if max_temp <= SMART_THERMAL_HOLD_OFF_C {
            self.thermal_hold = false;
        }

        let before = self.performance;
        if self.performance {
            if !on_ac || self.thermal_hold || self.load < SMART_PERF_EXIT_LOAD {
                self.performance = false;
                self.high_for_s = 0.0;
            }
        } else if on_ac && !self.thermal_hold && self.load >= SMART_PERF_ENTER_LOAD {
            self.high_for_s += dt;
            if self.high_for_s >= SMART_PERF_ENTER_S {
                self.performance = true;
                self.high_for_s = 0.0;
            }
        } else {
            self.high_for_s = 0.0;
        }

        let floor = smart_feedforward(self.load) as f32;
        let mut targets = Vec::with_capacity(base.len());
        for (id, base_duty) in base {
            let desired = (*base_duty as f32).max(floor).clamp(30.0, 100.0);
            let previous = self
                .duties
                .iter()
                .find(|(fan, _)| fan == id)
                .map(|(_, duty)| *duty)
                .unwrap_or(desired);
            // Fast attack is intentional: cooling should lead the heat.
            let next = if desired >= previous {
                desired
            } else {
                (previous - SMART_DECAY_PER_S * dt).max(desired)
            };
            if let Some((_, duty)) = self.duties.iter_mut().find(|(fan, _)| fan == id) {
                *duty = next;
            } else {
                self.duties.push((*id, next));
            }
            targets.push((*id, next.round().clamp(30.0, 100.0) as u8));
        }
        self.duties
            .retain(|(id, _)| targets.iter().any(|(fan, _)| fan == id));

        let reason = if !on_ac {
            "电池供电 · 日常档，风扇按需跟随".to_string()
        } else if self.performance {
            "持续高负载 · CPU / GPU 高性能档".to_string()
        } else if self.thermal_hold {
            "高温回撤 · 保持日常档并加强散热".to_string()
        } else if self.high_for_s > 0.0 {
            format!(
                "高负载确认 {:.1}/{:.1} s · 已提前增风",
                self.high_for_s, SMART_PERF_ENTER_S
            )
        } else if self.load >= 55.0 {
            "中高负载 · 前馈增风，曲线继续兜底".to_string()
        } else {
            "轻载 · 曲线跟随，缓降降噪".to_string()
        };
        let changed = self.performance != before;
        SmartUpdate {
            targets,
            status: SmartStatus {
                load_pct: self.load,
                feedforward_pct: floor as u8,
                performance: self.performance,
                waiting: self.high_for_s > 0.0 || self.thermal_hold,
                reason,
            },
            performance_changed: changed.then_some(self.performance),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: [(u8, u8); 2] = [(50, 40), (51, 42)];

    #[test]
    fn load_raises_duty_fast_then_decays_slowly_and_curve_is_a_floor() {
        let mut c = SmartController::default();
        c.reset(&BASE, 0.0);
        let first = c.update(1.0, 100.0, true, 60.0, &BASE);
        assert!(first.targets[0].1 > BASE[0].1);
        assert!(first.targets[1].1 > BASE[1].1);
        assert_eq!(first.targets[0].1, smart_feedforward(first.status.load_pct));
        assert!(!first.status.performance);
        let second = c.update(1.0, 100.0, true, 60.0, &BASE);
        let peak = second.targets[0].1;
        assert!(peak >= first.targets[0].1);
        let decayed = c.update(1.0, 0.0, true, 60.0, &BASE);
        assert!(decayed.targets[0].1 < peak);
        assert!(decayed.targets[0].1 >= peak - 2);
        // A hot temperature curve wins even with zero reported load.
        let hot_base = [(50, 94), (51, 98)];
        c.reset(&hot_base, 0.0);
        let hot = c.update(1.0, 0.0, true, 80.0, &hot_base);
        assert_eq!(hot.targets, vec![(50, 94), (51, 98)]);
    }

    #[test]
    fn performance_requires_sustained_ac_load_and_has_hysteresis() {
        let mut c = SmartController::default();
        c.reset(&BASE, 90.0);
        assert_eq!(
            c.update(1.0, 90.0, true, 65.0, &BASE).performance_changed,
            None
        );
        assert_eq!(
            c.update(1.0, 90.0, true, 65.0, &BASE).performance_changed,
            None
        );
        let entered = c.update(1.0, 90.0, true, 65.0, &BASE);
        assert_eq!(entered.performance_changed, Some(true));
        assert!(entered.status.performance);
        // Mid-load stays promoted: no threshold flapping.
        let held = c.update(2.0, 52.0, true, 65.0, &BASE);
        assert_eq!(held.performance_changed, None);
        assert!(held.status.performance);
        let left = c.update(2.0, 0.0, true, 65.0, &BASE);
        assert_eq!(left.performance_changed, Some(false));
        // On battery a fresh controller never promotes.
        c.reset(&BASE, 100.0);
        for _ in 0..5 {
            assert!(!c.update(1.0, 100.0, false, 60.0, &BASE).status.performance);
        }
    }

    #[test]
    fn thermal_hold_retreats_and_only_resumes_after_hysteresis() {
        let mut c = SmartController::default();
        c.reset(&BASE, 95.0);
        for _ in 0..3 {
            c.update(1.0, 95.0, true, 60.0, &BASE);
        }
        assert!(c.performance());
        let hot = c.update(1.0, 95.0, true, 89.0, &BASE);
        assert_eq!(hot.performance_changed, Some(false));
        assert!(hot.status.waiting);
        // 84°C is below the trip point but above the re-arm point.
        for _ in 0..4 {
            let hold = c.update(1.0, 95.0, true, 84.0, &BASE);
            assert!(!hold.status.performance);
            assert!(hold.status.waiting);
        }
        // Real cooling headroom returns, then the full confirmation window.
        for _ in 0..3 {
            c.update(1.0, 95.0, true, 81.0, &BASE);
        }
        assert!(c.performance());
    }
}
