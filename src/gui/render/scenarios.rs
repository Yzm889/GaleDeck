use super::super::app::{App, Hit, Page};
use super::super::gdi::{rgb, Canvas};
use super::super::theme::*;
use super::{effective_scenario, header_status, page_header, Area};
use crate::domain::*;

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let compact = area.h < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "场景中心",
        "一个开关同时调度固件热策略与处理器电源策略，也可开启按电源和游戏进程的自动托管",
        compact,
    );
    let active = effective_scenario(&app.snap);
    let (mode_title, mode_col) = match active {
        Some(s) => (format!("当前场景 · {}", s.name()), scenario_meta(s).accent),
        None => ("当前 · 固件热策略托管".to_string(), BLUE),
    };
    header_status(app, c, &area, &mode_title, mode_col, 0.0, area.y - 2.0);

    let gap = 12.0;
    let top = area.y + hh;
    // Five first-class scenarios share one row; no card is hidden off-screen.
    let cw = (area.w - gap * 4.0) / 5.0;
    let ch = if compact { 140.0 } else { 152.0 };
    for (i, sid) in ScenarioId::ALL.iter().enumerate() {
        let sx = area.x + i as f32 * (cw + gap);
        draw_scenario_card(app, c, sx, top, cw, ch, *sid);
    }

    let body_y = top + ch + gap;
    let body_h = (area.y + area.h - body_y).max(330.0);
    let left_w = (area.w * 0.61).floor();
    let right_w = area.w - left_w - gap;
    draw_detail_card(app, c, area.x, body_y, left_w, body_h, compact);
    draw_automation_card(
        app,
        c,
        area.x + left_w + gap,
        body_y,
        right_w,
        body_h,
        compact,
    );
}

fn scenario_active(app: &App, sid: ScenarioId) -> bool {
    effective_scenario(&app.snap) == Some(sid)
}

fn draw_scenario_card(
    app: &mut App,
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    sid: ScenarioId,
) {
    let meta = scenario_meta(sid);
    let hit = Hit::Scenario(sid);
    let active = scenario_active(app, sid);
    let hovered = app.hover == Some(hit);
    if active {
        c.fill_round(x, y, w, h, RADIUS_CARD, meta.deep);
        c.stroke_round(
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            RADIUS_CARD,
            a(meta.accent, 170),
            1.3,
        );
        c.fill_round_h(
            x + 18.0,
            y + 1.0,
            w - 36.0,
            3.0,
            1.5,
            a(meta.accent, 0),
            meta.accent,
        );
    } else {
        c.fill_round(
            x,
            y,
            w,
            h,
            RADIUS_CARD,
            if hovered { rgb(20, 25, 30) } else { PANEL },
        );
        c.stroke_round(
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            RADIUS_CARD,
            if hovered { a(meta.accent, 95) } else { BORDER },
            1.0,
        );
    }
    c.text(
        &format!("{} / {}", meta.index, meta.english),
        x + 18.0,
        y + 15.0,
        9.5,
        if active { meta.accent } else { DIM },
        true,
        NUM,
        LEFT,
    );
    badge(c, x + w - 34.0, y + 31.0, 34.0, meta.accent, meta.icon);
    c.text(sid.name(), x + 18.0, y + 38.0, 20.0, TEXT, true, SANS, LEFT);
    let lines = c.wrap(sid.tagline(), 10.6, false, SANS, w - 36.0);
    let mut ty = y + 77.0;
    for line in lines.iter().take(2) {
        c.text(
            line,
            x + 18.0,
            ty,
            10.6,
            if active { TEXT_2 } else { MUTED },
            false,
            SANS,
            LEFT,
        );
        ty += 15.0;
    }
    let cap = &app.snap.caps;
    let (pfg, ptext) = match sid.awcc_profile(cap) {
        Some(CUSTOM_PROFILE) => (a(meta.accent, 235), "GaleDeck 直驱".to_string()),
        Some(id) if cap.profiles.iter().any(|p| p.id == id) => {
            (a(meta.accent, 235), format!("AWCC 0x{id:02X}"))
        }
        Some(id) => (ORANGE, format!("0x{id:02X} 固件可能回退")),
        None => (CYAN, "GaleDeck 自定义".into()),
    };
    let chip_y = y + h - 32.0;
    let ctw = c.measure(&ptext, 9.8, false, SANS) + 18.0;
    let _ = ctw;
    chip(
        c,
        &ptext,
        x + 18.0,
        chip_y,
        pfg,
        if active { a(meta.accent, 22) } else { PANEL_2 },
        0,
        9.8,
    );
    if active && w >= 174.0 {
        let tag = "运行中";
        let tw = c.measure(tag, 9.8, true, SANS);
        dot(c, x + w - 22.0 - tw - 8.0, chip_y + 10.5, 3.0, meta.accent);
        c.text(
            tag,
            x + w - 20.0,
            chip_y + 3.0,
            9.8,
            meta.accent,
            true,
            SANS,
            RIGHT,
        );
    } else if active {
        dot(c, x + w - 22.0, chip_y + 10.5, 3.2, meta.accent);
    } else if hovered {
        c.text(
            "点击启用",
            x + w - 20.0,
            chip_y + 3.0,
            9.8,
            meta.accent,
            false,
            SANS,
            RIGHT,
        );
    }
    app.region(x, y, w, h, hit);
}

fn draw_detail_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    let s = &app.snap;
    let active = effective_scenario(s);
    let sel = active.unwrap_or(ScenarioId::Balanced);
    let meta = scenario_meta(sel);
    let is_live = active == Some(sel);
    badge(c, x + 44.0, y + 42.0, 40.0, meta.accent, meta.icon);
    c.text(
        &format!("{}方案", sel.name()),
        x + 74.0,
        y + 20.0,
        18.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        sel.tagline(),
        x + 74.0,
        y + 46.0,
        11.0,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let tag = if is_live {
        "当前生效"
    } else {
        "方案预览"
    };
    let tw = c.measure(tag, 10.0, false, SANS) + 20.0;
    chip(
        c,
        tag,
        x + w - 24.0 - tw,
        y + 24.0,
        if is_live { meta.accent } else { MUTED },
        if is_live { a(meta.accent, 24) } else { PANEL_2 },
        0,
        10.0,
    );
    c.fill_rect(x + 24.0, y + 78.0, w - 48.0, 1.0, rgb(25, 31, 37));

    // Firmware thermal profile
    c.text(
        "固件热策略",
        x + 24.0,
        y + 94.0,
        11.2,
        MUTED,
        true,
        SANS,
        LEFT,
    );
    let current = s.thermal.profile_id;
    let (cur_name, cur_en, cur_col) = profile_style(current);
    let tgt: String;
    let tgt_ok: bool;
    let mut tgt_detail = String::new();
    match sel.awcc_profile(&s.caps) {
        Some(CUSTOM_PROFILE) => {
            tgt = match sel {
                ScenarioId::Smart => "Custom · 0x00（智能闭环）".into(),
                ScenarioId::Manual => "Custom · 0x00（手动定速）".into(),
                _ => "Custom · 0x00（GaleDeck 直驱）".into(),
            };
            tgt_ok = true;
            tgt_detail = match sel {
                ScenarioId::Smart => "热策略切为 Custom；六点曲线是温度下限，智能模式再按 CPU/GPU 负载提前增风、缓降，并按需切换性能档。".into(),
                ScenarioId::Manual => "热策略切为 Custom；双风扇按手动占空比定速，温度保护仍可强制满转。".into(),
                _ => "热策略切为 Custom；GaleDeck 以 100% 占空比周期刷新双风扇，防止固件回落。".into(),
            };
        }
        Some(id) => {
            let known = s.caps.profiles.iter().any(|p| p.id == id);
            let (n, en, _) = profile_style(id);
            tgt = format!("{n} · 0x{id:02X} ({en})");
            tgt_ok = known;
            if !known {
                tgt_detail = format!("固件未报告 0x{id:02X}，将回退到可用的正常配置");
            } else if id == s.caps.balanced_profile && sel != ScenarioId::Balanced {
                tgt_detail = "该机型未提供此专用档位，实际复用固件均衡档".into();
            }
        }
        None => {
            tgt = "Custom 0x00 · 由 GaleDeck 接管风扇".into();
            tgt_ok = true;
            tgt_detail = "热策略已切换到自定义，风扇由本机智能闭环或手动占空比驱动。".into();
        }
    }
    let box_w = (w - 48.0 - 12.0) / 2.0;
    let by = y + 116.0;
    c.fill_round(x + 24.0, by, box_w, 62.0, 11.0, INSET);
    c.text(
        "当前固件回报",
        x + 38.0,
        by + 9.0,
        9.8,
        DIM,
        false,
        SANS,
        LEFT,
    );
    c.text(
        &format!("{cur_name}  ·  0x{current:02X}"),
        x + 38.0,
        by + 28.0,
        13.6,
        cur_col,
        true,
        SANS,
        LEFT,
    );
    c.text(
        cur_en,
        x + 38.0 + box_w - 28.0,
        by + 32.0,
        9.2,
        DIM,
        true,
        NUM,
        RIGHT,
    );
    let bx2 = x + 24.0 + box_w + 12.0;
    c.fill_round(bx2, by, box_w, 62.0, 11.0, INSET);
    c.text(
        "切换后应写入",
        bx2 + 14.0,
        by + 9.0,
        9.8,
        DIM,
        false,
        SANS,
        LEFT,
    );
    c.text(
        &tgt,
        bx2 + 14.0,
        by + 28.0,
        13.2,
        if tgt_ok { meta.accent } else { ORANGE },
        true,
        SANS,
        LEFT,
    );

    // Linked power settings
    let py = by + 86.0;
    c.text(
        "联动电源策略（写入 Windows 当前电源方案）",
        x + 24.0,
        py,
        11.2,
        MUTED,
        true,
        SANS,
        LEFT,
    );
    let rows_y = py + 24.0;
    let row_h = 74.0;
    if let Some(p) = sel.power() {
        let p = p.clamped();
        let cols = [
            ("接通电源 AC", p.boost_ac, p.epp_ac, p.max_ac, LIME),
            ("仅用电池 DC", p.boost_dc, p.epp_dc, p.max_dc, LIME),
        ];
        let col_gap = 12.0;
        let col_w = (w - 48.0 - col_gap) / 2.0;
        for (i, (title, boost, epp, maxp, accent)) in cols.iter().enumerate() {
            let cx = x + 24.0 + i as f32 * (col_w + col_gap);
            c.fill_round(cx, rows_y, col_w, row_h, 11.0, INSET);
            c.fill_round(cx + 12.0, rows_y + 12.0, 3.0, row_h - 24.0, 1.5, *accent);
            c.text(
                title,
                cx + 24.0,
                rows_y + 10.0,
                10.8,
                *accent,
                true,
                SANS,
                LEFT,
            );
            let line = format!(
                "睿频 {}  ·  EPP {}  ·  频率上限 {}%",
                super::super::theme::boost_name(*boost),
                epp,
                maxp
            );
            c.text(
                &line,
                cx + 24.0,
                rows_y + 31.0,
                if compact { 10.4 } else { 12.0 },
                TEXT,
                true,
                SANS,
                LEFT,
            );
            let desc = format!("最大睿频：{}", super::super::theme::boost_desc(*boost));
            c.text(&desc, cx + 24.0, rows_y + 50.0, 9.6, DIM, false, SANS, LEFT);
        }
    } else {
        c.fill_round(x + 24.0, rows_y, w - 48.0, row_h, 11.0, INSET);
        c.text(
            "自定义模式不改写处理器电源策略。",
            x + 40.0,
            rows_y + 13.0,
            12.2,
            TEXT_2,
            true,
            SANS,
            LEFT,
        );
        c.text(
            "风扇由散热工坊的智能闭环或手动定速接管；如需自定义睿频与 EPP，请前往电源调校页面。",
            x + 40.0,
            rows_y + 35.0,
            10.4,
            MUTED,
            false,
            SANS,
            LEFT,
        );
    }

    // Bottom contextual notes (only when vertical room exists)
    let note_y = rows_y + row_h + 18.0;
    if note_y + 36.0 < y + h - 8.0 {
        let limit = y + h - 14.0 - note_y;
        let note = if !tgt_detail.is_empty() {
            tgt_detail.clone()
        } else if sel == ScenarioId::GMode {
            "G 模式以 Custom 热策略直驱双风扇 100% 满转并周期保活，同时联动 CPU 与 NVIDIA 调校；建议接通电源。".into()
        } else if sel == ScenarioId::Smart {
            "智能模式日常按负载提前增风并平滑缓降；接通电源且持续高负载时，自动进入 CPU/GPU 高性能档，负载回落、离电或高温时还原。".into()
        } else if sel == ScenarioId::Manual {
            "手动模式不主动调整 CPU/GPU 频率与功耗；双风扇按设定占空比运行，温度保护始终优先。"
                .into()
        } else if sel == ScenarioId::Custom {
            "自定义模式由 GaleDeck 直接驱动风扇，可前往散热工坊调整六点曲线或手动占空比。".into()
        } else {
            "场景切换后可前往电源调校页继续微调；每次写入前的原始状态都会记录在回滚基线中。".into()
        };
        let lines = c.wrap(&note, 10.3, false, SANS, w - 64.0);
        let mut ny = note_y;
        for line in lines.iter().take(2) {
            if ny + 15.0 <= note_y + limit + 6.0 {
                icon(
                    c,
                    x + 32.0,
                    ny + 7.0,
                    5.8,
                    if tgt_ok { CYAN } else { ORANGE },
                    Icon::Shield,
                );
                c.text(
                    line,
                    x + 46.0,
                    ny,
                    10.3,
                    if tgt_ok { TEXT_2 } else { ORANGE },
                    false,
                    SANS,
                    LEFT,
                );
                ny += 16.0;
            }
        }
        let _ = compact;
    }
    let _ = Page::Scenarios;
}

fn draw_automation_card(
    app: &mut App,
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    compact: bool,
) {
    card(c, x, y, w, h, 8.0);
    c.text(
        "自动模式策略",
        x + 22.0,
        y + (if compact { 13.0 } else { 16.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "所有规则只在本进程运行时生效；退出程序不会残留后台服务",
        x + 22.0,
        y + (if compact { 36.0 } else { 42.0 }),
        10.6,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    c.fill_rect(x + 22.0, y + 66.0, w - 44.0, 1.0, rgb(25, 31, 37));
    let rows = [
        (
            Hit::AutoMain,
            "自动模式总开关",
            "关闭后手动锁定当前状态，可随时再开启",
            app.snap.auto_enabled,
            LIME,
            Icon::Shield,
        ),
        (
            Hit::AutoGame,
            "游戏自动 G 模式",
            "接通电源且前台命中游戏进程",
            app.snap.auto_game,
            LIME,
            Icon::Gamepad,
        ),
        (
            Hit::AutoBattery,
            "离电自动安静",
            "拔掉电源后低负载自动进入安静档",
            app.snap.auto_battery,
            LIME,
            Icon::Battery,
        ),
        (
            Hit::PowerLink,
            "场景联动电源策略",
            "场景或自动档位联动 CPU/GPU 调校",
            app.snap.power_link,
            BLUE,
            Icon::Power,
        ),
    ];
    let btn_h = 40.0;
    let btn_y = y + h - (if compact { 50.0 } else { 56.0 });
    let area_top = y + 72.0;
    let area_h = (btn_y - 18.0 - area_top).max(160.0);
    let row_h = (area_h / rows.len() as f32).clamp(46.0, 64.0);
    for (i, (hit, title, desc, on, accent, ic)) in rows.iter().enumerate() {
        let ry = area_top + i as f32 * row_h;
        let hovered = app.hover == Some(*hit);
        if hovered {
            c.fill_round(x + 16.0, ry, w - 32.0, row_h - 4.0, 10.0, PANEL_2);
        }
        let cy = ry + (row_h - 4.0) / 2.0;
        badge(
            c,
            x + 36.0,
            cy,
            30.0,
            if *on { *accent } else { MUTED },
            *ic,
        );
        c.text(title, x + 60.0, cy - 14.0, 12.6, TEXT, true, SANS, LEFT);
        c.text(desc, x + 60.0, cy + 4.0, 10.2, MUTED, false, SANS, LEFT);
        toggle(c, x + w - 22.0 - 46.0, cy - 13.0, *on, *accent);
        app.region(x + 16.0, ry, w - 32.0, row_h - 4.0, *hit);
    }
    if btn_y - 28.0 > area_top + row_h * rows.len() as f32 {
        let status_y = (btn_y - 30.0).max(area_top + row_h * rows.len() as f32 + 6.0);
        if status_y < btn_y - 14.0 {
            let (col, txt) = if app.snap.rollback_available {
                (LIME, "已捕获接管前基线，可随时一键回滚")
            } else {
                (MUTED, "尚未接管硬件：切换场景时会自动保存回滚基线")
            };
            c.fill_round(x + 22.0, status_y, w - 44.0, 26.0, RADIUS_CONTROL, INSET);
            dot(c, x + 36.0, status_y + 13.0, 2.8, col);
            c.text(
                txt,
                x + 46.0,
                status_y + 5.0,
                9.9,
                TEXT_2,
                false,
                SANS,
                LEFT,
            );
        }
    }
    let rollback_available = app.snap.rollback_available;
    let hovered = rollback_available && app.hover == Some(Hit::Restore);
    button(
        c,
        x + 22.0,
        btn_y,
        w - 44.0,
        btn_h,
        if rollback_available {
            "恢复接管前状态（回滚）"
        } else {
            "尚未接管硬件 · 无需回滚"
        },
        ButtonKind::Secondary,
        hovered,
        rollback_available,
    );
    if rollback_available {
        app.region(x + 22.0, btn_y, w - 44.0, btn_h, Hit::Restore);
    }
}
