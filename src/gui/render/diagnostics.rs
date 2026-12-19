use super::super::app::{log_matches_filter, App, Hit};
use super::super::gdi::{rgb, Canvas};
use super::super::theme::*;
use super::{header_status, page_header, Area};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let compact = area.h < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "诊断与日志",
        "核对后端、权限与固件接口；每一次控制动作、成功写入和异常都会记录在案",
        compact,
    );
    let ok = app.snap.telemetry_ok;
    let status = format!("后端 · {}", app.snap.caps.backend);
    let sc = if ok { LIME } else { ORANGE };
    header_status(app, c, &area, &status, sc, 0.0, area.y - 2.0);
    let gap = 14.0;
    let top = area.y + hh;
    let h = (area.y + area.h - top).max(420.0);
    let left_w = (area.w * 0.37).clamp(330.0, 432.0).min(area.w * 0.44);
    draw_device_card(app, c, area.x, top, left_w, h, compact);
    draw_log_card(
        app,
        c,
        area.x + left_w + gap,
        top,
        area.w - left_w - gap,
        h,
        compact,
    );
}

fn draw_device_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    let s = &app.snap;
    let caps = &s.caps;
    badge(c, x + 38.0, y + 30.0, 32.0, CYAN, Icon::Chip);
    c.text(
        "设备与传感器",
        x + 60.0,
        y + 16.0,
        16.5,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "实时探测",
        x + w - 22.0,
        y + 21.0,
        9.8,
        DIM,
        false,
        SANS,
        RIGHT,
    );
    let mut cy = y + 51.0;
    let model_lines = c.wrap(&caps.model, 14.2, true, SANS, w - 44.0);
    for line in model_lines.iter().take(2) {
        c.text(line, x + 22.0, cy, 14.2, TEXT, true, SANS, LEFT);
        cy += 19.0;
    }
    c.text(
        &format!("{}  ·  BIOS {}", caps.vendor, caps.bios),
        x + 22.0,
        cy,
        10.2,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    cy += 23.0;
    // Capability chips
    let chips = [
        (
            "管理员",
            caps.admin && caps.thermal_api,
            if caps.admin { LIME } else { ORANGE },
        ),
        (
            "热策略 API",
            caps.thermal_api,
            if caps.thermal_api { LIME } else { ORANGE },
        ),
        (
            "电源 API",
            caps.power_api,
            if caps.power_api { LIME } else { ORANGE },
        ),
        (
            "遥测",
            s.telemetry_ok,
            if s.telemetry_ok { LIME } else { ORANGE },
        ),
    ];
    let mut cxp = x + 22.0;
    for (label, _, col) in chips.iter() {
        let tw = c.measure(label, 9.8, false, SANS) + 30.0;
        c.fill_round(cxp, cy, tw, 25.0, 12.5, a(*col, 18));
        c.stroke_round(cxp + 0.5, cy + 0.5, tw - 1.0, 24.0, 12.5, a(*col, 70), 1.0);
        dot(c, cxp + 11.0, cy + 12.5, 2.4, *col);
        c.text(
            label,
            cxp + 18.0,
            cy + 5.2,
            9.8,
            if *col == ORANGE { ORANGE } else { TEXT_2 },
            false,
            SANS,
            LEFT,
        );
        cxp += tw + 6.0;
    }
    cy += 40.0;
    c.fill_rect(x + 22.0, cy, w - 44.0, 1.0, rgb(31, 37, 44));
    cy += 12.0;
    // Fans
    c.text(
        &format!("风扇通道  ·  {}", caps.fans.len()),
        x + 22.0,
        cy,
        10.6,
        MUTED,
        true,
        SANS,
        LEFT,
    );
    cy += 21.0;
    if caps.fans.is_empty() {
        c.text(
            "固件未报告可控风扇",
            x + 22.0,
            cy,
            11.4,
            DIM,
            false,
            SANS,
            LEFT,
        );
        cy += 27.0;
    } else {
        for fan in caps.fans.iter().take(4) {
            let reading = s.thermal.fans.iter().find(|f| f.id == fan.id);
            let online = reading.and_then(|f| f.rpm).is_some();
            badge(
                c,
                x + 36.0,
                cy + 10.0,
                24.0,
                if online { CYAN } else { MUTED },
                Icon::Fan,
            );
            c.text(
                &format!("#{}  {}", fan.id, fan.label),
                x + 56.0,
                cy + 1.0,
                11.6,
                TEXT_2,
                true,
                SANS,
                LEFT,
            );
            let link = match fan.sensor_temp_id {
                Some(sid) => format!("传感器 #{sid}  ·  {}", fmt_rpm(reading.and_then(|f| f.rpm))),
                None => format!("未绑定传感器  ·  {}", fmt_rpm(reading.and_then(|f| f.rpm))),
            };
            c.text(
                &link,
                x + w - 22.0,
                cy + 2.0,
                9.8,
                MUTED,
                false,
                SANS,
                RIGHT,
            );
            cy += 27.0;
        }
    }
    cy += 8.0;
    c.fill_rect(x + 22.0, cy, w - 44.0, 1.0, rgb(31, 37, 44));
    cy += 12.0;
    // Sensors
    c.text(
        &format!("温度传感器  ·  {}", caps.sensors.len()),
        x + 22.0,
        cy,
        10.6,
        MUTED,
        true,
        SANS,
        LEFT,
    );
    cy += 23.0;
    let footer_h = 38.0;
    let safety_h = if compact { 96.0 } else { 112.0 };
    let limit = y + h - footer_h - safety_h - 18.0;
    let row_h = if compact { 24.0 } else { 26.0 };
    let max_rows = ((limit - cy) / row_h).max(0.0).floor() as usize;
    if caps.sensors.is_empty() {
        c.text(
            "固件未暴露可读温度传感器",
            x + 22.0,
            cy,
            11.4,
            DIM,
            false,
            SANS,
            LEFT,
        );
    } else {
        let show_more = caps.sensors.len() > max_rows && max_rows > 0;
        let n = if show_more {
            max_rows.saturating_sub(1)
        } else {
            caps.sensors.len().min(max_rows.max(0))
        };
        for info in caps.sensors.iter().take(n) {
            let temp = s.thermal.sensor(info.id);
            let col = temp.map(temp_accent).unwrap_or(DIM);
            c.text(&info.label, x + 22.0, cy, 11.4, TEXT_2, false, SANS, LEFT);
            c.text(
                &format!("#{}", info.id),
                x + 22.0 + (w - 44.0) * 0.62,
                cy + 1.0,
                9.4,
                DIM,
                false,
                NUM,
                LEFT,
            );
            c.text(
                &fmt_temp(temp),
                x + w - 22.0,
                cy - 1.0,
                13.0,
                col,
                true,
                NUM,
                RIGHT,
            );
            cy += row_h;
        }
        let rest = caps.sensors.len().saturating_sub(n);
        if rest > 0 && cy + 16.0 <= limit + 8.0 {
            c.text(
                &format!("… 另有 {rest} 个传感器未在此处展开"),
                x + 22.0,
                cy,
                9.8,
                DIM,
                false,
                SANS,
                LEFT,
            );
        }
    }
    // Fixed safety summary keeps the device column useful even when firmware
    // exposes only a small number of sensors.
    let sy = y + h - footer_h - safety_h;
    c.fill_round(
        x + 18.0,
        sy,
        w - 36.0,
        safety_h - 8.0,
        RADIUS_CONTROL,
        INSET,
    );
    c.stroke_round(
        x + 18.5,
        sy + 0.5,
        w - 37.0,
        safety_h - 9.0,
        RADIUS_CONTROL,
        BORDER,
        1.0,
    );
    c.text(
        "运行保障",
        x + 32.0,
        sy + 10.0,
        11.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let rollback = if s.rollback_available {
        "已捕获 · 可恢复接管前状态"
    } else {
        "尚未接管硬件"
    };
    let gpu = if s.gpu.supported {
        format!(
            "回读核心 {:+} / 显存 {:+} MHz",
            s.gpu.current.core_mhz, s.gpu.current.mem_mhz
        )
    } else {
        "当前设备不可用".into()
    };
    for (idx, (label, value, color)) in [
        ("控制架构", "本地 Agent · 无系统服务".into(), CYAN),
        (
            "回滚基线",
            rollback.into(),
            if s.rollback_available { LIME } else { MUTED },
        ),
        ("GPU 调频", gpu, if s.gpu.supported { LIME } else { MUTED }),
    ]
    .iter()
    .enumerate()
    {
        let ry = sy + 31.0 + idx as f32 * 22.0;
        dot(c, x + 35.0, ry + 6.0, 2.4, *color);
        c.text(label, x + 45.0, ry, 9.8, MUTED, false, SANS, LEFT);
        c.text(value, x + w - 32.0, ry, 9.8, TEXT_2, false, SANS, RIGHT);
    }

    // Runtime footer
    let fy = y + h - footer_h;
    c.fill_rect(x + 22.0, fy, w - 44.0, 1.0, rgb(25, 31, 37));
    let cyan_dot = if s.telemetry_ok { LIME } else { ORANGE };
    dot(c, x + 28.0, fy + 22.0, 3.0, cyan_dot);
    let rt = format!(
        "SEQ {}  ·  轮询 {} ms  ·  运行 {}",
        s.seq,
        s.latency_ms,
        fmt_uptime(s.uptime_ms)
    );
    c.text(&rt, x + 38.0, fy + 14.0, 10.0, MUTED, false, SANS, LEFT);
}

fn fmt_uptime(ms: u64) -> String {
    let sec = ms / 1000;
    if sec < 60 {
        format!("{sec} 秒")
    } else if sec < 3600 {
        format!("{} 分 {:02} 秒", sec / 60, sec % 60)
    } else {
        format!("{} 时 {:02} 分", sec / 3600, (sec % 3600) / 60)
    }
}

fn fit_text(c: &mut Canvas, text: &str, size: f32, bold: bool, max_w: f32) -> String {
    if c.measure(text, size, bold, SANS) <= max_w {
        return text.to_string();
    }
    let ell = "…";
    let ew = c.measure(ell, size, bold, SANS);
    let mut out = String::new();
    for ch in text.chars() {
        let mut trial = out.clone();
        trial.push(ch);
        if c.measure(&trial, size, bold, SANS) + ew > max_w {
            break;
        }
        out = trial;
    }
    out.push_str(ell);
    out
}

fn draw_log_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    let s = app.snap.clone();
    c.text(
        "运行日志",
        x + 22.0,
        y + (if compact { 13.0 } else { 16.0 }),
        16.5,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "缓冲最近 240 条事件 · 滚轮翻阅历史",
        x + 100.0,
        y + (if compact { 19.0 } else { 22.0 }),
        10.2,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let filters = [("全部", 0u8), ("操作", 1), ("告警", 2), ("错误", 3)];
    for (idx, (label, filter)) in filters.iter().enumerate() {
        let fx = x + 22.0 + idx as f32 * 52.0;
        let hit = Hit::LogFilter(*filter);
        let active = app.log_filter == *filter;
        let hovered = app.hover == Some(hit);
        c.fill_round(
            fx,
            y + 58.0,
            48.0,
            28.0,
            6.0,
            if active {
                a(LIME, 28)
            } else if hovered {
                PANEL_2
            } else {
                INSET
            },
        );
        c.stroke_round(
            fx + 0.5,
            y + 58.5,
            47.0,
            27.0,
            6.0,
            if active { a(LIME, 145) } else { BORDER },
            1.0,
        );
        c.text(
            label,
            fx + 24.0,
            y + 65.0,
            10.2,
            if active { LIME } else { TEXT_2 },
            active,
            SANS,
            CENTER,
        );
        app.region(fx, y + 58.0, 48.0, 28.0, hit);
    }
    let filtered: Vec<usize> = app
        .logs
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| log_matches_filter(app.log_filter, entry.level).then_some(idx))
        .collect();
    let total = filtered.len();
    let count_txt = if app.log_filter == 0 {
        format!("{total} 条")
    } else {
        format!("{total} / {} 条", app.logs.len())
    };
    let cw = c.measure(&count_txt, 9.8, false, SANS) + 18.0;
    chip(
        c,
        &count_txt,
        x + w - 22.0 - cw,
        y + (if compact { 13.0 } else { 17.0 }),
        LIME,
        a(LIME, 22),
        0,
        9.8,
    );
    let clear_x = x + w - 104.0;
    let clear_enabled = !app.logs.is_empty();
    button(
        c,
        clear_x,
        y + 58.0,
        82.0,
        28.0,
        "清空视图",
        ButtonKind::Soft,
        app.hover == Some(Hit::ClearLogs),
        clear_enabled,
    );
    if clear_enabled {
        app.region(clear_x, y + 58.0, 82.0, 28.0, Hit::ClearLogs);
    }
    c.fill_rect(x + 22.0, y + 94.0, w - 44.0, 1.0, rgb(25, 31, 37));

    // Priority notice strip at the bottom when something needs attention.
    let alert: Option<(String, u32, u32, Icon)> = if let Some(f) = &app.fatal {
        Some((f.clone(), RED, a(RED, 24), Icon::Warning))
    } else if let Some(e) = &s.error {
        Some((e.clone(), RED, a(RED, 24), Icon::Warning))
    } else if let Some(e) = &s.caps.power_read_error {
        Some((
            format!("电源策略读取受限：{e}"),
            ORANGE,
            a(ORANGE, 22),
            Icon::Warning,
        ))
    } else if let Some(n) = &s.notice {
        Some((n.clone(), CYAN, a(CYAN, 20), Icon::Shield))
    } else if let Some(n) = s.caps.notes.first() {
        Some((n.clone(), CYAN, a(CYAN, 18), Icon::Shield))
    } else {
        None
    };
    let alert_h = if alert.is_some() { 54.0 } else { 12.0 };
    let list_top = y + 112.0;
    let list_bottom = y + h - alert_h - 4.0;
    let row_h = if compact { 25.0 } else { 27.0 };
    let avail = (list_bottom - list_top).max(0.0);
    let cap_rows = (avail / row_h).floor() as usize;
    let hdr_y = list_top - 16.0;
    c.text("时间", x + 22.0, hdr_y, 9.2, DIM, true, NUM, LEFT);
    c.text("级别", x + 92.0, hdr_y, 9.2, DIM, true, SANS, LEFT);
    c.text("事件", x + 148.0, hdr_y, 9.2, DIM, true, SANS, LEFT);
    if total == 0 {
        let cy = list_top + avail / 2.0 - 20.0;
        badge(c, x + w / 2.0, cy, 38.0, DIM, Icon::Pulse);
        c.text(
            if app.logs.is_empty() {
                "等待遥测事件…"
            } else {
                "当前筛选没有匹配日志"
            },
            x + w / 2.0,
            cy + 29.0,
            12.2,
            MUTED,
            false,
            SANS,
            CENTER,
        );
    } else {
        let offset = app.log_scroll.min(total.saturating_sub(1));
        let end = total - offset;
        let start = end.saturating_sub(cap_rows);
        let mut ry = list_top;
        for idx in start..end {
            let entry = &app.logs[filtered[idx]];
            if idx % 2 == 1 {
                c.fill_round(
                    x + 14.0,
                    ry - 2.0,
                    w - 28.0,
                    row_h,
                    RADIUS_SMALL,
                    rgb(16, 20, 24),
                );
            }
            let (col, label) = match entry.level {
                LogLevel::Info => (BLUE, "INFO"),
                LogLevel::Good => (LIME, "OK"),
                LogLevel::Warn => (ORANGE, "WARN"),
                LogLevel::Error => (RED, "ERR"),
                LogLevel::Action => (CYAN, "ACT"),
            };
            c.text(&entry.time, x + 22.0, ry + 3.0, 10.2, DIM, false, NUM, LEFT);
            c.fill_round(x + 88.0, ry + 2.0, 45.0, 17.0, 8.5, a(col, 24));
            c.text(label, x + 110.5, ry + 4.2, 8.8, col, true, NUM, CENTER);
            let fitted = fit_text(c, &entry.message, 10.8, false, w - 148.0 - 22.0);
            c.text(
                &fitted,
                x + 148.0,
                ry + 2.0,
                10.8,
                if matches!(entry.level, LogLevel::Error) {
                    rgb(230, 164, 170)
                } else {
                    TEXT_2
                },
                false,
                SANS,
                LEFT,
            );
            ry += row_h;
        }
        if start > 0 {
            let hint = format!("上方还有 {start} 条历史记录");
            c.text(&hint, x + w - 22.0, hdr_y, 9.2, MUTED, false, SANS, RIGHT);
        }
    }
    if let Some((msg, col, bg, ic)) = alert {
        let ay = y + h - 46.0;
        c.fill_round(x + 18.0, ay, w - 36.0, 32.0, 10.0, bg);
        c.stroke_round(x + 18.5, ay + 0.5, w - 37.0, 31.0, 10.0, a(col, 90), 1.0);
        icon(c, x + 36.0, ay + 16.0, 6.0, col, ic);
        let fitted = fit_text(c, &msg, 10.4, false, w - 36.0 - 50.0);
        c.text(
            &fitted,
            x + 50.0,
            ay + 8.0,
            10.4,
            if col == RED {
                rgb(232, 174, 178)
            } else if col == ORANGE {
                rgb(223, 192, 148)
            } else {
                TEXT_2
            },
            false,
            SANS,
            LEFT,
        );
    }
}
