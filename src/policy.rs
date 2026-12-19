//! Pure thermal policy: manual/automatic control semantics, per-intent
//! budgets and the automatic decision engine. No Windows/GDI dependencies so
//! every rule can be exercised deterministically by unit tests.

use crate::domain::ScenarioId;

/// Who currently owns the thermal profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ControlMode {
    /// The user explicitly picked a scenario/fan mode. Automatic decisions
    /// are forbidden until the user re-enables Auto.
    #[default]
    Manual,
    /// GaleDeck may raise/lower the active scenario within the thermal budget.
    Auto,
}

impl ControlMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "manual" | "lock" | "手动" => Some(Self::Manual),
            "auto" | "automatic" | "自动" => Some(Self::Auto),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Manual => "手动",
            Self::Auto => "自动",
        }
    }
}

/// User-visible thermal intents. Manual and Custom are never chosen by the
/// automatic controller; they exist only as explicit manual choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThermalIntent {
    Quiet,
    #[default]
    Balanced,
    Performance,
    Manual,
    Custom,
}

impl ThermalIntent {
    pub fn key(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::Manual => "manual",
            Self::Custom => "custom",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "quiet" | "silent" | "安静" => Some(Self::Quiet),
            "balanced" | "normal" | "均衡" => Some(Self::Balanced),
            "performance" | "gmode" | "g" | "performance-g" | "性能" => Some(Self::Performance),
            "manual" | "手动" => Some(Self::Manual),
            "custom" | "自定义" => Some(Self::Custom),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Quiet => "安静",
            Self::Balanced => "均衡",
            Self::Performance => "性能(G)",
            Self::Manual => "手动",
            Self::Custom => "自定义",
        }
    }
    pub fn from_scenario(id: ScenarioId) -> Option<Self> {
        match id {
            ScenarioId::Quiet => Some(Self::Quiet),
            ScenarioId::Balanced | ScenarioId::Smart => Some(Self::Balanced),
            ScenarioId::GMode => Some(Self::Performance),
            ScenarioId::Manual => Some(Self::Manual),
            ScenarioId::Custom => Some(Self::Custom),
        }
    }
    /// Automatic decisions can only land on the three policy intents.
    pub fn to_scenario(self) -> Option<ScenarioId> {
        match self {
            Self::Quiet => Some(ScenarioId::Quiet),
            Self::Balanced => Some(ScenarioId::Balanced),
            Self::Performance => Some(ScenarioId::GMode),
            Self::Manual | Self::Custom => None,
        }
    }
    pub fn auto_selectable(self) -> bool {
        matches!(self, Self::Quiet | Self::Balanced | Self::Performance)
    }
}

/// Internal execution envelope for an intent. AWCC profiles, fan tables,
/// Windows power plans and GPU offsets stay inside the executor; the UI only
/// needs to explain these limits and safety behaviour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalBudget {
    pub intent: ThermalIntent,
    pub fan_floor_pct: u8,
    pub fan_ceiling_pct: u8,
    pub cpu_limit_c: f32,
    pub gpu_limit_c: f32,
    pub gpu_boost_allowed: bool,
    pub failsafe_c: f32,
}

impl ThermalBudget {
    pub fn for_intent(intent: ThermalIntent) -> Self {
        match intent {
            ThermalIntent::Quiet => Self {
                intent,
                fan_floor_pct: 30,
                fan_ceiling_pct: 58,
                cpu_limit_c: 74.0,
                gpu_limit_c: 70.0,
                gpu_boost_allowed: false,
                failsafe_c: 92.0,
            },
            ThermalIntent::Balanced => Self {
                intent,
                fan_floor_pct: 32,
                fan_ceiling_pct: 100,
                cpu_limit_c: 82.0,
                gpu_limit_c: 78.0,
                gpu_boost_allowed: false,
                failsafe_c: 92.0,
            },
            ThermalIntent::Performance => Self {
                intent,
                fan_floor_pct: 45,
                fan_ceiling_pct: 100,
                cpu_limit_c: 88.0,
                gpu_limit_c: 84.0,
                gpu_boost_allowed: true,
                failsafe_c: 92.0,
            },
            ThermalIntent::Manual => Self {
                intent,
                fan_floor_pct: 30,
                fan_ceiling_pct: 100,
                cpu_limit_c: 86.0,
                gpu_limit_c: 82.0,
                gpu_boost_allowed: false,
                failsafe_c: 92.0,
            },
            ThermalIntent::Custom => Self {
                intent,
                fan_floor_pct: 30,
                fan_ceiling_pct: 100,
                cpu_limit_c: 86.0,
                gpu_limit_c: 82.0,
                gpu_boost_allowed: false,
                failsafe_c: 92.0,
            },
        }
    }
    pub fn temp_limit_c(&self) -> f32 {
        self.cpu_limit_c.max(self.gpu_limit_c)
    }
}

/// Everything the automatic controller is allowed to observe.
#[derive(Clone, Copy, Debug, Default)]
pub struct AutoInput {
    pub on_ac: bool,
    pub battery_pct: Option<f32>,
    pub game_in_foreground: bool,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub cpu_load_pct: f32,
    pub gpu_load_pct: Option<f32>,
    pub auto_game: bool,
    pub auto_battery: bool,
}

impl AutoInput {
    pub fn max_temp(&self) -> Option<f32> {
        match (self.cpu_temp_c, self.gpu_temp_c) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
    pub fn max_load(&self) -> f32 {
        self.gpu_load_pct
            .map(|g| g.max(self.cpu_load_pct))
            .unwrap_or(self.cpu_load_pct)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoDecision {
    pub intent: ThermalIntent,
    pub scenario: ScenarioId,
    pub budget: ThermalBudget,
    pub reason: String,
}

/// Pure, deterministic automatic decision with hysteresis on the current
/// intent. Returns `None` when telemetry is missing or the user disabled the
/// relevant automatic rule; callers then keep the current hardware state.
pub fn decide_auto(input: &AutoInput, current: ThermalIntent) -> Option<AutoDecision> {
    let max_t = input.max_temp()?;
    let load = input.max_load();
    let has_game = input.auto_game && input.game_in_foreground;

    // Battery policy is only allowed when its rule is enabled.
    if !input.on_ac && !input.auto_battery {
        return None;
    }

    let intent = if has_game && input.on_ac {
        // A recognised game on AC always gets the performance intent.
        ThermalIntent::Performance
    } else if !input.on_ac {
        // On battery: quiet when cool and light; stay quiet with hysteresis.
        let quiet = if current == ThermalIntent::Quiet {
            max_t <= 73.0 && load < 45.0
        } else {
            max_t <= 68.0 && load < 35.0
        };
        if quiet {
            ThermalIntent::Quiet
        } else if current == ThermalIntent::Performance && max_t >= 77.0 {
            ThermalIntent::Performance
        } else {
            ThermalIntent::Balanced
        }
    } else if current == ThermalIntent::Performance {
        // Stay in Performance until load and temperature both fall clearly.
        let cool_down = max_t <= 75.0 && load < 55.0;
        if cool_down {
            ThermalIntent::Balanced
        } else {
            ThermalIntent::Performance
        }
    } else {
        // On AC: promote when sustained load or temperature needs more headroom.
        if max_t >= 83.0 || (max_t >= 79.0 && load >= 55.0) || (load >= 78.0 && max_t >= 72.0) {
            ThermalIntent::Performance
        } else {
            ThermalIntent::Balanced
        }
    };

    // Defensive invariant: automatic mode can never emit Manual/Custom.
    let scenario = intent.to_scenario()?;
    let reason = match (intent, has_game, input.on_ac) {
        (ThermalIntent::Performance, true, true) => "检测到前台游戏，进入性能预算".to_string(),
        (ThermalIntent::Performance, _, _) if max_t >= 83.0 => {
            format!("温度 {max_t:.0}°C 接近上限，提升到性能档")
        }
        (ThermalIntent::Performance, _, _) => {
            format!("负载 {load:.0}% / {max_t:.0}°C，提升到性能档")
        }
        (ThermalIntent::Quiet, _, false) => {
            format!("电池供电 · 负载 {load:.0}% / {max_t:.0}°C，进入安静档")
        }
        (ThermalIntent::Quiet, _, true) => "低负载低温度，进入安静档".into(),
        _ => format!("温度 {max_t:.0}°C · 负载 {load:.0}%，保持均衡"),
    };
    Some(AutoDecision {
        intent,
        scenario,
        budget: ThermalBudget::for_intent(intent),
        reason,
    })
}

/// Optional dwell-count wrapper for embedding the policy in a tick loop.
/// `observe` only commits after the same desired intent survives `dwell_ticks`
/// consecutive observations, preventing rapid mode flapping.
#[derive(Clone, Debug)]
pub struct AutoPolicy {
    current: ThermalIntent,
    pending: Option<(ThermalIntent, u8)>,
    dwell_ticks: u8,
}

impl AutoPolicy {
    pub fn new(initial: ThermalIntent, dwell_ticks: u8) -> Self {
        Self {
            current: initial,
            pending: None,
            dwell_ticks: dwell_ticks.max(1),
        }
    }
    pub fn current(&self) -> ThermalIntent {
        self.current
    }
    pub fn pending(&self) -> Option<ThermalIntent> {
        self.pending.map(|(intent, _)| intent)
    }
    /// Observe one sample. Returns a decision only when a switch resolves.
    pub fn observe(&mut self, input: &AutoInput) -> Option<AutoDecision> {
        let decision = decide_auto(input, self.current)?;
        if decision.intent == self.current {
            self.pending = None;
            return None;
        }
        let count = match self.pending {
            Some((intent, n)) if intent == decision.intent => n.saturating_add(1),
            _ => 1,
        };
        if count >= self.dwell_ticks {
            self.current = decision.intent;
            self.pending = None;
            Some(decision)
        } else {
            self.pending = Some((decision.intent, count));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(cpu: f32, gpu: f32, load: f32, on_ac: bool) -> AutoInput {
        AutoInput {
            on_ac,
            cpu_temp_c: Some(cpu),
            gpu_temp_c: Some(gpu),
            cpu_load_pct: load,
            gpu_load_pct: Some(load),
            auto_game: true,
            auto_battery: true,
            ..AutoInput::default()
        }
    }

    #[test]
    fn control_mode_round_trips() {
        for mode in [ControlMode::Manual, ControlMode::Auto] {
            assert_eq!(ControlMode::parse(mode.key()), Some(mode));
        }
        assert_eq!(ControlMode::parse("自动"), Some(ControlMode::Auto));
        assert_eq!(ControlMode::parse("bogus"), None);
    }

    #[test]
    fn intent_round_trips_and_names_stay_distinct() {
        for intent in [
            ThermalIntent::Quiet,
            ThermalIntent::Balanced,
            ThermalIntent::Performance,
            ThermalIntent::Manual,
            ThermalIntent::Custom,
        ] {
            assert_eq!(ThermalIntent::parse(intent.key()), Some(intent));
            assert!(!intent.name().is_empty());
        }
    }

    #[test]
    fn budget_is_ordered_from_quiet_to_performance() {
        let q = ThermalBudget::for_intent(ThermalIntent::Quiet);
        let b = ThermalBudget::for_intent(ThermalIntent::Balanced);
        let p = ThermalBudget::for_intent(ThermalIntent::Performance);
        assert!(q.fan_ceiling_pct < b.fan_ceiling_pct);
        assert!(q.cpu_limit_c < b.cpu_limit_c);
        assert!(b.cpu_limit_c < p.cpu_limit_c);
        assert!(!q.gpu_boost_allowed && !b.gpu_boost_allowed && p.gpu_boost_allowed);
    }

    #[test]
    fn every_intent_keeps_the_same_hard_failsafe() {
        for intent in [
            ThermalIntent::Quiet,
            ThermalIntent::Balanced,
            ThermalIntent::Performance,
            ThermalIntent::Manual,
            ThermalIntent::Custom,
        ] {
            assert_eq!(ThermalBudget::for_intent(intent).failsafe_c, 92.0);
        }
    }

    #[test]
    fn only_policy_intents_are_auto_selectable() {
        assert!(!ThermalIntent::Manual.auto_selectable());
        assert!(!ThermalIntent::Custom.auto_selectable());
        assert!(ThermalIntent::Quiet.auto_selectable());
        assert!(ThermalIntent::Balanced.auto_selectable());
        assert!(ThermalIntent::Performance.auto_selectable());
        assert_eq!(ThermalIntent::Manual.to_scenario(), None);
        assert_eq!(ThermalIntent::Custom.to_scenario(), None);
    }

    #[test]
    fn missing_temperatures_hold_current_state() {
        let mut i = input(60.0, 60.0, 10.0, true);
        i.cpu_temp_c = None;
        i.gpu_temp_c = None;
        assert_eq!(decide_auto(&i, ThermalIntent::Balanced), None);
    }

    #[test]
    fn idle_ac_stays_balanced() {
        let d = decide_auto(&input(55.0, 52.0, 12.0, true), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Balanced);
        assert_eq!(d.scenario, ScenarioId::Balanced);
    }

    #[test]
    fn high_temperature_promotes_to_performance() {
        let d = decide_auto(&input(84.0, 72.0, 30.0, true), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Performance);
        assert_eq!(d.scenario, ScenarioId::GMode);
        assert!(d.reason.contains("84"));
    }

    #[test]
    fn high_load_with_warm_temperature_promotes() {
        let d = decide_auto(&input(74.0, 70.0, 85.0, true), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Performance);
    }

    #[test]
    fn high_load_with_cold_temperature_does_not_promote_early() {
        let d = decide_auto(&input(65.0, 60.0, 90.0, true), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Balanced);
    }

    #[test]
    fn performance_has_thermal_hysteresis() {
        let current = ThermalIntent::Performance;
        let warm = input(76.0, 74.0, 40.0, true);
        assert_eq!(
            decide_auto(&warm, current).unwrap().intent,
            ThermalIntent::Performance
        );
        let cool = input(70.0, 68.0, 30.0, true);
        assert_eq!(
            decide_auto(&cool, current).unwrap().intent,
            ThermalIntent::Balanced
        );
    }

    #[test]
    fn game_on_ac_always_gets_performance() {
        let mut i = input(62.0, 60.0, 15.0, true);
        i.game_in_foreground = true;
        let d = decide_auto(&i, ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Performance);
        assert_eq!(d.scenario, ScenarioId::GMode);
    }

    #[test]
    fn game_rule_can_be_disabled() {
        let mut i = input(62.0, 60.0, 15.0, true);
        i.game_in_foreground = true;
        i.auto_game = false;
        let d = decide_auto(&i, ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Balanced);
    }

    #[test]
    fn battery_low_load_uses_quiet() {
        let d = decide_auto(&input(55.0, 52.0, 15.0, false), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Quiet);
        assert_eq!(d.scenario, ScenarioId::Quiet);
    }

    #[test]
    fn battery_high_load_stays_balanced() {
        let d = decide_auto(&input(66.0, 62.0, 60.0, false), ThermalIntent::Balanced).unwrap();
        assert_eq!(d.intent, ThermalIntent::Balanced);
    }

    #[test]
    fn battery_quiet_keeps_hysteresis_before_leaving() {
        let d = decide_auto(&input(71.0, 68.0, 30.0, false), ThermalIntent::Quiet).unwrap();
        assert_eq!(d.intent, ThermalIntent::Quiet);
        let hot = decide_auto(&input(75.0, 72.0, 30.0, false), ThermalIntent::Quiet).unwrap();
        assert_eq!(hot.intent, ThermalIntent::Balanced);
    }

    #[test]
    fn battery_rule_can_be_disabled() {
        let mut i = input(55.0, 52.0, 15.0, false);
        i.auto_battery = false;
        assert!(decide_auto(&i, ThermalIntent::Balanced).is_none());
    }

    #[test]
    fn auto_never_selects_manual_or_custom_even_under_stress() {
        for (cpu, gpu, load) in [(95.0, 95.0, 100.0), (50.0, 50.0, 0.0)] {
            for ac in [true, false] {
                for current in [ThermalIntent::Manual, ThermalIntent::Custom] {
                    let d = decide_auto(&input(cpu, gpu, load, ac), current).unwrap();
                    assert!(d.intent.auto_selectable());
                    assert!(matches!(
                        d.scenario,
                        ScenarioId::Quiet | ScenarioId::Balanced | ScenarioId::GMode
                    ));
                }
            }
        }
    }

    #[test]
    fn dwell_wrapper_requires_consecutive_confirmation() {
        let mut policy = AutoPolicy::new(ThermalIntent::Balanced, 3);
        let hot = input(85.0, 75.0, 30.0, true);
        assert!(policy.observe(&hot).is_none());
        assert_eq!(policy.pending(), Some(ThermalIntent::Performance));
        assert!(policy.observe(&hot).is_none());
        let d = policy.observe(&hot).unwrap();
        assert_eq!(d.intent, ThermalIntent::Performance);
        assert_eq!(policy.current(), ThermalIntent::Performance);
    }

    #[test]
    fn dwell_wrapper_resets_when_desire_flips_back() {
        let mut policy = AutoPolicy::new(ThermalIntent::Balanced, 2);
        let hot = input(85.0, 75.0, 30.0, true);
        let cool = input(60.0, 55.0, 20.0, true);
        assert!(policy.observe(&hot).is_none());
        assert_eq!(policy.pending(), Some(ThermalIntent::Performance));
        assert!(policy.observe(&cool).is_none());
        assert_eq!(policy.pending(), None);
        assert_eq!(policy.current(), ThermalIntent::Balanced);
    }

    #[test]
    fn zero_dwell_is_clamped_to_one_tick() {
        let mut policy = AutoPolicy::new(ThermalIntent::Balanced, 0);
        let hot = input(85.0, 75.0, 30.0, true);
        assert!(policy.observe(&hot).is_some());
    }

    #[test]
    fn utility_aggregates_only_available_temperatures() {
        let mut i = AutoInput::default();
        i.cpu_temp_c = Some(70.0);
        assert_eq!(i.max_temp(), Some(70.0));
        i.gpu_temp_c = Some(80.0);
        assert_eq!(i.max_temp(), Some(80.0));
        i.cpu_load_pct = 20.0;
        i.gpu_load_pct = Some(60.0);
        assert_eq!(i.max_load(), 60.0);
    }

    #[test]
    fn decision_carries_budget_for_the_chosen_intent() {
        let d = decide_auto(&input(85.0, 75.0, 30.0, true), ThermalIntent::Balanced).unwrap();
        assert_eq!(
            d.budget,
            ThermalBudget::for_intent(ThermalIntent::Performance)
        );
        assert!(d.budget.temp_limit_c() >= 88.0);
    }
}
