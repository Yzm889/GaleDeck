use super::super::app::{App, Hit, SliderId};
use super::super::gdi::{rgb, Canvas, Point};
use super::super::theme::*;
use super::{duty_of, fan_rpm_of, header_status, max_temp_of, page_header, Area};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let ch = area.h;
    let compact = ch < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "散热工坊",
        "智能闭环 · 手动定速 · 随时的固件回退",
        compact,
    );
    let mode = app.snap.fan_mode;
    let mode_col = fan_mode_accent(mode);
    let (status_text, status_col) = if mode == FanMode::Extreme {
        if app.snap.fan_verified {
            ("G 100%直驱 · 双扇提速已核验".to_string(), LIME)
        } else if app.snap.fan_alert.is_some() {
            ("G 直驱 · RPM反馈低于预期".to_string(), RED)
        } else {
            ("G 100%直驱 · 等待 RPM 反馈".to_string(), ORANGE)
        }
    } else if mode == FanMode::Adaptive {
        if let Some(s) = &app.snap.smart {
            (
                format!(
                    "智能闭环 · {:.0}% 负载 · {}",
                    s.load_pct,
                    if s.performance {
                        "高性能档"
                    } else {
                        "日常档"
                    }
                ),
                LIME,
            )
        } else {
            ("智能闭环 · 正在采样".to_string(), LIME)
        }
    } else {
        (format!("当前 · {}", fan_mode_name(mode)), mode_col)
    };
    header_status(app, c, &area, &status_text, status_col, 0.0, area.y - 2.0);

    let gap = if compact { 12.0 } else { 18.0 };
    let top_y = area.y + hh;
    let mode_h = if compact { 84.0 } else { 96.0 };
    draw_mode_bar(app, c, area.x, top_y, area.w, mode_h);

    let mut body_y = top_y + mode_h + gap;
    if mode == FanMode::Extreme {
        if let Some(alert) = app.snap.fan_alert.clone() {
            let ay = top_y + mode_h + 6.0;
            c.fill_round(area.x, ay, area.w, 30.0, RADIUS_CONTROL, a(RED, 25));
            c.stroke_round(
                area.x + 0.5,
                ay + 0.5,
                area.w - 1.0,
                29.0,
                RADIUS_CONTROL,
                a(RED, 105),
                1.0,
            );
            icon(c, area.x + 20.0, ay + 15.0, 6.0, RED, Icon::Warning);
            let shown = fit_alert(c, &alert, 10.6, area.w - 58.0);
            c.text(
                &shown,
                area.x + 37.0,
                ay + 8.0,
                10.6,
                rgb(234, 178, 182),
                false,
                SANS,
                LEFT,
            );
            body_y += 34.0;
        }
    }
    let body_h = (area.y + area.h - body_y).max(360.0);
    let left_w = (area.w * 0.61).floor();
    let right_x = area.x + left_w + gap;
    let right_w = area.w - left_w - gap;
    draw_curve_card(app, c, area.x, body_y, left_w, body_h, compact);

    let fan_h: f32 = if compact { 160.0 } else { 210.0 };
    let fan_h = fan_h.min((body_h * 0.48).max(150.0));
    let manual_y = body_y + fan_h + gap;
    let manual_h = (body_h - fan_h - gap).max(240.0);
    draw_fans_card(app, c, right_x, body_y, right_w, fan_h, compact);
    draw_manual_card(app, c, right_x, manual_y, right_w, manual_h, compact);
}

fn fit_alert(c: &mut Canvas, text: &str, size: f32, max_w: f32) -> String {
    if c.measure(text, size, false, SANS) <= max_w {
        return text.to_string();
    }
    let mut out: Vec<char> = text.chars().collect();
    while !out.is_empty()
        && c.measure(&out.iter().collect::<String>(), size, false, SANS) > max_w - 12.0
    {
        out.pop();
    }
    out.pop();
    format!("{}…", out.into_iter().collect::<String>())
}

fn fan_mode_accent(mode: FanMode) -> u32 {
    let _ = mode;
    LIME
}

fn draw_mode_bar(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    card(c, x, y, w, h, 8.0);
    let modes = [
        (FanMode::Firmware, "固件托管", Icon::Shield, LIME),
        (FanMode::Adaptive, "智能闭环", Icon::Wave, LIME),
        (FanMode::Manual, "手动定速", Icon::Sliders, LIME),
        (FanMode::Extreme, "G 模式满转", Icon::Bolt, LIME),
    ];
    let pad = 6.0;
    let gap = 8.0;
    let count = modes.len() as f32;
    let iw = (w - pad * 2.0 - gap * (count - 1.0)) / count;
    let ih = h - pad * 2.0;
    let current = app.snap.fan_mode;
    for (i, (mode, label, ic, accent)) in modes.iter().enumerate() {
        let bx = x + pad + i as f32 * (iw + gap);
        let by = y + pad;
        let hit = Hit::FanMode(*mode);
        let active = current == *mode;
        let hovered = app.hover == Some(hit);
        if active {
            c.fill_round(bx, by, iw, ih, 13.0, a(*accent, 20));
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                iw - 1.0,
                ih - 1.0,
                13.0,
                a(*accent, 145),
                1.2,
            );
            c.fill_round(bx, by + 12.0, 3.0, ih - 24.0, 1.5, *accent);
        } else if hovered {
            c.fill_round(bx, by, iw, ih, 13.0, PANEL_2);
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                iw - 1.0,
                ih - 1.0,
                13.0,
                a(*accent, 75),
                1.0,
            );
        }
        let icon_col = if active || hovered {
            *accent
        } else {
            rgb(143, 157, 169)
        };
        badge(c, bx + 34.0, by + ih / 2.0, 36.0, icon_col, *ic);
        c.text(
            label,
            bx + 62.0,
            by + ih / 2.0 - 21.0,
            14.0,
            if active {
                TEXT
            } else if hovered {
                TEXT
            } else {
                TEXT_2
            },
            true,
            SANS,
            LEFT,
        );
        c.text(
            fan_mode_desc(*mode),
            bx + 62.0,
            by + ih / 2.0 + 1.0,
            10.2,
            if active { TEXT_2 } else { MUTED },
            false,
            SANS,
            LEFT,
        );
        if active {
            dot(c, bx + iw - 22.0, by + ih / 2.0, 3.4, *accent);
        }
        app.region(bx, by, iw, ih, hit);
    }
}

fn map_x(t: f32, px: f32, pw: f32) -> f32 {
    px + (t - 35.0) / 65.0 * pw
}

fn map_y(d: f32, py: f32, ph: f32) -> f32 {
    py + ph * (1.0 - d.clamp(0.0, 100.0) / 100.0)
}

fn curve_duty_at(curve: &[u8], temp: f32) -> f32 {
    let n = CURVE_TEMPS.len().min(curve.len());
    if n == 0 {
        return 0.0;
    }
    if temp <= CURVE_TEMPS[0] {
        return curve[0] as f32;
    }
    for i in 0..n.saturating_sub(1) {
        let (t0, t1) = (CURVE_TEMPS[i], CURVE_TEMPS[i + 1]);
        if temp <= t1 {
            let f = ((temp - t0) / (t1 - t0)).clamp(0.0, 1.0);
            return curve[i] as f32 + (curve[i + 1] as f32 - curve[i] as f32) * f;
        }
    }
    curve[n - 1] as f32
}

fn draw_curve_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "智能温控曲线",
        x + 24.0,
        y + (if compact { 13.0 } else { 16.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "六个节点构成温度下限；智能模式再叠加负载前馈，提前增风",
        x + 24.0,
        y + (if compact { 36.0 } else { 42.0 }),
        11.0,
        MUTED,
        false,
        SANS,
        LEFT,
    );

    // Preset chips move below the subtitle when the curve card is narrow.
    let presets = curve_presets();
    let stack_presets = w < 620.0;
    let mut bx = if stack_presets {
        x + 24.0
    } else {
        x + w - 24.0 - (60.0 * 3.0 + 6.0 * 2.0)
    };
    let by = y + if stack_presets {
        60.0
    } else if compact {
        12.0
    } else {
        16.0
    };
    let active_curve = app.curve_draft.clone();
    for (i, (name, duties)) in presets.iter().enumerate() {
        let hit = Hit::CurvePreset(i as u8);
        let active = active_curve.as_slice() == duties.as_slice();
        let hovered = app.hover == Some(hit);
        if active {
            c.fill_round(bx, by, 60.0, 30.0, 9.0, a(LIME, 26));
            c.stroke_round(bx + 0.5, by + 0.5, 59.0, 29.0, 9.0, a(LIME, 140), 1.0);
        } else {
            c.fill_round(
                bx,
                by,
                60.0,
                30.0,
                9.0,
                if hovered { rgb(31, 37, 44) } else { PANEL_2 },
            );
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                59.0,
                29.0,
                9.0,
                if hovered { a(LIME, 90) } else { BORDER_2 },
                1.0,
            );
        }
        c.text(
            name,
            bx + 30.0,
            by + 7.0,
            11.8,
            if active { LIME } else { TEXT_2 },
            active,
            SANS,
            CENTER,
        );
        app.region(bx, by, 60.0, 30.0, hit);
        bx += 66.0;
    }

    let plot_x = x + 64.0;
    let plot_y = y + if stack_presets {
        112.0
    } else if compact {
        86.0
    } else {
        98.0
    };
    let plot_w = w - 64.0 - 30.0;
    let bottom_reserve = if compact { 106.0 } else { 114.0 };
    let plot_h = (h - (plot_y - y) - bottom_reserve).max(160.0);
    app.curve_plot = Some((plot_x, plot_y, plot_w, plot_h));

    // Plot well
    let bg_x = x + 22.0;
    let bg_y = plot_y - 14.0;
    let bg_w = w - 44.0;
    let bg_h = plot_h + 46.0;
    c.fill_round(bg_x, bg_y, bg_w, bg_h, 12.0, INSET);
    c.stroke_round(
        bg_x + 0.5,
        bg_y + 0.5,
        bg_w - 1.0,
        bg_h - 1.0,
        12.0,
        rgb(25, 31, 37),
        1.0,
    );

    // horizontal duty grid
    for d in [0.0_f32, 20.0, 40.0, 60.0, 80.0, 100.0] {
        let yy = map_y(d, plot_y, plot_h);
        c.line(
            plot_x,
            yy,
            plot_x + plot_w,
            yy,
            if d == 0.0 {
                rgb(48, 56, 65)
            } else {
                rgb(31, 37, 44)
            },
            1.0,
        );
        c.text(
            &format!("{d:.0}%"),
            plot_x - 10.0,
            yy - 6.5,
            9.5,
            DIM,
            false,
            NUM,
            RIGHT,
        );
    }
    // vertical temperature grid at the six node temperatures
    for (i, t) in CURVE_TEMPS.iter().enumerate() {
        let xx = map_x(*t, plot_x, plot_w);
        c.line(xx, plot_y, xx, plot_y + plot_h, rgb(31, 37, 44), 1.0);
        if i == CURVE_TEMPS.len() - 1 {
            c.text(
                &format!("{t:.0}°"),
                xx,
                plot_y + plot_h + 10.0,
                9.5,
                DIM,
                false,
                NUM,
                RIGHT,
            );
        } else {
            c.text(
                &format!("{t:.0}°"),
                xx,
                plot_y + plot_h + 10.0,
                9.5,
                DIM,
                false,
                NUM,
                CENTER,
            );
        }
    }
    c.text(
        "风扇占空比",
        x + 24.0,
        plot_y - if stack_presets { 17.0 } else { 29.0 },
        9.5,
        DIM,
        false,
        SANS,
        LEFT,
    );
    c.text(
        "热区温度 °C",
        plot_x + 2.0,
        plot_y + plot_h + 27.0,
        9.5,
        DIM,
        false,
        SANS,
        LEFT,
    );

    // Failsafe marker
    let fx = map_x(FAILSAFE_TEMP_C, plot_x, plot_w);
    c.dashed_line(fx, plot_y, fx, plot_y + plot_h, a(RED, 165), 1.4);
    c.text(
        "92°C 强制满转",
        fx - 6.0,
        plot_y + plot_h - 20.0,
        9.3,
        a(RED, 220),
        true,
        SANS,
        RIGHT,
    );

    // Draft curve (clamped extensions to the plot border)
    let curve: Vec<f32> = (0..CURVE_TEMPS.len())
        .map(|i| *app.curve_draft.get(i).unwrap_or(&MIN_USER_FAN) as f32)
        .collect();
    let mut pts: Vec<Point> = Vec::new();
    pts.push(Point::new(
        map_x(35.0, plot_x, plot_w),
        map_y(curve[0], plot_y, plot_h),
    ));
    for (i, t) in CURVE_TEMPS.iter().enumerate() {
        pts.push(Point::new(
            map_x(*t, plot_x, plot_w),
            map_y(curve[i], plot_y, plot_h),
        ));
    }
    pts.push(Point::new(
        map_x(100.0, plot_x, plot_w),
        map_y(*curve.last().unwrap(), plot_y, plot_h),
    ));
    c.fill_area(&pts, plot_y + plot_h, a(LIME, 62), a(LIME, 3));
    c.spline(&pts, LIME, 2.8);

    // Live operating point
    if let Some(t) = max_temp_of(&app.snap) {
        if (32.0..108.0).contains(&t) {
            let tx = map_x(t.clamp(35.0, 100.0), plot_x, plot_w).clamp(plot_x, plot_x + plot_w);
            c.dashed_line(tx, plot_y, tx, plot_y + plot_h, a(CYAN, 120), 1.2);
            let tag = format!("当前 {t:.0}°C");
            let tw = c.measure(&tag, 9.6, true, SANS) + 16.0;
            // Node badges are painted above the live marker. Reserve the
            // top-right badge's actual width and keep the pill to the left of
            // both the live marker and that badge; only low-temperature points
            // near the left edge use the right-hand side.
            let last_duty = curve.last().copied().unwrap_or(100.0);
            let last_hx = map_x(*CURVE_TEMPS.last().unwrap(), plot_x, plot_w);
            let last_badge_w = c
                .measure(&format!("{last_duty:.0}%"), 10.2, true, NUM)
                .max(30.0)
                + 16.0;
            let left_end = (tx - 14.0).min(last_hx - last_badge_w / 2.0 - 6.0);
            let tx_label = if left_end - tw >= plot_x + 2.0 {
                left_end - tw
            } else {
                tx + 12.0
            };
            c.fill_round(tx_label, plot_y + 4.0, tw, 20.0, 6.0, rgb(23, 32, 38));
            c.stroke_round(
                tx_label + 0.5,
                plot_y + 4.5,
                tw - 1.0,
                19.0,
                6.0,
                a(CYAN, 110),
                1.0,
            );
            c.text(
                &tag,
                tx_label + 8.0,
                plot_y + 7.5,
                9.6,
                CYAN,
                true,
                SANS,
                LEFT,
            );
            let d = curve_duty_at(&app.curve_draft, t);
            let ox = map_x(t.clamp(35.0, 100.0), plot_x, plot_w).clamp(plot_x, plot_x + plot_w);
            let oy = map_y(d, plot_y, plot_h);
            c.fill_circle(ox, oy, 8.0, a(CYAN, 58));
            c.fill_circle(ox, oy, 4.2, CYAN);
            c.fill_circle(ox, oy, 1.8, rgb(17, 23, 28));
        }
    }

    // Handles on top.
    for i in 0..CURVE_TEMPS.len() {
        let duty = curve[i];
        let hx = map_x(CURVE_TEMPS[i], plot_x, plot_w);
        let hy = map_y(duty, plot_y, plot_h);
        let hit = Hit::Slider(SliderId::Curve(i));
        let active = app.hover == Some(hit) || app.drag == Some(SliderId::Curve(i));
        let r = if active { 10.0 } else { 8.0 };
        if active {
            c.fill_circle(hx, hy, r + 8.0, a(LIME, 40));
            c.stroke_circle(hx, hy, r + 4.5, a(LIME, 90), 1.3);
        } else {
            c.fill_circle(hx, hy, r + 5.0, a(LIME, 28));
        }
        c.fill_circle(hx, hy, r, LIME);
        c.fill_circle(hx, hy, r * 0.42, rgb(23, 32, 28));
        let label = format!("{duty:.0}%");
        let lw = c.measure(&label, 10.2, true, NUM).max(30.0) + 16.0;
        let lx = (hx - lw / 2.0).clamp(plot_x - 6.0, plot_x + plot_w - lw + 6.0);
        let mut ly = hy - 37.0;
        if ly < plot_y - 10.0 {
            ly = hy + 14.0;
        }
        c.fill_round(lx, ly, lw, 21.0, 7.0, rgb(23, 31, 28));
        c.stroke_round(lx + 0.5, ly + 0.5, lw - 1.0, 20.0, 7.0, a(LIME, 125), 1.0);
        c.text(
            &label,
            lx + lw / 2.0,
            ly + 3.5,
            10.2,
            LIME,
            true,
            NUM,
            CENTER,
        );
        app.region(hx - 17.0, hy - 17.0, 34.0, 34.0, hit);
    }

    // Footer actions
    let btn_h = if compact { 38.0 } else { 40.0 };
    let btn_y = y + h - if compact { 50.0 } else { 54.0 };
    let btn_w = if compact { 172.0 } else { 186.0 };
    let btn_x = x + w - 24.0 - btn_w;
    let hovered = app.hover == Some(Hit::ApplyCurve);
    button(
        c,
        btn_x,
        btn_y,
        btn_w,
        btn_h,
        "应用并启用智能",
        ButtonKind::Primary,
        hovered,
        true,
    );
    app.region(btn_x, btn_y, btn_w, btn_h, Hit::ApplyCurve);

    let ty = btn_y + (btn_h - 16.0) / 2.0;
    let dot_col = if app.snap.fan_mode == FanMode::Adaptive {
        LIME
    } else {
        MUTED
    };
    c.fill_circle(x + 30.0, ty + 8.0, 3.2, dot_col);
    let info = format!(
        "曲线方案：{}  ·  当前散热：{}",
        app.curve_name,
        fan_mode_name(app.snap.fan_mode)
    );
    let end_x = c.text(&info, x + 40.0, ty, 11.2, TEXT_2, false, SANS, LEFT);
    if app.snap.curve != app.curve_draft {
        let _ = end_x;
        let dw = c.measure("草稿未应用", 10.0, false, SANS) + 18.0;
        let dx = (end_x + 10.0).min(btn_x - dw - 8.0);
        if dx > end_x - 2.0 {
            chip(
                c,
                "草稿未应用",
                dx,
                ty - 2.0,
                ORANGE,
                a(ORANGE, 24),
                0,
                10.0,
            );
        }
    }
}

fn draw_fans_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "实时风扇",
        x + 22.0,
        y + (if compact { 11.0 } else { 15.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let live_y = y + (if compact { 16.0 } else { 21.0 });
    if app.snap.fan_mode == FanMode::Extreme {
        let (label, color) = if app.snap.fan_verified {
            ("反馈 · 双扇提速", LIME)
        } else if app.snap.fan_alert.is_some() {
            ("反馈 · 低于预期", RED)
        } else {
            ("反馈 · 核验中", ORANGE)
        };
        let tw = c.measure(label, 9.8, false, SANS);
        let tx = x + w - 85.0 - tw;
        dot(c, tx - 11.0, live_y + 8.0, 3.0, color);
        c.text(label, tx, live_y + 3.0, 9.8, color, false, SANS, LEFT);
    } else {
        dot(c, x + w - 72.0, live_y + 8.0, 3.0, LIME);
    }
    c.text("RPM", x + w - 22.0, live_y, 9.5, MUTED, true, NUM, RIGHT);
    if !compact {
        c.text(
            "固件实测转速 / 当前目标占空比",
            x + 22.0,
            y + 40.0,
            10.8,
            MUTED,
            false,
            SANS,
            LEFT,
        );
    }
    let s = &app.snap;
    let n = s
        .caps
        .fans
        .len()
        .min(2)
        .max(usize::from(!s.thermal.fans.is_empty()).min(2));
    if n == 0 {
        c.text(
            "未检测到可控风扇",
            x + w / 2.0,
            y + h / 2.0,
            12.0,
            MUTED,
            false,
            SANS,
            CENTER,
        );
        return;
    }
    let start = y + if compact { 43.0 } else { 59.0 };
    let row_h = (h - (start - y) - 6.0) / n as f32;
    let accents = [LIME, CYAN];
    for i in 0..n {
        let ry = start + i as f32 * row_h;
        let accent = accents[i];
        if i > 0 {
            c.fill_rect(x + 22.0, ry - 2.0, w - 44.0, 1.0, rgb(25, 31, 37));
        }
        let r = if compact { 16.0 } else { 18.0 };
        badge(
            c,
            x + 22.0 + r,
            ry + row_h / 2.0 - 1.0,
            if compact { 32.0 } else { 36.0 },
            accent,
            Icon::Fan,
        );
        let label = super::fan_name(s, i);
        let ly = ry + if compact { 5.0 } else { 9.0 };
        c.text(
            &label,
            x + 66.0,
            ly,
            if compact { 12.8 } else { 13.5 },
            TEXT,
            true,
            SANS,
            LEFT,
        );
        let duty = duty_of(s, i);
        let sub = match duty {
            Some(d) => format!("目标占空比 {d}%"),
            None => "目标占空比 --".into(),
        };
        c.text(
            &sub,
            x + 66.0,
            ly + (if compact { 19.0 } else { 21.0 }),
            10.2,
            MUTED,
            false,
            SANS,
            LEFT,
        );
        let rpm_s = fmt_rpm(fan_rpm_of(s, i));
        let val_y = ry + if compact { 1.0 } else { 3.0 };
        c.text(
            &rpm_s,
            x + w - 54.0,
            val_y,
            if compact { 20.5 } else { 23.0 },
            TEXT,
            true,
            NUM,
            RIGHT,
        );
        c.text(
            "RPM",
            x + w - 22.0,
            val_y + if compact { 10.0 } else { 11.0 },
            9.2,
            MUTED,
            true,
            NUM,
            RIGHT,
        );
        let bar_x = x + 66.0;
        let bar_y = ry + row_h - if compact { 11.0 } else { 14.0 };
        let bar_w = w - 66.0 - 22.0;
        progress(
            c,
            bar_x,
            bar_y,
            bar_w,
            5.5,
            duty.unwrap_or(0) as f32,
            accent,
        );
    }
}

fn draw_manual_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, _compact: bool) {
    card(c, x, y, w, h, 8.0);
    let slim = h < 360.0;
    let manual_active = app.snap.fan_mode == FanMode::Manual;
    c.text(
        "手动定速",
        x + 24.0,
        y + (if slim { 12.0 } else { 18.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        if manual_active {
            "独立设定两枚风扇；建议仅在压测或固定负载时使用"
        } else {
            "选择顶部「手动定速」后，可独立设定两枚风扇"
        },
        x + 24.0,
        y + (if slim { 36.0 } else { 44.0 }),
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );

    let btn_h = 40.0;
    let btn_y = y + h - if slim { 50.0 } else { 58.0 };
    let labels_y = [
        if slim { y + 60.0 } else { y + 88.0 },
        if slim { y + 126.0 } else { y + 168.0 },
    ];
    let accents = [LIME, CYAN];
    let ids = [SliderId::ManualCpu, SliderId::ManualGpu];
    let names = ["CPU 风扇", "GPU 风扇"];
    let track_w = w - 48.0;
    for i in 0..2 {
        let val = app.manual_draft[i];
        let by = labels_y[i];
        let accent = if manual_active { accents[i] } else { MUTED };
        c.text(
            names[i],
            x + 24.0,
            by + 4.0,
            13.2,
            if manual_active { TEXT } else { MUTED },
            true,
            SANS,
            LEFT,
        );
        let val_s = format!("{val}%");
        c.text(
            &val_s,
            x + w - 24.0,
            by - 6.0,
            24.0,
            accent,
            true,
            NUM,
            RIGHT,
        );
        let sl_y = by + 28.0;
        let hit = Hit::Slider(ids[i]);
        let hovered = manual_active && (app.hover == Some(hit) || app.drag == Some(ids[i]));
        let frac = (val.saturating_sub(MIN_USER_FAN)) as f32 / (100 - MIN_USER_FAN) as f32;
        slider(c, x + 24.0, sl_y, track_w, frac, accent, hovered);
        c.text(
            "安静 · 30%",
            x + 24.0,
            sl_y + 14.0,
            9.5,
            DIM,
            false,
            SANS,
            LEFT,
        );
        c.text(
            "全速 · 100%",
            x + w - 24.0,
            sl_y + 14.0,
            9.5,
            DIM,
            false,
            SANS,
            RIGHT,
        );
        if manual_active {
            app.region(x + 24.0, sl_y - 10.0, track_w, 28.0, hit);
        }
    }

    if !slim {
        let info_y = btn_y - 62.0;
        c.fill_round(x + 24.0, info_y, w - 48.0, 48.0, 10.0, INSET);
        c.stroke_round(
            x + 24.5,
            info_y + 0.5,
            w - 49.0,
            47.0,
            10.0,
            rgb(31, 37, 44),
            1.0,
        );
        icon(c, x + 42.0, info_y + 24.0, 8.5, ORANGE, Icon::Warning);
        let lines = c.wrap(
            "手动定速不会自动降温；热区达到 92°C 时系统仍会强制满转保护硬件。",
            10.3,
            false,
            SANS,
            w - 48.0 - 46.0,
        );
        let total = lines.len() as f32 * 14.0;
        let mut ty = info_y + (48.0 - total) / 2.0 - 1.0;
        for line in lines.iter().take(2) {
            c.text(line, x + 60.0, ty, 10.3, TEXT_2, false, SANS, LEFT);
            ty += 14.0;
        }
    }

    let primary_w = if slim {
        ((w - 58.0) * 0.58).max(126.0)
    } else {
        178.0
    };
    let secondary_w = if slim { w - 58.0 - primary_w } else { 128.0 };
    let apply_hover = app.hover == Some(Hit::ApplyManual);
    button(
        c,
        x + 24.0,
        btn_y,
        primary_w,
        btn_h,
        "应用手动转速",
        ButtonKind::Primary,
        apply_hover,
        manual_active,
    );
    if manual_active {
        app.region(x + 24.0, btn_y, primary_w, btn_h, Hit::ApplyManual);
    }
    let sec_x = x + 24.0 + primary_w + 10.0;
    let sec_hover = app.hover == Some(Hit::FanMode(FanMode::Firmware));
    button(
        c,
        sec_x,
        btn_y,
        secondary_w,
        btn_h,
        "交还固件",
        ButtonKind::Secondary,
        sec_hover,
        true,
    );
    app.region(
        sec_x,
        btn_y,
        secondary_w,
        btn_h,
        Hit::FanMode(FanMode::Firmware),
    );
    if app.manual_dirty && manual_active {
        let dx = sec_x + secondary_w + 10.0;
        if dx + 52.0 < x + w - 20.0 {
            dot(c, dx + 10.0, btn_y + btn_h / 2.0, 3.0, ORANGE);
            c.text(
                "未应用",
                dx + 20.0,
                btn_y + btn_h / 2.0 - 7.0,
                10.5,
                ORANGE,
                true,
                SANS,
                LEFT,
            );
        }
    }
}
