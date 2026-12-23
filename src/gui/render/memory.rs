//! Memory optimisation page. Mirrors the native policy in `crate::memory`:
//! pressure overview, automatic trigger + cooldown, manual scopes and the last
//! cleanup report. All controls are driven by snapshots from the worker, so the
//! page never assumes a command succeeded before the backend confirms it.

use super::super::app::{clock_from_ms, App, Hit};
use super::super::gdi::{rgb, Canvas};
use super::super::theme::*;
use super::{header_status, page_header, Area};
use crate::domain::*;
use crate::memory::{automatic_mask, format_bytes, CleanTrigger, MemoryStatus, MASK_ALL, SCOPES};

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let s = app.snap.clone();
    let compact = area.h < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "内存优化",
        "按物理内存压力自动回收空闲工作集与缓存；借鉴 Mem Reduct 的范围划分、阈值触发与冷却策略",
        compact,
    );
    let m = &s.memory;
    let (status, color) = if !m.supported {
        ("内存读取不可用".to_string(), MUTED)
    } else if m.auto_enabled {
        (
            format!(
                "{}{} · {}% / {} 分钟",
                if m.simulated {
                    "模拟自动"
                } else {
                    "自动清理"
                },
                "",
                m.threshold_pct,
                m.interval_min
            ),
            LIME,
        )
    } else {
        (
            if m.simulated {
                "模拟数据 · 自动关闭".to_string()
            } else {
                "自动清理关闭 · 仅手动".to_string()
            },
            MUTED,
        )
    };
    header_status(app, c, &area, &status, color, 0.0, area.y - 2.0);

    let top = area.y + hh;
    let content_h = (area.y + area.h - top).max(300.0);
    let top_h = if compact { 172.0 } else { 186.0 };
    let gap = 14.0;
    let left_w = (area.w * 0.41).clamp(336.0, 480.0).min(area.w - 350.0);
    let right_w = area.w - left_w - gap;
    draw_pressure(app, c, &s, area.x, top, left_w, top_h);
    draw_policy(
        app,
        c,
        &s,
        area.x + left_w + gap,
        top,
        right_w,
        top_h,
        compact,
    );

    let bottom_y = top + top_h + gap;
    let bottom_h = (content_h - top_h - gap).max(250.0);
    let scopes_w = ((area.w - gap) * 0.43).clamp(318.0, 475.0);
    let report_x = area.x + scopes_w + gap;
    draw_scopes(app, c, &s, area.x, bottom_y, scopes_w, bottom_h, compact);
    draw_report(
        app,
        c,
        &s,
        report_x,
        bottom_y,
        area.w - scopes_w - gap,
        bottom_h,
        compact,
    );
}

fn pressure_color(m: &MemoryStatus) -> u32 {
    if m.used_pct >= 95.0 {
        RED
    } else if m.used_pct >= m.threshold_pct as f32 {
        ORANGE
    } else {
        LIME
    }
}

fn draw_pressure(app: &mut App, c: &mut Canvas, s: &Snapshot, x: f32, y: f32, w: f32, h: f32) {
    let m = &s.memory;
    card(c, x, y, w, h, 8.0);
    c.text(
        "物理内存压力",
        x + 24.0,
        y + 15.0,
        15.5,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let tag = if !m.supported {
        "不可用"
    } else if m.simulated {
        "模拟演示"
    } else {
        "实时采样"
    };
    let tag_col = if m.supported { CYAN } else { ORANGE };
    let tag_w = c.measure(tag, 9.7, false, SANS) + 26.0;
    c.fill_round(
        x + w - 22.0 - tag_w,
        y + 14.0,
        tag_w,
        22.0,
        11.0,
        a(tag_col, 20),
    );
    dot(c, x + w - 22.0 - tag_w + 11.0, y + 25.0, 2.4, tag_col);
    c.text(
        tag,
        x + w - 22.0 - tag_w + 18.0,
        y + 17.5,
        9.7,
        tag_col,
        false,
        SANS,
        LEFT,
    );

    let accent = pressure_color(m);
    let pct_text = if m.supported {
        format!("{:.0}", m.used_pct)
    } else {
        "--".into()
    };
    c.text(
        &pct_text,
        x + 22.0,
        y + 37.0,
        46.0,
        if m.supported { TEXT } else { DIM },
        true,
        NUM,
        LEFT,
    );
    let pct_w = c.measure(&pct_text, 46.0, true, NUM);
    c.text(
        "%",
        x + 26.0 + pct_w,
        y + 58.0,
        19.0,
        accent,
        true,
        NUM,
        LEFT,
    );

    // Right-hand columns keep the details scannable without squeezing the hero.
    c.text(
        &format!(
            "可用  {}",
            if m.supported {
                format_bytes(m.available_bytes)
            } else {
                "--".into()
            }
        ),
        x + w - 22.0,
        y + 49.0,
        11.2,
        TEXT_2,
        false,
        SANS,
        RIGHT,
    );
    c.text(
        &format!(
            "提交  {} / {}",
            format_bytes(m.committed_bytes),
            format_bytes(m.commit_limit_bytes)
        ),
        x + w - 22.0,
        y + 68.0,
        10.3,
        MUTED,
        false,
        SANS,
        RIGHT,
    );

    let bar_y = y + h - 68.0;
    progress(
        c,
        x + 24.0,
        bar_y,
        w - 48.0,
        8.0,
        if m.supported { m.used_pct } else { 0.0 },
        accent,
    );
    let used_label = format!(
        "已用 {} / {}",
        format_bytes(m.used_bytes),
        format_bytes(m.total_bytes)
    );
    let used_w = c.measure(&used_label, 10.0, false, SANS);
    c.text(
        &used_label,
        x + 24.0,
        bar_y + 16.0,
        10.0,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.text(
        &format!("缓存 {}", format_bytes(m.cache_bytes)),
        x + 24.0 + used_w + 18.0,
        bar_y + 16.0,
        10.0,
        DIM,
        false,
        SANS,
        LEFT,
    );

    let bw = 106.0;
    let bh = 32.0;
    let bx = x + w - 22.0 - bw;
    let by = y + h - 45.0;
    let enabled = m.supported;
    button(
        c,
        bx,
        by,
        bw,
        bh,
        "立即清理",
        ButtonKind::Primary,
        app.hover == Some(Hit::CleanMemory),
        enabled,
    );
    app.region(bx, by, bw, bh, Hit::CleanMemory);

    // A small cooldown caption only appears while it is actually binding.
    if let Some(next) = m.next_clean_ms {
        if m.auto_enabled && next > s.wall_ms {
            c.text(
                &format!("冷却至 {}", clock_from_ms(next)),
                x + 24.0,
                by + 9.0,
                9.8,
                MUTED,
                false,
                SANS,
                LEFT,
            );
        }
    }
}

fn draw_policy(
    app: &mut App,
    c: &mut Canvas,
    s: &Snapshot,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    _compact: bool,
) {
    let m = &s.memory;
    card(c, x, y, w, h, 8.0);
    c.text(
        "自动清理策略",
        x + 24.0,
        y + 14.0,
        16.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "达到阈值后在冷却允许时自动回收，后台仅在控制线程内执行",
        x + 24.0,
        y + 36.0,
        9.9,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let tx = x + w - 24.0 - 46.0;
    toggle(c, tx, y + 17.0, m.auto_enabled, LIME);
    app.region(tx - 8.0, y + 11.0, 62.0, 38.0, Hit::MemoryAuto);

    // Threshold presets. Config can hold any 60..95 value; the current value
    // is always displayed in the header status pill and on the report.
    let row_h = 25.0;
    let chip_y1 = y + 61.0;
    c.text(
        "触发阈值",
        x + 24.0,
        chip_y1 + 6.0,
        10.8,
        TEXT_2,
        true,
        SANS,
        LEFT,
    );
    let mut cx = x + 104.0;
    for pct in [75u8, 80, 85, 90, 95] {
        let label = format!("{pct}%");
        let cw = c.measure(&label, 10.2, false, SANS) + 20.0;
        let active = m.threshold_pct == pct;
        let hovered = app.hover == Some(Hit::MemoryThreshold(pct));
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
        chip(c, &label, cx, chip_y1, fg, bg, bd, 10.2);
        app.region(cx, chip_y1, cw, row_h, Hit::MemoryThreshold(pct));
        cx += cw + 6.0;
    }

    let chip_y2 = y + 94.0;
    c.text(
        "最短间隔",
        x + 24.0,
        chip_y2 + 6.0,
        10.8,
        TEXT_2,
        true,
        SANS,
        LEFT,
    );
    cx = x + 104.0;
    for minutes in [5u32, 15, 30, 60, 120] {
        let label = format!("{minutes} 分钟");
        let cw = c.measure(&label, 10.2, false, SANS) + 20.0;
        if cx + cw > x + w - 20.0 {
            break;
        }
        let active = m.interval_min == minutes;
        let hovered = app.hover == Some(Hit::MemoryInterval(minutes));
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
        chip(c, &label, cx, chip_y2, fg, bg, bd, 10.2);
        app.region(cx, chip_y2, cw, row_h, Hit::MemoryInterval(minutes));
        cx += cw + 6.0;
    }

    divider(c, x + 24.0, y + 128.0, w - 48.0);
    let safe = automatic_mask(m.mask & MASK_ALL);
    let safe_count = safe.count_ones();
    c.text(
        &format!(
            "自动范围 {} 项安全清理 · 手动范围 {} 项",
            safe_count,
            (m.mask & MASK_ALL).count_ones()
        ),
        x + 24.0,
        y + 136.0,
        10.0,
        TEXT_2,
        false,
        SANS,
        LEFT,
    );
    c.text(
        "全量待机列表与修改页列表是深度项：只随手动清理执行，不会被自动清理触发。",
        x + 24.0,
        y + 153.0,
        9.5,
        MUTED,
        false,
        SANS,
        LEFT,
    );
}

fn draw_scopes(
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
    c.text("清理范围", x + 22.0, y + 13.0, 16.0, TEXT, true, SANS, LEFT);
    c.text(
        "勾选项用于手动清理；自动清理始终跳过带橙色标记的深度项",
        x + 22.0,
        y + 35.0,
        9.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let mask = s.memory.mask & MASK_ALL;
    c.text(
        &format!("0x{mask:02X}"),
        x + w - 20.0,
        y + 17.0,
        10.5,
        LIME,
        true,
        NUM,
        RIGHT,
    );
    divider(c, x + 22.0, y + 57.0, w - 44.0);

    let start = y + 62.0;
    let row_h = if compact {
        34.0
    } else {
        ((h - 68.0) / SCOPES.len() as f32).clamp(34.0, 47.0)
    };
    let show_detail = !compact && row_h >= 39.0;
    for (idx, scope) in SCOPES.iter().enumerate() {
        let ry = start + idx as f32 * row_h;
        if ry + row_h > y + h - 4.0 {
            break;
        }
        let cy = ry + row_h / 2.0;
        let checked = mask & scope.mask() != 0;
        let hovered = app.hover == Some(Hit::MemoryScope(idx));
        if hovered {
            c.fill_round(x + 12.0, ry + 2.0, w - 24.0, row_h - 4.0, 9.0, PANEL_2);
        }
        let box_x = x + 25.0;
        let box_y = cy - 9.0;
        c.fill_round(
            box_x,
            box_y,
            18.0,
            18.0,
            5.0,
            if checked { a(LIME, 38) } else { INSET },
        );
        c.stroke_round(
            box_x + 0.5,
            box_y + 0.5,
            17.0,
            17.0,
            5.0,
            if checked { a(LIME, 200) } else { BORDER_2 },
            1.0,
        );
        if checked {
            icon(c, box_x + 9.0, box_y + 9.0, 6.5, LIME, Icon::Check);
        }
        let title_col = if checked { TEXT } else { TEXT_2 };
        if show_detail {
            c.text(
                scope.label(),
                x + 52.0,
                ry + 3.0,
                11.8,
                title_col,
                true,
                SANS,
                LEFT,
            );
            c.text(
                scope.detail(),
                x + 52.0,
                ry + 20.0,
                9.3,
                MUTED,
                false,
                SANS,
                LEFT,
            );
        } else {
            c.text(
                scope.label(),
                x + 52.0,
                cy - 7.5,
                11.5,
                title_col,
                true,
                SANS,
                LEFT,
            );
        }
        if scope.is_deep() {
            c.text(
                "仅手动",
                x + w - 20.0,
                cy - 6.5,
                9.4,
                ORANGE,
                true,
                SANS,
                RIGHT,
            );
        }
        if idx + 1 < SCOPES.len() {
            c.fill_rect(x + 24.0, ry + row_h - 0.5, w - 48.0, 1.0, rgb(28, 35, 42));
        }
        app.region(x + 12.0, ry, w - 24.0, row_h, Hit::MemoryScope(idx));
    }
}

fn draw_report(
    app: &mut App,
    c: &mut Canvas,
    s: &Snapshot,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    compact: bool,
) {
    let _ = app;
    let m = &s.memory;
    card(c, x, y, w, h, 8.0);
    c.text(
        "最近一次清理",
        x + 22.0,
        y + 13.0,
        16.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "记录实际下发范围、内存变化与每项结果；释放量以清理前后占用之差为准",
        x + 22.0,
        y + 35.0,
        9.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    divider(c, x + 22.0, y + 57.0, w - 44.0);

    let Some(r) = &m.last_result else {
        badge(c, x + 42.0, y + 94.0, 34.0, LIME, Icon::Memory);
        c.text(
            "尚未执行清理",
            x + 66.0,
            y + 75.0,
            14.0,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        c.text(
            if m.supported {
                "点击左侧「立即清理」回收所选范围；开启自动清理后将在首次超过阈值时触发"
            } else {
                "当前环境没有可用的物理内存读数；启用模拟模式可以预览界面与策略效果"
            },
            x + 66.0,
            y + 97.0,
            10.2,
            MUTED,
            false,
            SANS,
            LEFT,
        );
        return;
    };

    let accent = if r.ok { LIME } else { ORANGE };
    badge(
        c,
        x + 40.0,
        y + 85.0,
        32.0,
        accent,
        if r.ok { Icon::Check } else { Icon::Warning },
    );
    c.text(
        &format!("释放 {}", format_bytes(r.released)),
        x + 64.0,
        y + 65.0,
        18.5,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let trigger = r.trigger.label();
    let tcol = if r.trigger == CleanTrigger::Auto {
        CYAN
    } else {
        LIME
    };
    let tw = c.measure(trigger, 9.8, false, SANS) + 22.0;
    chip(
        c,
        trigger,
        x + w - 20.0 - tw,
        y + 65.0,
        tcol,
        a(tcol, 22),
        a(tcol, 90),
        9.8,
    );
    if r.simulated {
        c.text(
            "模拟",
            x + w - 28.0 - tw,
            y + 70.0,
            9.5,
            CYAN,
            false,
            SANS,
            RIGHT,
        );
    }
    c.text(
        &format!(
            "{}  ·  {}% → {}%  ·  {} ms",
            clock_from_ms(r.at_ms),
            r.before_pct.round() as u8,
            r.after_pct.round() as u8,
            r.duration_ms
        ),
        x + 64.0,
        y + 92.0,
        10.0,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.text(
        &format!(
            "完成 {} 项{}",
            r.steps.len(),
            if r.failed_steps() > 0 {
                format!(" · 失败 {} 项", r.failed_steps())
            } else {
                String::new()
            }
        ),
        x + w - 20.0,
        y + 92.0,
        10.0,
        accent,
        false,
        SANS,
        RIGHT,
    );
    c.text(
        &format!(
            "实际范围 0x{:02X} / 请求 0x{:02X}",
            r.applied_mask, r.requested_mask
        ),
        x + 64.0,
        y + 109.0,
        9.4,
        DIM,
        false,
        SANS,
        LEFT,
    );

    let list_y = y + 128.0;
    let row_h = if compact || h < 420.0 { 23.0 } else { 27.0 };
    let available = (y + h - list_y - 8.0).max(0.0);
    let max_rows = ((available / row_h).floor() as usize).max(1);
    let show_detail = row_h >= 27.0;
    for (idx, step) in r.steps.iter().enumerate() {
        if idx >= max_rows {
            let more = r.steps.len() - idx;
            c.text(
                &format!("另有 {more} 项结果已写入日志"),
                x + 26.0,
                list_y + idx as f32 * row_h,
                9.6,
                DIM,
                false,
                SANS,
                LEFT,
            );
            break;
        }
        let ry = list_y + idx as f32 * row_h;
        let col = if step.ok { LIME } else { ORANGE };
        dot(c, x + 30.0, ry + 8.0, 2.8, col);
        c.text(
            step.scope.label(),
            x + 42.0,
            if show_detail { ry + 0.0 } else { ry + 3.0 },
            10.8,
            if step.ok { TEXT_2 } else { ORANGE },
            true,
            SANS,
            LEFT,
        );
        if show_detail {
            let detail = if step.detail.chars().count() > 46 {
                let mut short: String = step.detail.chars().take(46).collect();
                short.push('…');
                short
            } else {
                step.detail.clone()
            };
            c.text(&detail, x + 164.0, ry + 2.0, 9.4, MUTED, false, SANS, LEFT);
        } else {
            let short = if step.detail.chars().count() > 24 {
                let mut s: String = step.detail.chars().take(24).collect();
                s.push('…');
                s
            } else {
                step.detail.clone()
            };
            c.text(&short, x + 142.0, ry + 3.0, 9.3, MUTED, false, SANS, LEFT);
        }
    }
}
