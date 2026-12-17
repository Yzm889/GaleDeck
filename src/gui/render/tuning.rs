use super::super::app::{App, Hit, SliderId};
use super::super::gdi::{rgb, Canvas};
use super::super::theme::*;
use super::{header_status, page_header, Area};
use crate::domain::*;

#[derive(Clone, Copy, PartialEq)]
enum Channel {
    Ac,
    Dc,
}

pub fn render(app: &mut App, c: &mut Canvas, area: Area) {
    let compact = area.h < 700.0;
    let hh = page_header(
        app,
        c,
        &area,
        "性能调校",
        "睿频加速 · 能效偏好 · 频率上限，一套界面同时管好插电与电池",
        compact,
    );
    let on_ac = app.snap.system.on_ac;
    let col = if on_ac { ORANGE } else { CYAN };
    let src = if on_ac {
        "接通电源 AC"
    } else {
        "电池供电 DC"
    };
    header_status(
        app,
        c,
        &area,
        &format!("当前 · {src}"),
        col,
        0.0,
        area.y - 2.0,
    );
    if let Some(msg) = app.fatal.clone() {
        let _ = msg;
    }
    let gap = 16.0;
    let top = area.y + hh;
    let h = (area.h - hh).max(430.0);
    let right_w = 354.0;
    let main_w = area.w - right_w - gap;
    draw_tuner_card(app, c, area.x, top, main_w, h, compact);
    draw_presets_card(app, c, area.x + main_w + gap, top, right_w, h, compact);
}

fn draw_tuner_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 20.0);
    c.text(
        "处理器电源策略",
        x + 24.0,
        y + (if compact { 14.0 } else { 17.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "直接映射到当前 Windows 电源方案的 PROCESSOR_SETTINGS 子项，不需要安装驱动或服务",
        x + 24.0,
        y + (if compact { 38.0 } else { 44.0 }),
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    if app.power_dirty {
        let text = "有未应用的更改";
        let tw = c.measure(text, 10.2, false, SANS) + 20.0;
        chip(
            c,
            text,
            x + w - 24.0 - tw,
            y + 17.0,
            ORANGE,
            a(ORANGE, 24),
            0,
            10.2,
        );
    }

    let btn_h = 42.0;
    let btn_y = y + h - 58.0;
    let panel_y = y + 78.0;
    let panel_h = (btn_y - 16.0 - panel_y).max(320.0);
    let inner_x = x + 24.0;
    let inner_w = w - 48.0;
    let col_gap = 14.0;
    let col_w = (inner_w - col_gap) / 2.0;
    draw_channel(app, c, inner_x, panel_y, col_w, panel_h, Channel::Ac);
    draw_channel(
        app,
        c,
        inner_x + col_w + col_gap,
        panel_y,
        col_w,
        panel_h,
        Channel::Dc,
    );

    let apply_hover = app.hover == Some(Hit::ApplyPower);
    button(
        c,
        x + 24.0,
        btn_y,
        186.0,
        btn_h,
        "应用调校到系统",
        ButtonKind::Primary,
        apply_hover,
        true,
    );
    app.region(x + 24.0, btn_y, 186.0, btn_h, Hit::ApplyPower);
    let reset_hover = app.hover == Some(Hit::ResetPower);
    button(
        c,
        x + 220.0,
        btn_y,
        134.0,
        btn_h,
        "还原草稿",
        ButtonKind::Secondary,
        reset_hover,
        true,
    );
    app.region(x + 220.0, btn_y, 134.0, btn_h, Hit::ResetPower);
    let info_x = x + 370.0;
    let info_w = x + w - 24.0 - info_x;
    if info_w > 180.0 {
        let _ = info_w;
        dot(
            c,
            info_x + 6.0,
            btn_y + btn_h / 2.0,
            3.0,
            if app.power_dirty { ORANGE } else { LIME },
        );
        let line = if app.power_dirty {
            "草稿仅在本页生效，点击左侧按钮后写入系统"
        } else {
            "已与系统当前策略同步"
        };
        c.text(
            line,
            info_x + 18.0,
            btn_y + btn_h / 2.0 - 8.0,
            11.0,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
    }
}

fn draw_channel(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, ch: Channel) {
    let on_ac = ch == Channel::Ac;
    let accent = if on_ac { ORANGE } else { CYAN };
    c.fill_round(x, y, w, h, 15.0, INSET);
    c.stroke_round(
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        15.0,
        rgb(25, 38, 54),
        1.0,
    );

    let label = if on_ac {
        "接通电源"
    } else {
        "仅用电池"
    };
    let code = if on_ac { "AC" } else { "DC" };
    let ic = if on_ac { Icon::Bolt } else { Icon::Battery };
    badge(c, x + 30.0, y + 30.0, 32.0, accent, ic);
    c.text(label, x + 54.0, y + 17.0, 14.0, TEXT, true, SANS, LEFT);
    let label_w = c.measure(label, 14.0, true, SANS);
    c.text(
        code,
        x + 54.0 + label_w + 7.0,
        y + 20.0,
        10.0,
        accent,
        true,
        NUM,
        LEFT,
    );
    let active = app.snap.system.on_ac == on_ac;
    let tag = if active {
        "当前生效"
    } else {
        "待机通道"
    };
    let tw = c.measure(tag, 9.8, false, SANS) + 18.0;
    chip(
        c,
        tag,
        x + w - 16.0 - tw,
        y + 18.0,
        if active { accent } else { MUTED },
        if active { a(accent, 24) } else { PANEL_2 },
        0,
        9.8,
    );

    let boost = if on_ac {
        app.power_draft.boost_ac
    } else {
        app.power_draft.boost_dc
    };
    let epp = if on_ac {
        app.power_draft.epp_ac
    } else {
        app.power_draft.epp_dc
    };
    let maxp = if on_ac {
        app.power_draft.max_ac
    } else {
        app.power_draft.max_dc
    };
    let ix = x + 16.0;
    let iw = w - 32.0;

    c.text("睿频加速模式", ix, y + 61.0, 11.0, MUTED, false, SANS, LEFT);
    c.text(
        super::super::theme::boost_name(boost),
        x + w - 16.0,
        y + 58.0,
        11.0,
        accent,
        true,
        SANS,
        RIGHT,
    );

    let labels = ["关闭", "启用", "标准", "高效", "增强", "极速", "保障"];
    let gap = 6.0;
    let bw = (iw - gap * 3.0) / 4.0;
    let bh = 34.0;
    for v in 0u32..7 {
        let row = (v / 4) as f32;
        let col = (v % 4) as f32;
        let bx = ix + col * (bw + gap);
        let by = y + 82.0 + row * (bh + 6.0);
        let hit = if on_ac {
            Hit::BoostAc(v)
        } else {
            Hit::BoostDc(v)
        };
        let selected = if on_ac {
            app.power_draft.boost_ac == v
        } else {
            app.power_draft.boost_dc == v
        };
        let hovered = app.hover == Some(hit);
        if selected {
            c.fill_round(bx, by, bw, bh, 9.0, a(accent, 30));
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                bw - 1.0,
                bh - 1.0,
                9.0,
                a(accent, 165),
                1.1,
            );
        } else {
            c.fill_round(
                bx,
                by,
                bw,
                bh,
                9.0,
                if hovered {
                    rgb(27, 42, 60)
                } else {
                    rgb(18, 29, 43)
                },
            );
            c.stroke_round(
                bx + 0.5,
                by + 0.5,
                bw - 1.0,
                bh - 1.0,
                9.0,
                if hovered {
                    a(accent, 90)
                } else {
                    rgb(30, 45, 63)
                },
                1.0,
            );
        }
        c.text(
            labels[v as usize],
            bx + bw / 2.0,
            by + 8.5,
            11.8,
            if selected {
                accent
            } else if hovered {
                TEXT
            } else {
                TEXT_2
            },
            selected,
            SANS,
            CENTER,
        );
        app.region(bx, by, bw, bh, hit);
    }
    c.text(
        super::super::theme::boost_desc(boost),
        ix,
        y + 167.0,
        10.2,
        DIM,
        false,
        SANS,
        LEFT,
    );

    let extra = ((h - 372.0) * 0.32).clamp(0.0, 48.0);
    let epp_y = y + 202.0 + extra * 0.55;
    c.text("能效偏好 EPP", ix, epp_y, 12.2, TEXT_2, true, SANS, LEFT);
    let epp_word = if epp <= 20 {
        "偏向性能"
    } else if epp >= 70 {
        "偏向能效"
    } else {
        "均衡"
    };
    c.text(
        &format!("{epp}  ·  {epp_word}"),
        x + w - 16.0,
        epp_y - 3.0,
        16.5,
        accent,
        true,
        NUM,
        RIGHT,
    );
    let epp_hit = Hit::Slider(if on_ac {
        SliderId::EppAc
    } else {
        SliderId::EppDc
    });
    let epp_hover = app.hover == Some(epp_hit)
        || app.drag
            == Some(if on_ac {
                SliderId::EppAc
            } else {
                SliderId::EppDc
            });
    slider(
        c,
        ix,
        epp_y + 30.0,
        iw,
        epp as f32 / 100.0,
        accent,
        epp_hover,
    );
    c.text(
        "0 · 性能优先",
        ix,
        epp_y + 44.0,
        9.4,
        DIM,
        false,
        SANS,
        LEFT,
    );
    c.text(
        "50 · 平衡",
        ix + iw / 2.0,
        epp_y + 44.0,
        9.4,
        DIM,
        false,
        SANS,
        CENTER,
    );
    c.text(
        "100 · 能效优先",
        ix + iw,
        epp_y + 44.0,
        9.4,
        DIM,
        false,
        SANS,
        RIGHT,
    );
    app.region(ix, epp_y + 20.0, iw, 28.0, epp_hit);

    let max_y = y + 278.0 + extra;
    c.text("最大频率上限", ix, max_y, 12.2, TEXT_2, true, SANS, LEFT);
    c.text(
        &format!("{maxp}%"),
        x + w - 16.0,
        max_y - 4.0,
        17.5,
        accent,
        true,
        NUM,
        RIGHT,
    );
    let max_id = if on_ac {
        SliderId::MaxAc
    } else {
        SliderId::MaxDc
    };
    let max_hit = Hit::Slider(max_id);
    let max_hover = app.hover == Some(max_hit) || app.drag == Some(max_id);
    let frac = (maxp.saturating_sub(25)) as f32 / 75.0;
    slider(c, ix, max_y + 30.0, iw, frac, accent, max_hover);
    c.text("25% · 节能", ix, max_y + 44.0, 9.4, DIM, false, SANS, LEFT);
    c.text(
        "100% · 不限制",
        ix + iw,
        max_y + 44.0,
        9.4,
        DIM,
        false,
        SANS,
        RIGHT,
    );
    app.region(ix, max_y + 20.0, iw, 28.0, max_hit);

    // Bottom diagnostic summary, anchored to the panel footer.
    let note_y = y + h - 46.0;
    if note_y > max_y + 70.0 {
        c.fill_rect(ix, note_y - 12.0, iw, 1.0, rgb(24, 38, 54));
        let note = if on_ac {
            "接通电源：优先释放睿频与频率上限，适合游戏、渲染与压测。"
        } else {
            "电池供电：降低睿频激进度可显著减少离电发热与掉电。"
        };
        c.text(note, ix, note_y, 10.2, DIM, false, SANS, LEFT);
    }
}

fn draw_presets_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 20.0);
    c.text(
        "场景电源预设",
        x + 22.0,
        y + (if compact { 14.0 } else { 17.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "点击载入为草稿，确认数值后再写入系统",
        x + 22.0,
        y + (if compact { 38.0 } else { 44.0 }),
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );

    let link_y = y + h - 80.0;
    let list_y = y + 76.0;
    let list_h = (link_y - 14.0 - list_y).max(280.0);
    let gap = 10.0;
    let item_h = ((list_h - gap * 2.0) / 3.0).clamp(80.0, 172.0);
    let presets = [
        (ScenarioId::Quiet, "静音办公", Icon::Moon, CYAN),
        (ScenarioId::Balanced, "均衡日常", Icon::Gauge, LIME),
        (ScenarioId::GMode, "游戏满血", Icon::Bolt, ORANGE),
    ];
    for (i, (sid, name, ic, accent)) in presets.iter().enumerate() {
        let Some(p) = sid.power() else { continue };
        let p = p.clamped();
        let iy = list_y + i as f32 * (item_h + gap);
        let ix = x + 22.0;
        let iw = w - 44.0;
        let hit = Hit::PowerPreset(i as u8);
        let hovered = app.hover == Some(hit);
        let active = app.power_draft == p;
        if active {
            c.fill_round(ix, iy, iw, item_h, 13.0, a(*accent, 22));
            c.stroke_round(
                ix + 0.5,
                iy + 0.5,
                iw - 1.0,
                item_h - 1.0,
                13.0,
                a(*accent, 150),
                1.1,
            );
        } else {
            c.fill_round(
                ix,
                iy,
                iw,
                item_h,
                13.0,
                if hovered { rgb(27, 41, 59) } else { PANEL_2 },
            );
            c.stroke_round(
                ix + 0.5,
                iy + 0.5,
                iw - 1.0,
                item_h - 1.0,
                13.0,
                if hovered { a(*accent, 95) } else { BORDER_2 },
                1.0,
            );
        }
        let title_y = iy + item_h / 2.0 - 27.0;
        badge(c, ix + 29.0, iy + item_h / 2.0, 34.0, *accent, *ic);
        c.text(
            name,
            ix + 56.0,
            title_y,
            13.6,
            if active { *accent } else { TEXT },
            true,
            SANS,
            LEFT,
        );
        let tag = if active { "草稿中" } else { "载入" };
        c.text(
            tag,
            ix + iw - 14.0,
            title_y + 3.0,
            10.2,
            if active { *accent } else { MUTED },
            active,
            SANS,
            RIGHT,
        );
        let line1 = format!(
            "AC  睿频 {} · EPP {} · 上限 {}%",
            short_boost(p.boost_ac),
            p.epp_ac,
            p.max_ac
        );
        let line2 = format!(
            "DC  睿频 {} · EPP {} · 上限 {}%",
            short_boost(p.boost_dc),
            p.epp_dc,
            p.max_dc
        );
        c.text(
            &line1,
            ix + 56.0,
            title_y + 22.0,
            10.1,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
        c.text(
            &line2,
            ix + 56.0,
            title_y + 38.0,
            10.1,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
        app.region(ix, iy, iw, item_h, hit);
    }

    let bx = x + 22.0;
    let bw = w - 44.0;
    let hit = Hit::PowerLink;
    let hovered = app.hover == Some(hit);
    c.fill_round(bx, link_y, bw, 62.0, 12.0, INSET);
    c.stroke_round(
        bx + 0.5,
        link_y + 0.5,
        bw - 1.0,
        61.0,
        12.0,
        if hovered {
            a(LIME, 100)
        } else {
            rgb(26, 40, 56)
        },
        1.0,
    );
    c.text(
        "切换场景时联动电源策略",
        bx + 14.0,
        link_y + 11.0,
        12.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "G 极速 / 均衡 / 静音 / 续航自动同步",
        bx + 14.0,
        link_y + 32.0,
        10.2,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    toggle(c, bx + bw - 60.0, link_y + 18.0, app.snap.power_link, LIME);
    app.region(bx, link_y, bw, 62.0, hit);
}

fn short_boost(v: u32) -> &'static str {
    match v {
        0 => "关闭",
        1 => "启用",
        2 => "标准",
        3 => "高效",
        4 => "增强",
        5 => "极速",
        _ => "保障",
    }
}
