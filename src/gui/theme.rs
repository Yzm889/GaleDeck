//! Palette, typography and small vector components shared by every page.

use super::gdi::{rgb, rgba, Canvas, FontKind, Point, TextAlign};
use crate::domain::*;

// Graphite surfaces, cool-neutral type, and one restrained steel-blue accent.
// Warm amber and muted red are reserved for state and safety; never decoration.
pub const BG: u32 = rgb(12, 16, 20);
pub const SIDEBAR: u32 = rgb(16, 21, 26);
pub const PANEL: u32 = rgb(23, 29, 35);
pub const PANEL_2: u32 = rgb(31, 39, 46);
pub const INSET: u32 = rgb(16, 22, 27);
pub const BORDER: u32 = rgb(43, 53, 62);
pub const BORDER_2: u32 = rgb(64, 77, 88);
pub const TEXT: u32 = rgb(238, 243, 246);
pub const TEXT_2: u32 = rgb(201, 212, 220);
pub const MUTED: u32 = rgb(153, 167, 178);
pub const DIM: u32 = rgb(117, 133, 146);
pub const LIME: u32 = rgb(112, 198, 207);
pub const LIME_2: u32 = rgb(79, 151, 163);
pub const LIME_INK: u32 = rgb(8, 22, 26);
pub const CYAN: u32 = rgb(139, 174, 201);
pub const ORANGE: u32 = rgb(224, 174, 105);
pub const RED: u32 = rgb(232, 130, 135);
pub const BLUE: u32 = rgb(112, 198, 207);
pub const YELLOW: u32 = rgb(211, 184, 123);
pub const VIOLET: u32 = rgb(166, 174, 192);

pub const SANS: FontKind = FontKind::Sans;
pub const NUM: FontKind = FontKind::Num;
pub const LEFT: TextAlign = TextAlign::Left;
pub const CENTER: TextAlign = TextAlign::Center;
pub const RIGHT: TextAlign = TextAlign::Right;

pub const fn a(color: u32, alpha: u8) -> u32 {
    (color & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Grid,
    Fan,
    Layers,
    Sliders,
    Pulse,
    Bolt,
    Gamepad,
    Leaf,
    Smart,
    Gauge,
    Plug,
    Battery,
    Chip,
    Thermometer,
    Power,
    Clock,
    Folder,
    Export,
    Refresh,
    Shield,
    Check,
    Warning,
    Restore,
    Wind,
    Moon,
    Wave,
    Memory,
    Cpu,
}

#[derive(Clone, Copy)]
pub struct ScenarioMeta {
    pub id: ScenarioId,
    pub accent: u32,
    pub soft: u32,
    pub deep: u32,
    pub english: &'static str,
    pub index: &'static str,
    pub icon: Icon,
}

pub fn scenario_meta(id: ScenarioId) -> ScenarioMeta {
    let accent = if id == ScenarioId::Custom {
        MUTED
    } else {
        BLUE
    };
    let soft = PANEL_2;
    let deep = PANEL;
    match id {
        ScenarioId::Quiet => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "QUIET",
            index: "01",
            icon: Icon::Moon,
        },
        ScenarioId::Balanced => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "NORMAL",
            index: "02",
            icon: Icon::Gauge,
        },
        ScenarioId::GMode => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "G MODE",
            index: "03",
            icon: Icon::Bolt,
        },
        ScenarioId::Smart => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "SMART",
            index: "04",
            icon: Icon::Smart,
        },
        ScenarioId::Manual => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "MANUAL",
            index: "05",
            icon: Icon::Sliders,
        },
        ScenarioId::Custom => ScenarioMeta {
            id,
            accent,
            soft,
            deep,
            english: "LEGACY CUSTOM",
            index: "--",
            icon: Icon::Sliders,
        },
    }
}

pub fn curve_presets() -> [(&'static str, [u8; 6]); 3] {
    [
        ("静音", CURVE_QUIET),
        ("正常", CURVE_BALANCED),
        ("强冷", CURVE_PERFORMANCE),
    ]
}

pub fn fan_mode_name(mode: FanMode) -> &'static str {
    match mode {
        FanMode::Firmware => "固件托管",
        FanMode::Adaptive => "智能闭环",
        FanMode::Manual => "手动定速",
        FanMode::Extreme => "G 模式满转",
    }
}

pub fn fan_mode_desc(mode: FanMode) -> &'static str {
    match mode {
        FanMode::Firmware => "交还 AWCC 官方固件策略",
        FanMode::Adaptive => "负载预判 · 温控闭环",
        FanMode::Manual => "双风扇按设定占空比定速",
        FanMode::Extreme => "双风扇 100% 满转保活",
    }
}

pub fn boost_name(value: u32) -> &'static str {
    match value {
        0 => "关闭",
        1 => "启用",
        2 => "标准",
        3 => "高效",
        4 => "高效增强",
        5 => "极速",
        _ => "极速增强",
    }
}

pub fn boost_desc(value: u32) -> &'static str {
    match value {
        0 => "锁定基频，睿频加速完全关闭",
        1 => "由固件决定是否启用睿频",
        2 => "标准睿频，频率与电压折中",
        3 => "高效睿频，偏向日常能效",
        4 => "高效增强，响应更积极",
        5 => "极速睿频，优先单核与突发响应",
        _ => "极速增强，最大化短时睿频机会",
    }
}

pub fn fmt_temp(v: Option<f32>) -> String {
    match v {
        Some(t) => format!("{t:.0}"),
        None => "--".into(),
    }
}

pub fn fmt_opt_float(v: Option<f32>, suffix: &str) -> String {
    match v {
        Some(x) => format!("{x:.0}{suffix}"),
        None => "--".into(),
    }
}

pub fn fmt_rpm(v: Option<u32>) -> String {
    match v {
        Some(n) => {
            let s = n.to_string();
            let mut out = String::new();
            for (i, ch) in s.chars().enumerate() {
                if i > 0 && (s.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(ch);
            }
            out
        }
        None => "--".into(),
    }
}

pub fn temp_accent(t: f32) -> u32 {
    if t >= 86.0 {
        RED
    } else if t >= 76.0 {
        ORANGE
    } else {
        LIME
    }
}

pub fn profile_style(id: u32) -> (&'static str, &'static str, u32) {
    match id {
        0xAB => ("G 模式", "G MODE", ORANGE),
        0xA0 => ("均衡", "BALANCED", LIME),
        0xA1 => ("均衡性能", "BALANCED PERF", LIME),
        0xA3 => ("静音", "QUIET", CYAN),
        0xA5 => ("续航", "POWER SAVER", BLUE),
        0x00 => ("自定义", "CUSTOM", LIME),
        _ => ("厂商配置", "VENDOR", MUTED),
    }
}

// ---------- components ----------

pub fn card(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32) {
    c.fill_round(x, y, w, h, r, PANEL);
    c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, BORDER, 1.0);
}

pub fn section_heading(c: &mut Canvas, x: f32, y: f32, title: &str, subtitle: &str) {
    c.text(title, x, y, 17.5, TEXT, true, SANS, LEFT);
    if !subtitle.is_empty() {
        c.text(subtitle, x, y + 27.0, 11.8, MUTED, false, SANS, LEFT);
    }
}

pub fn divider(c: &mut Canvas, x: f32, y: f32, w: f32) {
    c.fill_rect(x, y, w, 1.0, a(BORDER, 125));
}

pub fn metric_label(c: &mut Canvas, x: f32, y: f32, label: &str) {
    c.text(label, x, y, 11.0, MUTED, false, SANS, LEFT);
}

pub fn card_title(c: &mut Canvas, x: f32, y: f32, title: &str, subtitle: &str) {
    c.text(title, x, y, 17.0, TEXT, true, SANS, LEFT);
    if !subtitle.is_empty() {
        c.text(subtitle, x, y + 26.0, 11.5, MUTED, false, SANS, LEFT);
    }
}

pub fn chip(
    c: &mut Canvas,
    text: &str,
    x: f32,
    y: f32,
    fg: u32,
    bg: u32,
    border: u32,
    size: f32,
) -> f32 {
    let tw = c.measure(text, size, false, SANS);
    let w = tw + 20.0;
    let h = size + 13.0;
    // Compact engineering tags: small corner radius, never neon capsules.
    c.fill_round(x, y, w, h, 4.0, bg);
    if border != 0 {
        c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 4.0, border, 1.0);
    }
    c.text(text, x + 10.0, y + 4.5, size, fg, false, SANS, LEFT);
    w
}

pub fn dot(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32) {
    c.fill_circle(cx, cy, r, color);
}

pub fn toggle(c: &mut Canvas, x: f32, y: f32, on: bool, accent: u32) {
    let w = 46.0;
    let h = 26.0;
    if on {
        c.fill_round(x, y, w, h, h / 2.0, accent);
        c.fill_circle(x + w - 13.0, y + h / 2.0, 9.0, TEXT);
    } else {
        c.fill_round(x, y, w, h, h / 2.0, rgb(37, 44, 52));
        c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, h / 2.0, BORDER_2, 1.0);
        c.fill_circle(x + 13.0, y + h / 2.0, 8.5, rgb(137, 148, 159));
    }
}

pub fn progress(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, pct: f32, accent: u32) {
    let pct = pct.clamp(0.0, 100.0);
    c.fill_round(x, y, w, h, h / 2.0, rgb(40, 48, 57));
    if pct > 0.5 {
        let fw = (w * pct / 100.0).max(h);
        c.fill_round(x, y, fw.min(w), h, h / 2.0, accent);
    }
}

/// Horizontal track with filled portion and knob. Returns knob centre x.
pub fn slider(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    value: f32,
    accent: u32,
    hovered: bool,
) -> f32 {
    let h = 8.0;
    let pct = value.clamp(0.0, 1.0);
    c.fill_round(x, y, w, h, 4.0, rgb(45, 54, 63));
    let kx = x + w * pct;
    if pct > 0.0 {
        c.fill_round(x, y, (kx - x).max(4.0), h, 4.0, accent);
    }
    let kr = if hovered { 9.0 } else { 8.0 };
    if hovered {
        c.fill_circle(kx, y + h / 2.0, kr + 3.0, a(accent, 70));
    }
    c.fill_circle(kx, y + h / 2.0, kr, TEXT);
    kx
}

pub fn button(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    kind: ButtonKind,
    hovered: bool,
    enabled: bool,
) {
    let r = (h * 0.32).min(6.0);
    let hovered = hovered && enabled;
    match kind {
        ButtonKind::Primary => {
            let col = if enabled {
                if hovered {
                    super::gdi::mix(LIME, rgb(255, 255, 255), 0.18)
                } else {
                    LIME
                }
            } else {
                PANEL_2
            };
            c.fill_round(x, y, w, h, r, col);
            c.text(
                label,
                x + w / 2.0,
                y + (h - 17.0) / 2.0 - 1.0,
                13.5,
                if enabled { LIME_INK } else { DIM },
                true,
                SANS,
                CENTER,
            );
        }
        ButtonKind::Secondary => {
            let bg = if hovered { rgb(44, 52, 61) } else { PANEL_2 };
            c.fill_round(x, y, w, h, r, bg);
            c.stroke_round(
                x + 0.5,
                y + 0.5,
                w - 1.0,
                h - 1.0,
                r,
                if hovered { a(LIME, 170) } else { BORDER_2 },
                1.0,
            );
            c.text(
                label,
                x + w / 2.0,
                y + (h - 17.0) / 2.0 - 1.0,
                13.0,
                if enabled { TEXT } else { DIM },
                true,
                SANS,
                CENTER,
            );
        }
        ButtonKind::Danger => {
            let bg = if hovered {
                rgba(214, 119, 122, 44)
            } else {
                rgba(214, 119, 122, 22)
            };
            c.fill_round(x, y, w, h, r, bg);
            c.stroke_round(
                x + 0.5,
                y + 0.5,
                w - 1.0,
                h - 1.0,
                r,
                a(RED, if hovered { 190 } else { 110 }),
                1.0,
            );
            c.text(
                label,
                x + w / 2.0,
                y + (h - 17.0) / 2.0 - 1.0,
                13.0,
                RED,
                true,
                SANS,
                CENTER,
            );
        }
        ButtonKind::Soft => {
            let bg = if hovered { rgb(40, 48, 57) } else { PANEL_2 };
            c.fill_round(x, y, w, h, r, bg);
            c.text(
                label,
                x + w / 2.0,
                y + (h - 17.0) / 2.0 - 1.0,
                12.5,
                if enabled { TEXT_2 } else { DIM },
                false,
                SANS,
                CENTER,
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
    Soft,
}

/// Neutral icon tile: the glyph may carry state colour, the tile never glows.
pub fn badge(c: &mut Canvas, cx: f32, cy: f32, size: f32, color: u32, kind: Icon) {
    c.fill_round(
        cx - size / 2.0,
        cy - size / 2.0,
        size,
        size,
        size * 0.32,
        rgb(36, 43, 51),
    );
    icon(c, cx, cy, size * 0.48, color, kind);
}

pub fn icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32, kind: Icon) {
    let p = |x: f32, y: f32| Point::new(cx + x * s, cy + y * s);
    let lw = (s * 0.21).clamp(1.4, 2.5);
    let stroke = |pts: Vec<Point>| c.polyline(&pts, color, lw);
    match kind {
        Icon::Grid => {
            let g = s * 0.13;
            let d = s * 0.86;
            for (i, (dx, dy)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .iter()
                .enumerate()
            {
                let rr = s * 0.22;
                if i == 1 {
                    c.fill_round(
                        cx + dx * d - d * 0.5,
                        cy + dy * d - d * 0.5,
                        d,
                        d,
                        rr,
                        a(color, 80),
                    );
                    c.stroke_round(
                        cx + dx * d - d * 0.5,
                        cy + dy * d - d * 0.5,
                        d,
                        d,
                        rr,
                        color,
                        lw,
                    );
                } else {
                    c.fill_round(
                        cx + dx * d - d * 0.5,
                        cy + dy * d - d * 0.5,
                        d,
                        d,
                        rr,
                        color,
                    );
                }
            }
            let _ = g;
        }
        Icon::Fan => {
            c.stroke_circle(cx, cy, s * 0.8, a(color, 110), lw * 0.8);
            for k in 0..4 {
                let ang = (45.0 + k as f32 * 90.0).to_radians();
                c.fill_circle(
                    cx + ang.cos() * s * 0.42,
                    cy + ang.sin() * s * 0.42,
                    s * 0.28,
                    color,
                );
            }
            c.fill_circle(cx, cy, s * 0.22, color);
        }
        Icon::Layers => {
            c.fill_polygon(
                &[p(0.0, -0.88), p(0.88, -0.38), p(0.0, 0.1), p(-0.88, -0.38)],
                a(color, 95),
            );
            stroke(vec![
                p(0.0, -0.88),
                p(0.88, -0.38),
                p(0.0, 0.1),
                p(-0.88, -0.38),
                p(0.0, -0.88),
            ]);
            stroke(vec![p(-0.88, 0.1), p(0.0, 0.58), p(0.88, 0.1)]);
            stroke(vec![p(-0.88, 0.5), p(0.0, 0.94), p(0.88, 0.5)]);
        }
        Icon::Sliders => {
            for (y, kx) in [(-0.55, 0.32), (0.0, -0.34), (0.55, 0.14)] {
                c.line(
                    cx - s * 0.86,
                    cy + y * s,
                    cx + s * 0.86,
                    cy + y * s,
                    color,
                    lw,
                );
                c.fill_circle(cx + kx * s, cy + y * s, s * 0.22, color);
            }
        }
        Icon::Pulse => {
            stroke(vec![
                p(-0.92, 0.12),
                p(-0.48, 0.12),
                p(-0.22, -0.55),
                p(0.1, 0.64),
                p(0.34, -0.12),
                p(0.52, 0.12),
                p(0.92, 0.12),
            ]);
        }
        Icon::Bolt => {
            c.fill_polygon(
                &[
                    p(0.18, -0.96),
                    p(-0.58, 0.1),
                    p(-0.06, 0.1),
                    p(-0.2, 0.96),
                    p(0.6, -0.2),
                    p(0.06, -0.2),
                ],
                color,
            );
        }
        Icon::Gamepad => {
            c.stroke_round(
                cx - s * 0.9,
                cy - s * 0.42,
                s * 1.8,
                s * 0.92,
                s * 0.38,
                color,
                lw,
            );
            c.line(
                cx - s * 0.56,
                cy + s * 0.02,
                cx - s * 0.18,
                cy + s * 0.02,
                color,
                lw,
            );
            c.line(
                cx - s * 0.37,
                cy - s * 0.18,
                cx - s * 0.37,
                cy + s * 0.22,
                color,
                lw,
            );
            c.fill_circle(cx + s * 0.32, cy - s * 0.1, s * 0.1, color);
            c.fill_circle(cx + s * 0.55, cy + s * 0.1, s * 0.1, color);
        }
        Icon::Leaf => {
            stroke(vec![
                p(-0.66, 0.58),
                p(-0.68, 0.1),
                p(-0.38, -0.42),
                p(0.18, -0.66),
                p(0.74, -0.7),
                p(0.64, -0.12),
                p(0.32, 0.32),
                p(-0.22, 0.54),
                p(-0.66, 0.58),
            ]);
            c.line(
                cx - s * 0.58,
                cy + s * 0.5,
                cx + s * 0.44,
                cy - s * 0.42,
                color,
                lw,
            );
        }
        Icon::Smart => {
            c.stroke_round(
                cx - s * 0.9,
                cy - s * 0.45,
                s * 1.62,
                s * 0.9,
                s * 0.2,
                color,
                lw,
            );
            c.fill_round(
                cx + s * 0.78,
                cy - s * 0.2,
                s * 0.18,
                s * 0.4,
                s * 0.08,
                color,
            );
            c.fill_round(
                cx - s * 0.72,
                cy - s * 0.27,
                s * 0.8,
                s * 0.54,
                s * 0.08,
                color,
            );
        }
        Icon::Gauge => {
            c.arc(cx, cy + s * 0.3, s * 0.82, 180.0, 180.0, color, lw, true);
            c.line(cx, cy + s * 0.3, cx + s * 0.42, cy - s * 0.3, color, lw);
            c.fill_circle(cx, cy + s * 0.3, s * 0.17, color);
            c.line(
                cx - s * 0.62,
                cy + s * 0.62,
                cx + s * 0.62,
                cy + s * 0.62,
                color,
                lw,
            );
        }
        Icon::Plug => {
            c.stroke_round(
                cx - s * 0.52,
                cy - s * 0.26,
                s * 1.04,
                s * 0.74,
                s * 0.24,
                color,
                lw,
            );
            c.line(
                cx - s * 0.26,
                cy - s * 0.26,
                cx - s * 0.26,
                cy - s * 0.8,
                color,
                lw,
            );
            c.line(
                cx + s * 0.26,
                cy - s * 0.26,
                cx + s * 0.26,
                cy - s * 0.8,
                color,
                lw,
            );
            c.line(cx, cy + s * 0.48, cx, cy + s * 0.92, color, lw);
        }
        Icon::Battery => {
            c.stroke_round(
                cx - s * 0.9,
                cy - s * 0.46,
                s * 1.62,
                s * 0.92,
                s * 0.2,
                color,
                lw,
            );
            c.fill_round(
                cx + s * 0.78,
                cy - s * 0.2,
                s * 0.17,
                s * 0.4,
                s * 0.08,
                color,
            );
            c.fill_round(
                cx - s * 0.7,
                cy - s * 0.26,
                s * 0.95,
                s * 0.52,
                s * 0.08,
                color,
            );
        }
        Icon::Chip | Icon::Cpu => {
            c.stroke_round(
                cx - s * 0.56,
                cy - s * 0.56,
                s * 1.12,
                s * 1.12,
                s * 0.18,
                color,
                lw,
            );
            c.fill_round(
                cx - s * 0.23,
                cy - s * 0.23,
                s * 0.46,
                s * 0.46,
                s * 0.07,
                color,
            );
            for d in [-0.32_f32, 0.0, 0.32] {
                c.line(
                    cx + d * s,
                    cy - s * 0.56,
                    cx + d * s,
                    cy - s * 0.92,
                    color,
                    lw,
                );
                c.line(
                    cx + d * s,
                    cy + s * 0.56,
                    cx + d * s,
                    cy + s * 0.92,
                    color,
                    lw,
                );
                c.line(
                    cx - s * 0.56,
                    cy + d * s,
                    cx - s * 0.92,
                    cy + d * s,
                    color,
                    lw,
                );
                c.line(
                    cx + s * 0.56,
                    cy + d * s,
                    cx + s * 0.92,
                    cy + d * s,
                    color,
                    lw,
                );
            }
        }
        Icon::Memory => {
            c.stroke_round(
                cx - s * 0.86,
                cy - s * 0.54,
                s * 1.72,
                s * 1.04,
                s * 0.16,
                color,
                lw,
            );
            c.fill_round(
                cx - s * 0.62,
                cy - s * 0.28,
                s * 0.5,
                s * 0.4,
                s * 0.06,
                color,
            );
            c.fill_round(
                cx + s * 0.08,
                cy - s * 0.28,
                s * 0.5,
                s * 0.4,
                s * 0.06,
                color,
            );
            for d in [-0.55_f32, -0.15, 0.25, 0.6] {
                c.line(
                    cx + d * s,
                    cy + s * 0.5,
                    cx + d * s,
                    cy + s * 0.84,
                    color,
                    lw,
                );
            }
        }
        Icon::Thermometer => {
            c.line(cx, cy - s * 0.84, cx, cy + s * 0.38, color, lw * 1.5);
            c.fill_circle(cx, cy + s * 0.56, s * 0.3, color);
            c.line(
                cx - s * 0.34,
                cy - s * 0.55,
                cx - s * 0.34,
                cy + s * 0.15,
                color,
                lw,
            );
            c.line(
                cx - s * 0.34,
                cy - s * 0.55,
                cx + s * 0.02,
                cy - s * 0.55,
                color,
                lw,
            );
            c.line(
                cx - s * 0.34,
                cy - s * 0.15,
                cx + s * 0.02,
                cy - s * 0.15,
                color,
                lw,
            );
        }
        Icon::Power => {
            c.arc(cx, cy, s * 0.76, -52.0, 284.0, color, lw, true);
            c.line(cx, cy - s * 0.1, cx, cy - s * 0.8, color, lw);
        }
        Icon::Clock => {
            c.stroke_circle(cx, cy, s * 0.82, color, lw);
            c.line(cx, cy, cx, cy - s * 0.48, color, lw);
            c.line(cx, cy, cx + s * 0.36, cy + s * 0.14, color, lw);
        }
        Icon::Folder => {
            c.fill_round(
                cx - s * 0.86,
                cy - s * 0.66,
                s * 0.78,
                s * 0.36,
                s * 0.1,
                color,
            );
            c.stroke_round(
                cx - s * 0.9,
                cy - s * 0.46,
                s * 1.8,
                s * 1.04,
                s * 0.16,
                color,
                lw,
            );
            c.line(
                cx - s * 0.86,
                cy - s * 0.1,
                cx + s * 0.86,
                cy - s * 0.1,
                color,
                lw * 0.8,
            );
        }
        Icon::Export => {
            c.line(cx, cy - s * 0.72, cx, cy + s * 0.26, color, lw);
            stroke(vec![p(-0.38, -0.1), p(0.0, 0.3), p(0.38, -0.1)]);
            stroke(vec![
                p(-0.78, 0.32),
                p(-0.78, 0.8),
                p(0.78, 0.8),
                p(0.78, 0.32),
            ]);
        }
        Icon::Refresh | Icon::Restore => {
            c.arc(cx, cy, s * 0.72, -48.0, 285.0, color, lw, true);
            let hx = cx + s * 0.48;
            let hy = cy - s * 0.52;
            c.fill_polygon(
                &[
                    Point::new(hx + s * 0.3, hy + s * 0.06),
                    Point::new(hx - s * 0.34, hy - s * 0.08),
                    Point::new(hx - s * 0.06, hy + s * 0.4),
                ],
                color,
            );
        }
        Icon::Shield => {
            let pts = vec![
                p(0.0, -0.9),
                p(0.74, -0.6),
                p(0.66, 0.1),
                p(0.38, 0.62),
                p(0.0, 0.9),
                p(-0.38, 0.62),
                p(-0.66, 0.1),
                p(-0.74, -0.6),
            ];
            c.fill_polygon(&pts, a(color, 62));
            let mut outline = pts.clone();
            outline.push(p(0.0, -0.9));
            stroke(outline);
            stroke(vec![p(-0.32, 0.0), p(-0.06, 0.28), p(0.36, -0.2)]);
        }
        Icon::Check => {
            stroke(vec![p(-0.78, 0.04), p(-0.22, 0.6), p(0.82, -0.56)]);
        }
        Icon::Warning => {
            let pts = vec![p(0.0, -0.84), p(0.9, 0.74), p(-0.9, 0.74)];
            c.fill_polygon(&pts, a(color, 70));
            let mut outline = pts.clone();
            outline.push(p(0.0, -0.84));
            stroke(outline);
            c.line(cx, cy - s * 0.34, cx, cy + s * 0.22, color, lw);
            c.fill_circle(cx, cy + s * 0.48, lw * 0.64, color);
        }
        Icon::Wind => {
            let l = lw * 0.9;
            c.line(
                cx - s * 0.9,
                cy - s * 0.42,
                cx + s * 0.35,
                cy - s * 0.42,
                color,
                l,
            );
            c.line(cx - s * 0.58, cy, cx + s * 0.78, cy, color, l);
            c.line(
                cx - s * 0.9,
                cy + s * 0.42,
                cx + s * 0.22,
                cy + s * 0.42,
                color,
                l,
            );
            c.stroke_circle(cx + s * 0.35, cy - s * 0.62, s * 0.2, color, l);
            c.stroke_circle(cx + s * 0.78, cy - s * 0.2, s * 0.2, color, l);
            c.stroke_circle(cx + s * 0.22, cy + s * 0.62, s * 0.2, color, l);
        }
        Icon::Moon => {
            let pts = vec![
                p(0.42, -0.72),
                p(0.02, -0.52),
                p(-0.26, -0.16),
                p(-0.3, 0.22),
                p(-0.06, 0.6),
                p(0.36, 0.72),
                p(0.02, 0.82),
                p(-0.56, 0.66),
                p(-0.82, 0.22),
                p(-0.78, -0.26),
                p(-0.5, -0.62),
            ];
            c.fill_polygon(&pts, a(color, 70));
            stroke(pts);
        }
        Icon::Wave => {
            let w1: Vec<Point> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    p(
                        -0.9 + 1.8 * t,
                        -0.25 + (t * std::f32::consts::TAU).sin() * 0.28,
                    )
                })
                .collect();
            let w2: Vec<Point> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    p(
                        -0.9 + 1.8 * t,
                        0.38 + (t * std::f32::consts::TAU + 1.6).sin() * 0.24,
                    )
                })
                .collect();
            c.spline(&w1, color, lw);
            c.spline(&w2, a(color, 150), lw * 0.8);
        }
    }
}
