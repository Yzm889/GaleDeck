use super::super::app::{App, Hit, Page};
use super::super::gdi::{mix, rgb, Canvas, Point};
use super::super::theme::*;
use super::{
    cpu_temp_of, duty_of, effective_scenario, fan_rpm_of, gpu_temp_of, header_status, page_header,
    Area,
};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let compact = area.h < 690.0 || area.w < 960.0;
    let hh = page_header(
        app,
        c,
        &area,
        "性能总览",
        "实时掌握热状态、风扇响应与性能场景",
        compact,
    );
    let mock = app.snap.caps.is_simulated();
    header_status(
        app,
        c,
        &area,
        if mock {
            "模拟遥测 · 不写入硬件"
        } else {
            "实时遥测 · 硬件已连接"
        },
        if mock { CYAN } else { LIME },
        0.0,
        area.y - 2.0,
    );

    let gap = if compact { 12.0 } else { 16.0 };
    let mode_y = area.y + hh;
    let mode_h = if compact { 102.0 } else { 112.0 };
    draw_scenario_rail(app, c, area.x, mode_y, area.w, mode_h, gap);

    let bottom_h = if compact { 132.0 } else { 144.0 };
    let main_y = mode_y + mode_h + gap;
    let main_h = (area.y + area.h - main_y - bottom_h - gap).max(250.0);
    let hero_w = if area.w < 1000.0 { 312.0 } else { 352.0 };
    draw_hero(app, c, area.x, main_y, hero_w, main_h, compact);
    draw_trend_card(
        app,
        c,
        area.x + hero_w + gap,
        main_y,
        area.w - hero_w - gap,
        main_h,
        compact,
    );

    let bottom_y = main_y + main_h + gap;
    let hardware_w = ((area.w - gap) * 0.65).floor();
    draw_hardware_strip(app, c, area.x, bottom_y, hardware_w, bottom_h);
    draw_automation_strip(
        app,
        c,
        area.x + hardware_w + gap,
        bottom_y,
        area.w - hardware_w - gap,
        bottom_h,
    );
}

fn draw_scenario_rail(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, gap: f32) {
    let item_gap = if w < 960.0 { 9.0 } else { 12.0 };
    let cw = (w - item_gap * 4.0) / 5.0;
    let active = effective_scenario(&app.snap);
    let auto_on = app.snap.auto_enabled;
    let descriptions = ["低噪办公", "日常均衡", "极限散热", "自动升降", "双扇定速"];
    for (idx, id) in ScenarioId::ALL.iter().enumerate() {
        let bx = x + idx as f32 * (cw + item_gap);
        let meta = scenario_meta(*id);
        let hit = Hit::Scenario(*id);
        let is_auto_card = *id == ScenarioId::Smart;
        // In Auto the 自动 card stays highlighted while the header shows the
        // concrete budget currently executing (安静/均衡/G).
        let is_active = if auto_on {
            is_auto_card
        } else {
            active == Some(*id)
        };
        let auto_selected = auto_on && !is_auto_card && active == Some(*id);
        let hovered = app.hover == Some(hit);
        let bg = if is_active {
            mix(PANEL, meta.accent, 0.09)
        } else if hovered {
            PANEL_2
        } else {
            PANEL
        };
        c.fill_round(bx, y, cw, h, RADIUS_CARD, bg);
        c.stroke_round(
            bx + 0.5,
            y + 0.5,
            cw - 1.0,
            h - 1.0,
            RADIUS_CARD,
            if is_active {
                a(meta.accent, 190)
            } else if hovered {
                a(meta.accent, 110)
            } else {
                BORDER
            },
            if is_active { 1.25 } else { 1.0 },
        );
        if is_active {
            c.fill_round(bx + 20.0, y + 1.0, cw - 40.0, 2.0, 1.0, meta.accent);
        }
        badge(
            c,
            bx + 27.0,
            y + 31.0,
            32.0,
            if is_active || hovered {
                meta.accent
            } else {
                MUTED
            },
            meta.icon,
        );
        c.text(id.name(), bx + 49.0, y + 17.0, 15.5, TEXT, true, SANS, LEFT);
        if cw > 174.0 {
            c.text(
                meta.english,
                bx + 49.0,
                y + 39.0,
                8.4,
                if is_active { meta.accent } else { DIM },
                true,
                NUM,
                LEFT,
            );
        }
        c.text(
            descriptions[idx],
            bx + 16.0,
            y + h - 38.0,
            11.0,
            if is_active { TEXT_2 } else { MUTED },
            false,
            SANS,
            LEFT,
        );
        if is_active {
            dot(c, bx + cw - 35.0, y + h - 17.0, 3.0, meta.accent);
            c.text(
                if is_auto_card {
                    "自动中"
                } else {
                    "运行中"
                },
                bx + cw - 14.0,
                y + h - 24.0,
                9.8,
                meta.accent,
                true,
                SANS,
                RIGHT,
            );
        } else if auto_selected {
            dot(c, bx + cw - 47.0, y + h - 17.0, 2.6, a(meta.accent, 190));
            c.text(
                "自动选用",
                bx + cw - 14.0,
                y + h - 24.0,
                9.8,
                meta.accent,
                true,
                SANS,
                RIGHT,
            );
        } else {
            c.text(
                if hovered {
                    "点击启用 →"
                } else {
                    "切换 →"
                },
                bx + cw - 14.0,
                y + h - 24.0,
                9.8,
                if hovered { meta.accent } else { DIM },
                false,
                SANS,
                RIGHT,
            );
        }
        app.region(bx, y, cw, h, hit);
    }
    let _ = gap;
}

fn draw_hero(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    let active = effective_scenario(&app.snap);
    let title = active.map(|id| id.name()).unwrap_or("固件自管");
    let meta = active.map(scenario_meta).unwrap_or(ScenarioMeta {
        id: ScenarioId::Balanced,
        accent: BLUE,
        soft: PANEL_2,
        deep: PANEL,
        english: "FIRMWARE AUTO",
        index: "--",
        icon: Icon::Shield,
    });
    c.fill_round_v(
        x,
        y,
        w,
        h,
        RADIUS_CARD,
        mix(PANEL, meta.accent, 0.075),
        PANEL,
    );
    c.stroke_round(
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        RADIUS_CARD,
        a(meta.accent, 120),
        1.0,
    );

    badge(c, x + 34.0, y + 35.0, 36.0, meta.accent, meta.icon);
    c.text(
        "当前性能场景",
        x + 60.0,
        y + 14.0,
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.text(title, x + 60.0, y + 32.0, 23.0, TEXT, true, SANS, LEFT);
    let state = if app.snap.auto_enabled {
        "自动策略 · 手动选择即锁定".to_string()
    } else if let Some(smart) = &app.snap.smart {
        if smart.performance {
            "智能闭环 · 高性能档".into()
        } else {
            "智能闭环 · 日常档".into()
        }
    } else {
        fan_mode_name(app.snap.fan_mode).to_string()
    };
    c.text(
        &state,
        x + 60.0,
        y + 62.0,
        10.3,
        meta.accent,
        false,
        SANS,
        LEFT,
    );

    let gauge_y = y + if compact { h * 0.54 } else { h * 0.47 };
    let radius = if compact { 45.0 } else { 57.0 };
    draw_temp_gauge(
        c,
        x + w * 0.27,
        gauge_y,
        radius,
        cpu_temp_of(&app.snap),
        "CPU 温度",
        LIME,
    );
    draw_temp_gauge(
        c,
        x + w * 0.73,
        gauge_y,
        radius,
        gpu_temp_of(&app.snap),
        "GPU 温度",
        CYAN,
    );

    let footer_y = y + h - 68.0;
    divider(c, x + 20.0, footer_y, w - 40.0);
    let cpu_rpm = fan_rpm_of(&app.snap, 0);
    let gpu_rpm = fan_rpm_of(&app.snap, 1);
    let cpu_rpm_num = cpu_rpm.unwrap_or(0);
    let gpu_rpm_num = gpu_rpm.unwrap_or(0);
    let fan_r = if compact { 11.5 } else { 12.5 };
    let fan_cy = footer_y + 35.0;
    draw_fan(
        c,
        x + 33.0,
        fan_cy,
        fan_r,
        LIME,
        cpu_rpm_num,
        app.fan_spin_deg(cpu_rpm_num, 0),
    );
    c.text(
        "CPU 风扇",
        x + 55.0,
        footer_y + 13.0,
        10.3,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.text(
        &format!("{} RPM", fmt_rpm(cpu_rpm)),
        x + 55.0,
        footer_y + 31.0,
        15.0,
        TEXT_2,
        true,
        NUM,
        LEFT,
    );
    draw_fan(
        c,
        x + w - 33.0,
        fan_cy,
        fan_r,
        CYAN,
        gpu_rpm_num,
        app.fan_spin_deg(gpu_rpm_num, 1),
    );
    c.text(
        "GPU 风扇",
        x + w - 55.0,
        footer_y + 13.0,
        10.3,
        MUTED,
        false,
        SANS,
        RIGHT,
    );
    c.text(
        &format!("{} RPM", fmt_rpm(gpu_rpm)),
        x + w - 55.0,
        footer_y + 31.0,
        15.0,
        TEXT_2,
        true,
        NUM,
        RIGHT,
    );
}

/// Small rotating fan glyph. Blades are four lightweight polygons; reduced
/// motion (or a stopped fan) leaves them static, and angular speed follows RPM.
fn draw_fan(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32, rpm: u32, angle_deg: f32) {
    let active = rpm >= 100;
    let blade_color = if active { a(color, 210) } else { a(color, 105) };
    c.fill_circle(cx, cy, r, mix(PANEL, color, 0.08));
    c.stroke_circle(cx, cy, r, a(color, if active { 140 } else { 80 }), 1.2);
    let base = angle_deg.to_radians();
    for k in 0..4 {
        let a0 = base + k as f32 * std::f32::consts::FRAC_PI_2;
        let tip = a0;
        let left = a0 - 0.55;
        let right = a0 + 0.55;
        let hub_r = r * 0.22;
        let mid_r = r * 0.55;
        let tip_r = r * 0.86;
        let pts = [
            Point::new(cx + hub_r * left.cos(), cy + hub_r * left.sin()),
            Point::new(cx + mid_r * left.cos(), cy + mid_r * left.sin()),
            Point::new(cx + tip_r * tip.cos(), cy + tip_r * tip.sin()),
            Point::new(cx + mid_r * right.cos(), cy + mid_r * right.sin()),
            Point::new(cx + hub_r * right.cos(), cy + hub_r * right.sin()),
        ];
        c.fill_polygon(&pts, blade_color);
    }
    c.fill_circle(cx, cy, r * 0.26, PANEL);
    c.stroke_circle(cx, cy, r * 0.26, a(color, 190), 1.1);
    c.fill_circle(cx, cy, r * 0.11, color);
}

fn draw_temp_gauge(
    c: &mut Canvas,
    cx: f32,
    cy: f32,
    r: f32,
    value: Option<f32>,
    label: &str,
    accent: u32,
) {
    let color = value.map(temp_accent).unwrap_or(accent);
    let frac = value
        .map(|v| ((v - 25.0) / 75.0).clamp(0.0, 1.0))
        .unwrap_or(0.0);
    c.arc(cx, cy, r, 135.0, 270.0, rgb(43, 53, 62), 8.0, true);
    if frac > 0.002 {
        c.arc(cx, cy, r, 135.0, 270.0 * frac, a(color, 45), 15.0, true);
        c.arc(cx, cy, r, 135.0, 270.0 * frac, color, 8.0, true);
    }
    for i in 0..=10 {
        let angle = (135.0 + i as f32 * 27.0).to_radians();
        let inner = r + 10.0;
        let outer = r + if i % 5 == 0 { 16.0 } else { 13.0 };
        c.line(
            cx + inner * angle.cos(),
            cy + inner * angle.sin(),
            cx + outer * angle.cos(),
            cy + outer * angle.sin(),
            a(accent, if i % 5 == 0 { 95 } else { 45 }),
            1.0,
        );
    }
    c.text(label, cx, cy - r - 32.0, 11.0, MUTED, false, SANS, CENTER);
    let text = fmt_temp(value);
    let size = if r < 52.0 { 34.0 } else { 39.0 };
    let number_w = c.measure(&text, size, true, NUM);
    let unit_w = c.measure("°C", 11.5, true, NUM);
    let start = cx - (number_w + unit_w + 3.0) / 2.0;
    c.text(&text, start, cy - size * 0.64, size, TEXT, true, NUM, LEFT);
    c.text(
        "°C",
        start + number_w + 3.0,
        cy + 1.0,
        11.5,
        MUTED,
        true,
        NUM,
        LEFT,
    );
    c.text(
        match value {
            Some(v) if v >= 86.0 => "高温",
            Some(v) if v >= 76.0 => "偏热",
            Some(_) => "正常",
            None => "无数据",
        },
        cx,
        cy + r * 0.42,
        10.0,
        color,
        false,
        SANS,
        CENTER,
    );
}

fn draw_trend_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    c.text("实时趋势", x + 22.0, y + 14.0, 17.5, TEXT, true, SANS, LEFT);

    let tabs = [("温度", 54.0), ("风扇转速", 76.0), ("负载", 54.0)];
    let total = tabs.iter().map(|t| t.1).sum::<f32>() + 6.0;
    let mut tx = x + w - 18.0 - total;
    let ty = y + 11.0;
    c.fill_round(tx, ty, total, 32.0, 10.0, INSET);
    c.stroke_round(tx + 0.5, ty + 0.5, total - 1.0, 31.0, 10.0, BORDER, 1.0);
    for (idx, (label, tw)) in tabs.iter().enumerate() {
        let hit = Hit::ChartTab(idx as u8);
        let active = app.chart_tab == idx as u8;
        let hovered = app.hover == Some(hit);
        if active {
            c.fill_round(tx + 3.0, ty + 3.0, *tw, 26.0, 8.0, a(LIME, 30));
        } else if hovered {
            c.fill_round(tx + 3.0, ty + 3.0, *tw, 26.0, 8.0, PANEL_2);
        }
        c.text(
            label,
            tx + 3.0 + tw / 2.0,
            ty + 8.0,
            10.8,
            if active {
                LIME
            } else if hovered {
                TEXT
            } else {
                MUTED
            },
            active,
            SANS,
            CENTER,
        );
        app.region(tx, ty, *tw, 32.0, hit);
        tx += tw;
    }

    let latest = app.history.back();
    let (cpu_now, gpu_now) = match app.chart_tab {
        0 => (
            latest
                .and_then(|p| p.cpu_temp)
                .map(|v| format!("{v:.0}°C"))
                .unwrap_or("--".into()),
            latest
                .and_then(|p| p.gpu_temp)
                .map(|v| format!("{v:.0}°C"))
                .unwrap_or("--".into()),
        ),
        1 => (
            latest
                .and_then(|p| p.fan_rpms.first())
                .map(|v| format!("{v} RPM"))
                .unwrap_or("--".into()),
            latest
                .and_then(|p| p.fan_rpms.get(1))
                .map(|v| format!("{v} RPM"))
                .unwrap_or("--".into()),
        ),
        _ => (
            latest
                .map(|p| format!("{:.0}%", p.cpu_usage))
                .unwrap_or("--".into()),
            latest
                .and_then(|p| p.gpu_util)
                .map(|v| format!("{v:.0}%"))
                .unwrap_or("--".into()),
        ),
    };
    let legend_y = y + 48.0;
    dot(c, x + 26.0, legend_y + 7.0, 3.0, LIME);
    c.text("CPU", x + 36.0, legend_y, 10.2, MUTED, true, NUM, LEFT);
    c.text(
        &cpu_now,
        x + 69.0,
        legend_y - 1.0,
        11.2,
        TEXT_2,
        true,
        NUM,
        LEFT,
    );
    dot(c, x + 157.0, legend_y + 7.0, 3.0, CYAN);
    c.text("GPU", x + 167.0, legend_y, 10.2, MUTED, true, NUM, LEFT);
    c.text(
        &gpu_now,
        x + 203.0,
        legend_y - 1.0,
        11.2,
        TEXT_2,
        true,
        NUM,
        LEFT,
    );
    c.text(
        "最近 90 次采样",
        x + w - 20.0,
        legend_y,
        9.5,
        DIM,
        false,
        SANS,
        RIGHT,
    );

    let bg = Area {
        x: x + 14.0,
        y: y + 70.0,
        w: w - 28.0,
        h: (h - 84.0).max(80.0),
    };
    c.fill_round(bg.x, bg.y, bg.w, bg.h, RADIUS_CONTROL, INSET);
    let plot = Area {
        x: bg.x + 46.0,
        y: bg.y + 12.0,
        w: bg.w - 62.0,
        h: (bg.h - 37.0).max(40.0),
    };
    let mut samples: Vec<HistoryPoint> = app.history.iter().rev().take(90).cloned().collect();
    samples.reverse();
    draw_telemetry_plot(c, &plot, &samples, app.chart_tab, 90);
    let _ = compact;
}

fn draw_hardware_strip(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    card(c, x, y, w, h, 8.0);
    c.text("实时硬件", x + 20.0, y + 12.0, 13.5, TEXT, true, SANS, LEFT);
    dot(c, x + w - 58.0, y + 20.0, 2.8, LIME);
    c.text("LIVE", x + w - 18.0, y + 13.0, 9.0, DIM, true, NUM, RIGHT);
    let gpu_power = app.snap.system.gpu.as_ref().and_then(|g| g.power_w);
    let gpu_util = app.snap.system.gpu.as_ref().and_then(|g| g.util_pct);
    let items = [
        (
            "处理器负载",
            format!("{:.0}%", app.snap.system.cpu_usage_pct),
            "CPU USAGE".into(),
            LIME,
        ),
        (
            "独显功耗",
            gpu_power
                .map(|v| format!("{v:.1} W"))
                .unwrap_or("--".into()),
            gpu_util
                .map(|v| format!("GPU 负载 {v:.0}%"))
                .unwrap_or("GPU POWER".into()),
            CYAN,
        ),
        (
            "CPU 风扇",
            format!("{} RPM", fmt_rpm(fan_rpm_of(&app.snap, 0))),
            duty_of(&app.snap, 0)
                .map(|v| format!("目标占空比 {v}%"))
                .unwrap_or("等待转速".into()),
            LIME,
        ),
        (
            "GPU 风扇",
            format!("{} RPM", fmt_rpm(fan_rpm_of(&app.snap, 1))),
            duty_of(&app.snap, 1)
                .map(|v| format!("目标占空比 {v}%"))
                .unwrap_or("等待转速".into()),
            CYAN,
        ),
    ];
    let col_w = w / 4.0;
    for (idx, (label, value, sub, accent)) in items.iter().enumerate() {
        let ix = x + idx as f32 * col_w;
        if idx > 0 {
            c.fill_rect(ix, y + 43.0, 1.0, h - 57.0, a(BORDER, 120));
        }
        c.text(label, ix + 18.0, y + 43.0, 10.6, MUTED, false, SANS, LEFT);
        let value_size = if col_w < 145.0 { 18.0 } else { 21.0 };
        c.text(
            value,
            ix + 18.0,
            y + 64.0,
            value_size,
            TEXT,
            true,
            NUM,
            LEFT,
        );
        c.text(
            sub,
            ix + 18.0,
            y + h - 29.0,
            9.7,
            *accent,
            false,
            SANS,
            LEFT,
        );
    }
}

fn draw_automation_strip(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    card(c, x, y, w, h, 8.0);
    app.region(x, y, w, h, Hit::Nav(Page::Rules));
    c.text("自动模式", x + 20.0, y + 12.0, 13.5, TEXT, true, SANS, LEFT);
    toggle(c, x + w - 64.0, y + 10.0, app.snap.auto_enabled, LIME);
    app.region(x + w - 72.0, y + 6.0, 62.0, 36.0, Hit::AutoMain);
    c.text(
        if app.snap.auto_enabled {
            "按上下文自动切换场景"
        } else {
            "当前由你手动控制"
        },
        x + 20.0,
        y + 36.0,
        10.2,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    divider(c, x + 20.0, y + 57.0, w - 40.0);
    let half = (w - 40.0) / 2.0;
    for (idx, (label, hit, on)) in [
        ("游戏 → G", Hit::AutoGame, app.snap.auto_game),
        ("离电 → 安静", Hit::AutoBattery, app.snap.auto_battery),
    ]
    .iter()
    .enumerate()
    {
        let ix = x + 20.0 + idx as f32 * half;
        c.text(label, ix, y + 69.0, 10.8, TEXT_2, true, SANS, LEFT);
        toggle(c, ix, y + 91.0, *on, LIME);
        app.region(ix - 4.0, y + 65.0, half - 4.0, 53.0, *hit);
    }
    c.text(
        "管理规则与预设 →",
        x + w - 18.0,
        if h < 138.0 { y + 38.0 } else { y + h - 23.0 },
        9.8,
        LIME,
        false,
        SANS,
        RIGHT,
    );
}

// ---------- telemetry plotting ----------

fn tab_val(p: &HistoryPoint, tab: u8, idx: usize) -> Option<f32> {
    match tab {
        0 => {
            if idx == 0 {
                p.cpu_temp
            } else {
                p.gpu_temp
            }
        }
        1 => p.fan_rpms.get(idx).map(|v| *v as f32),
        _ => {
            if idx == 0 {
                Some(p.cpu_usage)
            } else {
                p.gpu_util
            }
        }
    }
}

fn chart_range(tab: u8, samples: &[HistoryPoint]) -> (f32, f32) {
    match tab {
        0 => (30.0, 100.0),
        1 => {
            let mut max = 0.0f32;
            for p in samples {
                for v in &p.fan_rpms {
                    max = max.max(*v as f32);
                }
            }
            (0.0, ((max * 1.10 / 500.0).ceil() * 500.0).max(3000.0))
        }
        _ => (0.0, 100.0),
    }
}

pub(crate) fn draw_telemetry_plot(
    c: &mut Canvas,
    plot: &Area,
    samples: &[HistoryPoint],
    tab: u8,
    _max_points: usize,
) {
    let (px, py, pw, ph) = (plot.x, plot.y, plot.w.max(10.0), plot.h.max(10.0));
    if samples.is_empty() {
        c.text(
            "正在采集遥测数据…",
            px + pw / 2.0,
            py + ph / 2.0 - 8.0,
            12.0,
            MUTED,
            false,
            SANS,
            CENTER,
        );
        return;
    }
    let n = samples.len();
    let (lo, hi) = chart_range(tab, samples);
    let map_y = |v: f32| py + ph * (1.0 - ((v - lo) / (hi - lo)).clamp(0.0, 1.0));
    let x_at = |i: usize| {
        if n <= 1 {
            px + pw
        } else {
            px + pw * i as f32 / (n - 1) as f32
        }
    };
    let ticks: Vec<f32> = if tab == 0 {
        vec![100.0, 80.0, 60.0, 40.0]
    } else if tab == 1 {
        [1.0f32, 0.75, 0.5, 0.25, 0.0]
            .iter()
            .map(|f| (lo + (hi - lo) * f).round())
            .collect()
    } else {
        vec![100.0, 75.0, 50.0, 25.0, 0.0]
    };
    for value in ticks {
        let yy = map_y(value);
        c.line(px, yy, px + pw, yy, a(BORDER, 120), 1.0);
        c.text(
            &format!("{value:.0}"),
            px - 8.0,
            yy - 6.0,
            9.2,
            DIM,
            false,
            NUM,
            RIGHT,
        );
    }
    for i in 0..=4 {
        let xx = px + pw * i as f32 / 4.0;
        c.line(xx, py, xx, py + ph, a(MUTED, 18), 1.0);
    }
    c.line(px, py + ph, px + pw, py + ph, BORDER_2, 1.0);

    c.clip_rect(px - 2.0, py - 8.0, pw + 4.0, ph + 16.0);
    for (which, accent) in [LIME, CYAN].iter().enumerate() {
        let mut segments: Vec<Vec<Point>> = Vec::new();
        let mut current = Vec::new();
        for (i, point) in samples.iter().enumerate() {
            if let Some(value) = tab_val(point, tab, which) {
                current.push(Point::new(x_at(i), map_y(value)));
            } else if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }
        for segment in &segments {
            if segment.len() >= 2 {
                if which == 0 {
                    c.fill_area(segment, py + ph, a(*accent, 45), a(*accent, 2));
                }
                c.spline(segment, *accent, if which == 0 { 2.3 } else { 1.9 });
            }
        }
        if let Some(value) = tab_val(&samples[n - 1], tab, which) {
            let ex = x_at(n - 1);
            let ey = map_y(value);
            c.fill_circle(ex, ey, 6.0, a(*accent, 50));
            c.fill_circle(ex, ey, 3.2, *accent);
        }
    }
    c.reset_clip();
    if n >= 2 {
        if let Some(first) = samples.first() {
            c.text(
                &first.sample_time,
                px,
                py + ph + 8.0,
                9.2,
                DIM,
                false,
                NUM,
                LEFT,
            );
        }
    }
    if let Some(last) = samples.last() {
        c.text(
            &last.sample_time,
            px + pw,
            py + ph + 8.0,
            9.2,
            DIM,
            false,
            NUM,
            RIGHT,
        );
    }
}
