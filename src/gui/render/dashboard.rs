use super::super::app::{App, Hit};
use super::super::gdi::{mix, rgb, Canvas};
use super::super::theme::*;
use super::{
    cpu_temp_of, effective_scenario, energy_bit, gpu_temp_of, header_status, max_temp_of,
    page_header, Area,
};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let ch = area.h;
    let compact = ch < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "性能总览",
        "游匣 G 系列的原生性能与散热控制台",
        compact,
    );
    let mock = app.snap.caps.is_simulated();
    let live = format!("实时遥测 · {}", if mock { "模拟后端" } else { "真实硬件" });
    header_status(
        app,
        c,
        &area,
        &live,
        if mock { CYAN } else { LIME },
        0.0,
        area.y - 2.0,
    );

    let gap = if compact { 14.0 } else { 18.0 };
    let top_y = area.y + hh;
    let hero_h = if compact { 250.0 } else { 280.0 };
    let below_y = top_y + hero_h + gap;
    let remaining = area.y + area.h - below_y;
    let middle_h = (remaining * 0.55).clamp(150.0, 226.0);
    let bottom_y = below_y + middle_h + gap;
    let bottom_h = (area.y + area.h - bottom_y).max(96.0);

    draw_hero(
        app,
        c,
        area.x,
        top_y,
        if compact { 370.0 } else { 400.0 },
        hero_h,
        compact,
    );
    let hero_w = if compact { 370.0 } else { 400.0 };
    let right_x = area.x + hero_w + gap;
    let right_w = area.w - hero_w - gap;
    draw_scenario_cards(app, c, right_x, top_y, right_w, hero_h, gap);

    // --- middle: telemetry chart + live hardware strip ---
    let left_w = (area.w * 0.64).floor();
    let right_col_x = area.x + left_w + gap;
    let right_col_w = area.w - left_w - gap;
    draw_trend_card(app, c, area.x, below_y, left_w, middle_h, compact);
    draw_live_card(app, c, right_col_x, below_y, right_col_w, middle_h, compact);

    // --- bottom: automation + system status ---
    draw_auto_card(app, c, area.x, bottom_y, left_w, bottom_h, compact);
    draw_device_card(
        app,
        c,
        right_col_x,
        bottom_y,
        right_col_w,
        bottom_h,
        compact,
    );
}

fn draw_hero(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    let s = &app.snap;
    let active = effective_scenario(s);
    let neutral = ScenarioMeta {
        id: ScenarioId::Balanced,
        accent: BLUE,
        soft: rgb(24, 42, 61),
        deep: rgb(15, 26, 40),
        english: "FIRMWARE AUTO",
        index: "--",
        icon: Icon::Shield,
    };
    let meta = active.map(scenario_meta).unwrap_or(neutral);
    let title = active.map(|id| id.name()).unwrap_or("固件自管");
    c.fill_round_diag(
        x,
        y,
        w,
        h,
        20.0,
        mix(meta.soft, meta.accent, 0.06),
        rgb(12, 19, 29),
    );
    c.stroke_round(
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        20.0,
        a(meta.accent, 105),
        1.2,
    );

    badge(c, x + 44.0, y + 44.0, 44.0, meta.accent, meta.icon);
    c.text(
        if active.is_some() {
            "当前性能场景"
        } else {
            "当前散热状态"
        },
        x + 76.0,
        y + 21.0,
        11.5,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.text(title, x + 76.0, y + 39.0, 27.0, TEXT, true, SANS, LEFT);

    let tag = format!("{} · 0x{:02X}", meta.english, s.thermal.profile_id);
    let tw = c.measure(&tag, 10.0, false, NUM) + 20.0;
    chip(
        c,
        &tag,
        x + w - 22.0 - tw,
        y + 26.0,
        meta.accent,
        a(meta.accent, 26),
        a(meta.accent, 80),
        10.0,
    );

    let cpu_t = cpu_temp_of(s);
    let t = cpu_t.or_else(|| max_temp_of(s));
    let (gx, gy, radius) = if compact {
        (x + 108.0, y + 140.0, 56.0)
    } else {
        (x + 120.0, y + 158.0, 67.0)
    };
    let frac = t.map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
    let ring_col = t.map(temp_accent).unwrap_or(meta.accent);
    c.arc(gx, gy, radius, -90.0, 360.0, rgb(34, 47, 64), 9.0, false);
    if frac > 0.002 {
        c.arc(
            gx,
            gy,
            radius,
            -90.0,
            359.2 * frac,
            a(ring_col, 46),
            18.0,
            true,
        );
    }
    c.arc(gx, gy, radius, -90.0, 359.2 * frac, ring_col, 9.0, true);
    // tick marks around the gauge, subtle
    for k in 0..36 {
        let ang = (-90.0 + k as f32 * 10.0).to_radians();
        let r1 = radius + 13.0;
        let r2 = radius + if k % 3 == 0 { 17.0 } else { 15.5 };
        c.line(
            gx + r1 * ang.cos(),
            gy + r1 * ang.sin(),
            gx + r2 * ang.cos(),
            gy + r2 * ang.sin(),
            a(meta.accent, if k % 3 == 0 { 75 } else { 34 }),
            1.2,
        );
    }
    let big = fmt_temp(t);
    let num_size = if compact { 39.0 } else { 45.0 };
    let num_w = c.measure(&big, num_size, true, NUM);
    let unit_w = c.measure("°C", 13.0, true, NUM);
    let total = num_w + unit_w + 4.0;
    let sx = gx - total / 2.0;
    let ty = if compact { gy - 31.0 } else { gy - 36.0 };
    c.text(&big, sx, ty, num_size, TEXT, true, NUM, LEFT);
    c.text(
        "°C",
        sx + num_w + 4.0,
        ty + (if compact { 22.0 } else { 25.0 }),
        13.0,
        MUTED,
        true,
        NUM,
        LEFT,
    );
    c.text(
        "CPU 温度",
        gx,
        gy + (if compact { 25.0 } else { 29.0 }),
        11.0,
        MUTED,
        false,
        SANS,
        CENTER,
    );

    // right-side metrics inside hero
    let (rx, rw, r1, r2, val_size, label_sz) = if compact {
        (x + 222.0, w - 222.0 - 26.0, y + 92.0, y + 154.0, 21.0, 10.5)
    } else {
        (
            x + 234.0,
            w - 234.0 - 28.0,
            y + 115.0,
            y + 183.0,
            24.0,
            11.0,
        )
    };
    c.text("处理器负载", rx, r1, label_sz, MUTED, false, SANS, LEFT);
    c.text(
        &format!("{:.0}%", s.system.cpu_usage_pct),
        rx,
        r1 + 19.0,
        val_size,
        TEXT,
        true,
        NUM,
        LEFT,
    );
    progress(
        c,
        rx,
        r1 + (if compact { 51.0 } else { 55.0 }),
        rw,
        6.0,
        s.system.cpu_usage_pct,
        LIME,
    );
    let gpu_t = gpu_temp_of(s);
    c.text("显卡温度", rx, r2, label_sz, MUTED, false, SANS, LEFT);
    let gpu_s = match gpu_t {
        Some(v) => format!("{v:.0}°C"),
        None => "--".into(),
    };
    c.text(&gpu_s, rx, r2 + 19.0, val_size, TEXT, true, NUM, LEFT);
    progress(
        c,
        rx,
        r2 + (if compact { 51.0 } else { 55.0 }),
        rw,
        6.0,
        gpu_t.unwrap_or(0.0),
        CYAN,
    );

    let proof = if s.fan_mode == FanMode::Extreme {
        if s.fan_verified {
            " · 双扇提速已核验"
        } else if s.fan_alert.is_some() {
            " · 转速反馈低于预期"
        } else {
            " · 转速反馈核验中"
        }
    } else if let Some(smart) = &s.smart {
        if smart.performance {
            " · 高性能档"
        } else {
            " · 日常档"
        }
    } else {
        ""
    };
    let note = format!(
        "热策略 0x{:02X}  ·  {}{}",
        s.thermal.profile_id,
        fan_mode_name(s.fan_mode),
        proof
    );
    c.text(
        &note,
        x + 30.0,
        y + h - (if compact { 24.0 } else { 29.0 }),
        10.5,
        MUTED,
        false,
        SANS,
        LEFT,
    );
}

fn scenario_blurb(id: ScenarioId) -> &'static str {
    match id {
        ScenarioId::Quiet => "安静优先 · 办公影音",
        ScenarioId::Balanced => "日常正常 · 温控均衡",
        ScenarioId::GMode => "CPU/GPU 调校 · 双风扇满转",
        ScenarioId::Smart => "负载预判 · 温控闭环",
        ScenarioId::Manual => "双风扇独立定速",
        ScenarioId::Custom => "旧版自定义（兼容）",
    }
}

fn draw_scenario_cards(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, _gap: f32) {
    let g = 14.0;
    let ch = (h - g) / 2.0;
    let top_w = (w - g * 2.0) / 3.0;
    let bottom_w = (w - g) / 2.0;
    let active = effective_scenario(&app.snap);
    for (idx, id) in ScenarioId::ALL.iter().enumerate() {
        // Three compact cards on top and two wider cards below keeps all five
        // modes visible at the minimum supported logical window size.
        let (cw, bx, by) = if idx < 3 {
            (top_w, x + idx as f32 * (top_w + g), y)
        } else {
            (bottom_w, x + (idx - 3) as f32 * (bottom_w + g), y + ch + g)
        };
        let hit = Hit::Scenario(*id);
        let hovered = app.hover == Some(hit);
        let is_active = active == Some(*id);
        let meta = scenario_meta(*id);
        if is_active {
            c.fill_round_diag(
                bx,
                by,
                cw,
                ch,
                18.0,
                mix(meta.soft, meta.accent, 0.08),
                meta.deep,
            );
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                cw - 1.0,
                ch - 1.0,
                18.0,
                a(meta.accent, 155),
                1.2,
            );
        } else if hovered {
            c.fill_round(bx, by, cw, ch, 18.0, rgb(23, 34, 49));
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                cw - 1.0,
                ch - 1.0,
                18.0,
                a(meta.accent, 85),
                1.0,
            );
        } else {
            card(c, bx, by, cw, ch, 18.0);
        }
        let icon_col = if is_active || hovered {
            meta.accent
        } else {
            rgb(146, 162, 183)
        };
        badge(c, bx + 40.0, by + 39.0, 42.0, icon_col, meta.icon);
        c.text(
            &meta.index,
            bx + cw - 20.0,
            by + 13.0,
            27.0,
            a(meta.accent, if is_active { 72 } else { 38 }),
            true,
            NUM,
            RIGHT,
        );
        c.text(
            id.name(),
            bx + 70.0,
            by + 20.0,
            19.0,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        c.text(
            meta.english,
            bx + 70.0,
            by + 48.0,
            9.0,
            if is_active { meta.accent } else { DIM },
            true,
            NUM,
            LEFT,
        );
        let bottom = by + ch - 30.0;
        c.text(
            scenario_blurb(*id),
            bx + 24.0,
            bottom,
            11.2,
            if is_active { TEXT_2 } else { MUTED },
            false,
            SANS,
            LEFT,
        );
        if is_active {
            let label_w = c.measure("当前使用", 11.0, true, SANS);
            c.text(
                "当前使用",
                bx + cw - 22.0,
                bottom,
                11.0,
                meta.accent,
                true,
                SANS,
                RIGHT,
            );
            c.fill_circle(
                bx + cw - 22.0 - label_w - 11.0,
                bottom + 8.0,
                3.2,
                meta.accent,
            );
        } else {
            c.text(
                if hovered {
                    "点击切换 →"
                } else {
                    "切换 →"
                },
                bx + cw - 22.0,
                bottom,
                11.0,
                if hovered {
                    meta.accent
                } else {
                    a(meta.accent, 155)
                },
                false,
                SANS,
                RIGHT,
            );
        }
        app.region(bx, by, cw, ch, hit);
    }
}

fn draw_trend_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 20.0);
    c.text(
        "实时趋势",
        x + 24.0,
        y + (if compact { 12.0 } else { 16.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    if !compact {
        c.text(
            "最近遥测采样 · 温度 / 转速 / 负载",
            x + 24.0,
            y + 42.0,
            11.3,
            MUTED,
            false,
            SANS,
            LEFT,
        );
    }
    let title_y = y + (if compact { 14.0 } else { 18.0 });
    // legend
    if !compact {
        let lx = x + 24.0 + c.measure("实时趋势", 17.0, true, SANS) + 215.0;
        let _ = lx;
    }
    let lg_x = if compact { x + 24.0 + 92.0 } else { x + 145.0 };
    let lg_y = y + if compact { 22.0 } else { 25.0 };
    c.fill_circle(lg_x, lg_y, 3.5, LIME);
    c.text(
        "CPU",
        lg_x + 10.0,
        lg_y - 8.0,
        10.0,
        TEXT_2,
        true,
        NUM,
        LEFT,
    );
    c.fill_circle(lg_x + 56.0, lg_y, 3.5, CYAN);
    c.text(
        "GPU",
        lg_x + 66.0,
        lg_y - 8.0,
        10.0,
        TEXT_2,
        true,
        NUM,
        LEFT,
    );

    // tabs
    let tabs = [("温度", 62.0), ("风扇转速", 84.0), ("负载", 62.0)];
    let total: f32 = tabs.iter().map(|t| t.1).sum::<f32>() + 8.0;
    let mut tx = x + w - 20.0 - total;
    let ty = title_y - 2.0;
    c.fill_round(tx, ty, total, 32.0, 10.0, INSET);
    c.stroke_round(tx + 0.5, ty + 0.5, total - 1.0, 31.0, 10.0, BORDER, 1.0);
    for (i, (label, tw)) in tabs.iter().enumerate() {
        let hit = Hit::ChartTab(i as u8);
        let active = app.chart_tab == i as u8;
        let hovered = app.hover == Some(hit);
        if active {
            c.fill_round(tx + 3.0, ty + 3.0, *tw, 26.0, 8.0, rgb(31, 46, 63));
            c.fill_round(tx + 3.0, ty + 3.0, *tw, 26.0, 8.0, a(LIME, 16));
        } else if hovered {
            c.fill_round(tx + 3.0, ty + 3.0, *tw, 26.0, 8.0, rgb(22, 34, 50));
        }
        c.text(
            label,
            tx + *tw / 2.0 + 3.0,
            ty + 9.0,
            11.2,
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

    let bg_x = x + 14.0;
    let bg_y = y + if compact { 49.0 } else { 63.0 };
    let bg_w = w - 28.0;
    let bg_h = (h - (bg_y - y) - 12.0).max(50.0);
    c.fill_round(bg_x, bg_y, bg_w, bg_h, 12.0, INSET);
    c.stroke_round(
        bg_x + 0.5,
        bg_y + 0.5,
        bg_w - 1.0,
        bg_h - 1.0,
        12.0,
        rgb(22, 34, 49),
        1.0,
    );
    let plot = Area {
        x: bg_x + 46.0,
        y: bg_y + 11.0,
        w: bg_w - 46.0 - 16.0,
        h: bg_h - 11.0 - 24.0,
    };
    let samples: Vec<HistoryPoint> = {
        let mut v: Vec<HistoryPoint> = app.history.iter().rev().take(70).cloned().collect();
        v.reverse();
        v
    };
    draw_telemetry_plot(c, &plot, &samples, app.chart_tab, 70);
}

fn draw_live_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 20.0);
    c.text(
        "硬件遥测",
        x + 22.0,
        y + (if compact { 11.0 } else { 16.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let live_y = y + (if compact { 15.0 } else { 21.0 });
    dot(c, x + w - 64.0, live_y + 8.0, 3.0, LIME);
    c.text("LIVE", x + w - 22.0, live_y, 9.5, MUTED, true, NUM, RIGHT);

    let s = &app.snap;
    let cpu_t = cpu_temp_of(s);
    let gpu_t = gpu_temp_of(s);
    let cpu_accent = cpu_t.map(temp_accent).unwrap_or(LIME);
    let gpu_accent = gpu_t
        .map(|t| if t >= 86.0 { RED } else { CYAN })
        .unwrap_or(CYAN);
    let gpu_power = s.system.gpu.as_ref().and_then(|g| g.power_w);
    let rows: [(&str, String, u32); 4] = [
        ("CPU 温度", format!("{}°C", fmt_temp(cpu_t)), cpu_accent),
        ("GPU 温度", format!("{}°C", fmt_temp(gpu_t)), gpu_accent),
        ("CPU 负载", format!("{:.0}%", s.system.cpu_usage_pct), LIME),
        (
            "独显功耗",
            match gpu_power {
                Some(v) => format!("{v:.1} W"),
                None => "--".into(),
            },
            ORANGE,
        ),
    ];
    let start = y + if compact { 46.0 } else { 58.0 };
    let row_h = (y + h - start - 6.0) / 4.0;
    for (i, (label, value, accent)) in rows.iter().enumerate() {
        let ry = start + i as f32 * row_h;
        if i > 0 {
            c.fill_rect(x + 22.0, ry - 1.0, w - 44.0, 1.0, rgb(24, 36, 51));
        }
        let fsize = if compact { 11.2 } else { 12.2 };
        let vsize = if compact { 15.5 } else { 18.0 };
        c.text(
            label,
            x + 24.0,
            ry + (row_h - (fsize + 6.0)) / 2.0 - 1.0,
            fsize,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
        c.text(
            value,
            x + w - 24.0,
            ry + (row_h - (vsize + 8.0)) / 2.0 - 2.0,
            vsize,
            *accent,
            true,
            NUM,
            RIGHT,
        );
    }
}

fn draw_auto_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 20.0);
    c.text(
        "自动托管策略",
        x + 24.0,
        y + (if compact { 12.0 } else { 15.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    if !compact {
        c.text(
            "根据电源状态与前台游戏进程自动切换场景，不干扰手动操作",
            x + 24.0,
            y + 43.0,
            11.3,
            MUTED,
            false,
            SANS,
            LEFT,
        );
    }
    let s = &app.snap;
    let en = s.auto_enabled;
    let (chip_txt, chip_col) = if en {
        ("托管中", LIME)
    } else {
        ("已暂停", MUTED)
    };
    let tw = c.measure(chip_txt, 10.5, false, SANS) + 20.0;
    chip(
        c,
        chip_txt,
        x + w - 22.0 - tw,
        y + (if compact { 10.0 } else { 16.0 }),
        chip_col,
        a(chip_col, 22),
        0,
        10.5,
    );

    let items = [
        (
            Hit::AutoMain,
            "自动托管",
            if en {
                "按规则自动切换场景"
            } else {
                "点击开启自动托管"
            },
            s.auto_enabled,
            LIME,
        ),
        (
            Hit::AutoGame,
            "游戏自动 G 模式",
            "接电时识别游戏进程",
            s.auto_game,
            ORANGE,
        ),
        (
            Hit::AutoBattery,
            "离电自动智能",
            "用电池时切到智能日常档",
            s.auto_battery,
            CYAN,
        ),
    ];
    let ix = x + 20.0;
    let iw = (w - 40.0 - 20.0) / 3.0;
    let iy = y + if compact { 45.0 } else { 78.0 };
    let ih = (y + h - iy - 12.0).max(42.0);
    for (i, (hit, title, sub, on, accent)) in items.iter().enumerate() {
        let bx = ix + i as f32 * (iw + 10.0);
        let hovered = app.hover == Some(*hit);
        c.fill_round(
            bx,
            iy,
            iw,
            ih,
            12.0,
            if hovered { rgb(17, 27, 41) } else { INSET },
        );
        c.stroke_round(
            bx + 0.5,
            iy + 0.5,
            iw - 1.0,
            ih - 1.0,
            12.0,
            if hovered {
                a(*accent, 120)
            } else {
                rgb(25, 38, 53)
            },
            1.0,
        );
        let title_y = iy + if compact { 7.0 } else { 11.0 };
        c.text(
            title,
            bx + 13.0,
            title_y,
            if compact { 12.0 } else { 12.8 },
            TEXT,
            true,
            SANS,
            LEFT,
        );
        c.text(
            sub,
            bx + 13.0,
            title_y + (if compact { 19.0 } else { 22.0 }),
            if compact { 9.8 } else { 10.4 },
            MUTED,
            false,
            SANS,
            LEFT,
        );
        toggle(
            c,
            bx + iw - 13.0 - 46.0,
            iy + (if compact { 8.0 } else { 10.0 }),
            *on,
            *accent,
        );
        app.region(bx, iy, iw, ih, *hit);
    }
}

fn draw_device_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    let hit = Hit::Nav(super::super::app::Page::Diagnostics);
    let hovered = app.hover == Some(hit);
    card(c, x, y, w, h, 20.0);
    if hovered {
        c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 20.0, a(BLUE, 105), 1.0);
    }
    c.text(
        "运行状态",
        x + 22.0,
        y + (if compact { 12.0 } else { 15.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let (ac_txt, ac_col) = if app.snap.system.on_ac {
        ("AC", ORANGE)
    } else {
        ("DC", CYAN)
    };
    let tw = c.measure(ac_txt, 10.0, true, NUM) + 20.0;
    chip(
        c,
        ac_txt,
        x + w - 22.0 - tw,
        y + (if compact { 10.0 } else { 16.0 }),
        ac_col,
        a(ac_col, 26),
        0,
        10.0,
    );

    let s = &app.snap;
    let mock = s.caps.is_simulated();
    let rows: [(&str, String, u32); 3] = [
        (
            "供电",
            energy_bit(s),
            if s.system.on_ac { ORANGE } else { CYAN },
        ),
        (
            "控制链路",
            format!("{} ms · 采样 #{}", s.latency_ms, s.seq),
            TEXT_2,
        ),
        (
            "数据来源",
            if mock {
                "模拟遥测（离线）".into()
            } else {
                format!("Dell WMI · 真实硬件")
            },
            TEXT_2,
        ),
    ];
    let start = y + if compact { 45.0 } else { 56.0 };
    let row_h = ((h - (start - y) - 8.0) / 3.0).max(18.0);
    for (i, (label, value, col)) in rows.iter().enumerate() {
        let ry = start + i as f32 * row_h;
        let fs = if compact { 10.5 } else { 11.5 };
        c.text(
            label,
            x + 22.0,
            ry + (row_h - fs - 5.0) / 2.0 - 1.0,
            fs,
            MUTED,
            false,
            SANS,
            LEFT,
        );
        c.text(
            value,
            x + w - 22.0,
            ry + (row_h - fs - 5.0) / 2.0 - 1.0,
            fs,
            *col,
            false,
            SANS,
            RIGHT,
        );
    }
    app.region(x, y, w, h, hit);
}

// ---------- telemetry plotting (also reused by diagnostics) ----------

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
            let top = ((max * 1.10 / 500.0).ceil() * 500.0).max(3000.0);
            (0.0, top)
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
    let px = plot.x;
    let py = plot.y;
    let pw = plot.w.max(10.0);
    let ph = plot.h.max(10.0);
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
    // The caller already hands us the desired rolling window. Map that window
    // across the whole plot, including while it is still filling up; using the
    // capacity here squeezed the first samples into a tiny sliver at the right.
    let slice = samples;
    let n = slice.len();
    let (lo, hi) = chart_range(tab, slice);
    let map_y = |v: f32| py + ph * (1.0 - ((v - lo) / (hi - lo)).clamp(0.0, 1.0));
    let x_at = |i: usize| {
        if n <= 1 {
            px + pw
        } else {
            px + pw * i as f32 / (n - 1) as f32
        }
    };

    // horizontal grid + y labels
    // `map_y` takes a *value*, not a normalized fraction. Keep every axis tick
    // in value space so its label sits on its own grid line, top to bottom.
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
    for value in &ticks {
        let yv = map_y(*value);
        c.line(px, yv, px + pw, yv, rgb(28, 41, 58), 1.0);
        let label = format!("{value:.0}");
        c.text(&label, px - 8.0, yv - 7.0, 9.5, DIM, false, NUM, RIGHT);
    }
    for k in 0..=4 {
        let xv = px + pw * k as f32 / 4.0;
        c.line(xv, py, xv, py + ph, a(rgb(148, 163, 184), 16), 1.0);
    }
    c.line(px, py + ph, px + pw, py + ph, rgb(38, 53, 72), 1.0);

    let accents = [LIME, CYAN];
    c.clip_rect(px - 2.0, py - 8.0, pw + 4.0, ph + 16.0);
    for which in 0..2 {
        let accent = accents[which];
        let mut segments: Vec<Vec<super::super::gdi::Point>> = Vec::new();
        let mut cur: Vec<super::super::gdi::Point> = Vec::new();
        for i in 0..n {
            if let Some(v) = tab_val(&slice[i], tab, which) {
                cur.push(super::super::gdi::Point::new(x_at(i), map_y(v)));
            } else if !cur.is_empty() {
                segments.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            segments.push(cur);
        }
        for seg in &segments {
            if seg.len() >= 2 {
                if which == 0 {
                    if tab == 0 {
                        c.fill_area(seg, py + ph, a(accent, 55), a(accent, 3));
                    } else if tab == 1 {
                        c.fill_area(seg, py + ph, a(accent, 38), a(accent, 2));
                    } else {
                        c.fill_area(seg, py + ph, a(accent, 44), a(accent, 2));
                    }
                }
                c.spline(
                    seg,
                    if which == 0 { accent } else { a(accent, 235) },
                    if which == 0 { 2.4 } else { 2.0 },
                );
            }
        }
        if let Some(v) = tab_val(&slice[n - 1], tab, which) {
            let ex = x_at(n - 1);
            let ey = map_y(v);
            c.fill_circle(ex, ey, 6.0, a(accent, 55));
            c.fill_circle(ex, ey, 3.4, accent);
        }
    }
    c.reset_clip();
    // time axis
    let tl_y = py + ph + 7.0;
    if n >= 2 {
        if let Some(first) = slice.first() {
            c.text(&first.sample_time, px, tl_y, 9.3, DIM, false, NUM, LEFT);
        }
    }
    if let Some(last) = slice.last() {
        c.text(
            &last.sample_time,
            px + pw,
            tl_y,
            9.3,
            DIM,
            false,
            NUM,
            RIGHT,
        );
    }
}
