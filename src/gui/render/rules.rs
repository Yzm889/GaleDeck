//! Automation rules, game roster and portable preset management.

use super::super::app::{App, Hit, GAMES_PER_PAGE};
use super::super::gdi::{rgb, Canvas};
use super::super::theme::*;
use super::{header_status, page_header, Area};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let compact = area.h < 700.0;
    let s = app.snap.clone();
    let hh = page_header(
        app,
        c,
        &area,
        "自动与预设",
        "游戏在前台时响应，切换前等待防抖；把整套调校导出为可移植方案",
        compact,
    );
    let (status, color) = if !s.auto_enabled {
        ("自动模式 · 手动锁定".to_string(), MUTED)
    } else if s.auto_pending.is_some() {
        ("自动模式 · 等待确认".to_string(), TEXT_2)
    } else {
        ("自动模式 · 已开启".to_string(), LIME)
    };
    header_status(app, c, &area, &status, color, 0.0, area.y - 2.0);

    let top = area.y + hh;
    let plate_h = (area.y + area.h - top).max(520.0);
    let gap = 16.0;
    let left_w = ((area.w - gap) * 0.61).floor();
    let right_w = area.w - gap - left_w;
    let rx = area.x + left_w + gap;
    draw_automation(app, c, &s, area.x, top, left_w, plate_h, compact);
    let preset_h = (plate_h * 0.535).clamp(306.0, 356.0);
    draw_presets_card(app, c, rx, top, right_w, preset_h);
    draw_residency_card(
        app,
        c,
        &s,
        rx,
        top + preset_h + 14.0,
        right_w,
        plate_h - preset_h - 14.0,
    );
}

fn draw_automation(
    app: &mut App,
    c: &mut Canvas,
    s: &Snapshot,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    compact: bool,
) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "自动模式与游戏名单",
        x + 24.0,
        y + 15.0,
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "自动模式按负载/温度/电源选择安静、均衡或 G；任何手动选择都会立即锁定并关闭自动",
        x + 24.0,
        y + 41.0,
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.fill_rect(x + 24.0, y + 64.0, w - 48.0, 1.0, rgb(31, 37, 44));

    let row_h = if compact { 43.0 } else { 46.0 };
    let start = y + 73.0;
    let rows = [
        (
            "自动模式总开关",
            "关闭后手动锁定当前状态，仍可随时再开启或手动切换",
            s.auto_enabled,
            LIME,
            Icon::Shield,
            Hit::AutoMain,
            true,
        ),
        (
            "游戏前台 → G 模式",
            "仅在接通电源且命中名单时自动启用",
            s.auto_game,
            LIME,
            Icon::Gamepad,
            Hit::AutoGame,
            s.auto_enabled,
        ),
        (
            "拔电 → 安静/均衡",
            "离电低负载进入安静档，负载或温度升高回到均衡",
            s.auto_battery,
            LIME,
            Icon::Battery,
            Hit::AutoBattery,
            s.auto_enabled,
        ),
        (
            "联动 Windows 电源策略",
            "切换场景或自动档位时同步 CPU 策略与 GPU 调校",
            s.power_link,
            BLUE,
            Icon::Power,
            Hit::PowerLink,
            true,
        ),
    ];
    for (i, (title, desc, on, accent, ic, hit, live)) in rows.into_iter().enumerate() {
        let ry = start + i as f32 * row_h;
        let cy = ry + row_h / 2.0;
        if i > 0 {
            c.fill_rect(x + 24.0, ry - 0.5, w - 48.0, 1.0, rgb(25, 31, 37));
        }
        let col = if live && (on || i == 0) {
            accent
        } else if live {
            MUTED
        } else if on {
            accent
        } else {
            MUTED
        };
        badge(c, x + 39.0, cy, 29.0, col, ic);
        let text_col = if live || on { TEXT } else { TEXT_2 };
        c.text(title, x + 62.0, ry + 5.0, 12.3, text_col, true, SANS, LEFT);
        c.text(desc, x + 62.0, ry + 24.0, 10.0, MUTED, false, SANS, LEFT);
        let tx = x + w - 24.0 - 46.0;
        let on_now = if live { on } else { false };
        toggle(c, tx, cy - 13.0, on_now, accent);
        app.region(tx - 8.0, ry + 1.0, 62.0, row_h - 2.0, hit);
    }

    let delay_y = start + 4.0 * row_h + 5.0;
    c.text(
        "切换防抖",
        x + 24.0,
        delay_y + 6.0,
        11.3,
        TEXT_2,
        true,
        SANS,
        LEFT,
    );
    if let Some(pending) = &s.auto_pending {
        c.text(
            pending,
            x + 102.0,
            delay_y + 8.0,
            9.8,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
    }
    let presets = [
        (1000u64, "1 秒"),
        (2000, "2 秒"),
        (3000, "3 秒"),
        (5000, "5 秒"),
        (10000, "10 秒"),
    ];
    let widths: Vec<f32> = presets
        .iter()
        .map(|(_, t)| c.measure(t, 10.2, false, SANS) + 20.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0 * (presets.len() - 1) as f32;
    let mut dx = x + w - 24.0 - total;
    for (i, (ms, label)) in presets.iter().enumerate() {
        let active = s.auto_delay_ms == *ms;
        let hovered = app.hover == Some(Hit::AutoDelay(*ms));
        let fg = if active {
            LIME
        } else if hovered {
            TEXT
        } else {
            TEXT_2
        };
        let bg = if active {
            a(LIME, 30)
        } else if hovered {
            rgb(38, 45, 53)
        } else {
            PANEL_2
        };
        let bd = if active {
            a(LIME, 130)
        } else if hovered {
            BORDER_2
        } else {
            rgb(38, 45, 53)
        };
        let cw = widths[i];
        chip(c, label, dx, delay_y, fg, bg, bd, 10.2);
        app.region(dx, delay_y, cw, 24.0, Hit::AutoDelay(*ms));
        dx += cw + 6.0;
    }
    let sep_y = delay_y + 34.0;
    c.fill_rect(x + 24.0, sep_y, w - 48.0, 1.0, rgb(31, 37, 44));

    let head_y = sep_y + 13.0;
    c.text("游戏名单", x + 24.0, head_y, 13.3, TEXT, true, SANS, LEFT);
    c.text(
        &format!("{} 个 · 仅匹配 .exe", s.game_processes.len()),
        x + 104.0,
        head_y + 2.5,
        10.0,
        DIM,
        false,
        SANS,
        LEFT,
    );

    let inner = w - 48.0;
    let add_w = 88.0;
    let input_y = head_y + 28.0;
    let input_w = inner - add_w - 8.0;
    let editing = app.game_editing;
    let hovering_input = app.hover == Some(Hit::GameFocus);
    c.fill_round(x + 24.0, input_y, input_w, 34.0, 9.0, INSET);
    c.stroke_round(
        x + 24.5,
        input_y + 0.5,
        input_w - 1.0,
        33.0,
        9.0,
        if editing {
            a(LIME, 185)
        } else if hovering_input {
            BORDER_2
        } else {
            BORDER
        },
        if editing { 1.5 } else { 1.0 },
    );
    let typed = app.game_input.clone();
    let visible: String = {
        let mut v = String::new();
        for ch in typed
            .chars()
            .rev()
            .take(64)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            v.push(ch);
        }
        v
    };
    if typed.is_empty() {
        c.text(
            "输入进程名，例如 HogwartsLegacy.exe",
            x + 36.0,
            input_y + 10.0,
            11.0,
            DIM,
            false,
            SANS,
            LEFT,
        );
    } else {
        // Keep the caret inside the field even for a pathologically long name.
        let max_text = input_w - 26.0;
        let mut shown = visible.as_str();
        while !shown.is_empty() && c.measure(shown, 11.3, false, SANS) > max_text {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str();
        }
        let tw = c.text(
            shown,
            x + 36.0,
            input_y + 9.0,
            11.3,
            TEXT,
            false,
            SANS,
            LEFT,
        );
        if editing {
            c.line(tw + 2.0, input_y + 8.0, tw + 2.0, input_y + 26.0, LIME, 1.4);
        }
    }
    app.region(x + 24.0, input_y, input_w, 34.0, Hit::GameFocus);
    let can_add = !typed.trim().is_empty();
    let add_x = x + 24.0 + input_w + 8.0;
    button(
        c,
        add_x,
        input_y,
        add_w,
        34.0,
        "添加规则",
        ButtonKind::Primary,
        app.hover == Some(Hit::GameAdd),
        can_add,
    );
    if can_add {
        app.region(add_x, input_y, add_w, 34.0, Hit::GameAdd);
    }

    let list_y = input_y + 44.0;
    let col_gap = 10.0;
    let col_w = (inner - col_gap) / 2.0;
    let page_count = s.game_processes.len().div_ceil(GAMES_PER_PAGE).max(1);
    let page = app.game_page.min(page_count - 1);
    app.game_page = page;
    let first = page * GAMES_PER_PAGE;
    let page_items = s
        .game_processes
        .len()
        .saturating_sub(first)
        .min(GAMES_PER_PAGE);
    if s.game_processes.is_empty() {
        c.text(
            "名单为空：不会自动进入 G 模式，仍可随时手动启用。",
            x + 24.0,
            list_y + 10.0,
            11.0,
            DIM,
            false,
            SANS,
            LEFT,
        );
    }
    for local in 0..page_items {
        let global = first + local;
        let Some(name) = s.game_processes.get(global) else {
            continue;
        };
        let col = local % 2;
        let row = local / 2;
        let ix = x + 24.0 + col as f32 * (col_w + col_gap);
        let iy = list_y + row as f32 * 34.0;
        let removing = app.hover == Some(Hit::GameRemove(global));
        c.fill_round(
            ix,
            iy,
            col_w,
            28.0,
            8.0,
            if removing {
                rgb(58, 36, 40)
            } else {
                rgb(16, 20, 24)
            },
        );
        c.stroke_round(
            ix + 0.5,
            iy + 0.5,
            col_w - 1.0,
            27.0,
            8.0,
            if removing {
                a(RED, 100)
            } else {
                rgb(31, 37, 44)
            },
            1.0,
        );
        dot(
            c,
            ix + 13.0,
            iy + 14.0,
            2.3,
            if removing { RED } else { LIME },
        );
        let shown = fit_text(c, name, 10.2, col_w - 48.0);
        c.text(
            &shown,
            ix + 24.0,
            iy + 7.0,
            10.2,
            if removing { RED } else { TEXT_2 },
            false,
            SANS,
            LEFT,
        );
        let bx = ix + col_w - 29.0;
        if removing {
            c.fill_round(bx, iy + 3.0, 22.0, 22.0, 6.0, a(RED, 60));
        }
        let cc = if removing { TEXT } else { MUTED };
        c.line(bx + 8.0, iy + 11.0, bx + 14.0, iy + 17.0, cc, 1.25);
        c.line(bx + 14.0, iy + 11.0, bx + 8.0, iy + 17.0, cc, 1.25);
        app.region(bx - 3.0, iy + 1.0, 28.0, 26.0, Hit::GameRemove(global));
    }
    if page_count > 1 {
        let py = y + h - 36.0;
        let prev_on = page > 0;
        let next_on = page + 1 < page_count;
        let px = x + w - 24.0 - 150.0;
        button(
            c,
            px,
            py,
            63.0,
            27.0,
            "上一页",
            ButtonKind::Soft,
            prev_on && app.hover == Some(Hit::GamePrev),
            prev_on,
        );
        if prev_on {
            app.region(px, py, 63.0, 27.0, Hit::GamePrev);
        }
        c.text(
            &format!("{} / {}", page + 1, page_count),
            px + 86.0,
            py + 5.5,
            10.5,
            TEXT_2,
            false,
            NUM,
            CENTER,
        );
        button(
            c,
            px + 111.0,
            py,
            63.0,
            27.0,
            "下一页",
            ButtonKind::Soft,
            next_on && app.hover == Some(Hit::GameNext),
            next_on,
        );
        if next_on {
            app.region(px + 111.0, py, 63.0, 27.0, Hit::GameNext);
        }
    }
}

fn draw_presets_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "可移植预设",
        x + 24.0,
        y + 15.0,
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let badge_text = ".galedeck.ini";
    let bw = c.measure(badge_text, 9.4, false, NUM) + 18.0;
    chip(
        c,
        badge_text,
        x + w - 24.0 - bw,
        y + 19.0,
        BLUE,
        a(BLUE, 18),
        a(BLUE, 65),
        9.4,
    );
    c.text(
        "把整套调校带到另一台设备，或留作自己的方案备份",
        x + 24.0,
        y + 41.0,
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.fill_rect(x + 24.0, y + 65.0, w - 48.0, 1.0, rgb(31, 37, 44));
    let lines = [
        ("风扇模式、六点温控曲线与手动占空比", LIME, Icon::Check),
        ("AC / DC 睿频、EPP 与最大频率限制", LIME, Icon::Check),
        ("游戏名单、托管策略、防抖与关窗行为", LIME, Icon::Check),
        ("不包含回滚快照、遥测日志或机器身份", DIM, Icon::Shield),
    ];
    let mut ly = y + 78.0;
    for (text, col, ic) in lines {
        icon(c, x + 31.0, ly + 6.0, 5.2, col, ic);
        c.text(
            text,
            x + 46.0,
            ly,
            10.8,
            if col == DIM { MUTED } else { TEXT_2 },
            false,
            SANS,
            LEFT,
        );
        ly += 23.0;
    }
    let note_y = y + h - 116.0;
    let inner = w - 48.0;
    c.fill_round(x + 24.0, note_y, inner, 48.0, 10.0, a(BLUE, 16));
    c.fill_round(x + 24.0, note_y + 10.0, 3.0, 28.0, 1.5, BLUE);
    c.text(
        "导入会在选中文件后立即应用并保存当前配置。",
        x + 38.0,
        note_y + 8.0,
        9.9,
        TEXT_2,
        false,
        SANS,
        LEFT,
    );
    c.text(
        "每次切换或接管前都会自动保存固件回滚基线。",
        x + 38.0,
        note_y + 25.0,
        9.9,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let by = y + h - 52.0;
    let gap = 10.0;
    let bw = (inner - gap) / 2.0;
    button(
        c,
        x + 24.0,
        by,
        bw,
        39.0,
        "导出当前预设",
        ButtonKind::Primary,
        app.hover == Some(Hit::ExportPreset),
        true,
    );
    app.region(x + 24.0, by, bw, 39.0, Hit::ExportPreset);
    button(
        c,
        x + 24.0 + bw + gap,
        by,
        bw,
        39.0,
        "导入并应用预设",
        ButtonKind::Secondary,
        app.hover == Some(Hit::ImportPreset),
        true,
    );
    app.region(x + 24.0 + bw + gap, by, bw, 39.0, Hit::ImportPreset);
}

fn draw_residency_card(
    app: &mut App,
    c: &mut Canvas,
    s: &Snapshot,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "窗口与常驻",
        x + 24.0,
        y + 15.0,
        16.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let label = "打开数据目录";
    let lw = c.measure(label, 9.8, false, SANS) + 20.0;
    let lx = x + w - 24.0 - lw;
    let hov = app.hover == Some(Hit::OpenData);
    chip(
        c,
        label,
        lx,
        y + 16.0,
        if hov { LIME } else { TEXT_2 },
        if hov { a(LIME, 32) } else { PANEL_2 },
        BORDER_2,
        9.8,
    );
    app.region(lx, y + 16.0, lw, 24.0, Hit::OpenData);
    c.text(
        "关闭按钮只隐藏到托盘；后台保活是普通进程，不会安装系统服务",
        x + 24.0,
        y + 39.0,
        9.9,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let inner = w - 48.0;
    let row_start = y + 66.0;
    let ry1 = row_start + 17.0;
    badge(c, x + 39.0, ry1, 29.0, BLUE, Icon::Shield);
    c.text(
        "关闭窗口时驻留托盘",
        x + 62.0,
        ry1 - 15.0,
        12.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let tray_desc = fit_text(c, "继续保活与自动托管；托盘右键可彻底退出", 9.6, w - 150.0);
    c.text(
        &tray_desc,
        x + 62.0,
        ry1 + 3.0,
        9.6,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let tx = x + w - 24.0 - 46.0;
    toggle(c, tx, ry1 - 12.0, s.close_to_tray, BLUE);
    app.region(tx - 8.0, ry1 - 17.0, 62.0, 34.0, Hit::ToggleTray);

    let ry2 = row_start + 69.0;
    c.fill_rect(x + 24.0, ry2 - 23.0, inner, 1.0, rgb(25, 31, 37));
    badge(c, x + 39.0, ry2, 29.0, LIME, Icon::Pulse);
    c.text(
        "记录 CSV 遥测日志",
        x + 62.0,
        ry2 - 15.0,
        12.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let log_desc = fit_text(c, "按秒追加温度、转速与系统负载，便于复盘", 9.6, w - 150.0);
    c.text(
        &log_desc,
        x + 62.0,
        ry2 + 3.0,
        9.6,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    toggle(c, tx, ry2 - 12.0, s.telemetry_log, LIME);
    app.region(tx - 8.0, ry2 - 17.0, 62.0, 34.0, Hit::Telemetry);

    let by = y + h - 50.0;
    button(
        c,
        x + 24.0,
        by,
        inner,
        36.0,
        "导出本次会话遥测 CSV",
        ButtonKind::Soft,
        app.hover == Some(Hit::Export),
        true,
    );
    app.region(x + 24.0, by, inner, 36.0, Hit::Export);
}

fn fit_text(c: &mut Canvas, text: &str, size: f32, max_w: f32) -> String {
    if c.measure(text, size, false, SANS) <= max_w {
        return text.to_string();
    }
    let mut out: Vec<char> = text.chars().collect();
    while !out.is_empty()
        && c.measure(&out.iter().collect::<String>(), size, false, SANS) > max_w - 10.0
    {
        out.pop();
    }
    out.pop();
    format!("{}…", out.into_iter().collect::<String>())
}
