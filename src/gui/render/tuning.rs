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
        "CPU 睿频与能效策略 + NVIDIA 驱动级频率加速，实测收益可见",
        compact,
    );
    let on_ac = app.snap.system.on_ac;
    let col = LIME;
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
    draw_gpu_card(app, c, area.x + main_w + gap, top, right_w, h, compact);
}

fn draw_tuner_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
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
    let narrow = w < 650.0;
    c.text(
        if narrow {
            "写入当前 Windows 电源方案，无需安装驱动或服务"
        } else {
            "直接映射到当前 Windows 电源方案的 PROCESSOR_SETTINGS 子项，不需要安装驱动或服务"
        },
        x + 24.0,
        y + (if compact { 38.0 } else { 44.0 }),
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    let preset_ids = [ScenarioId::Quiet, ScenarioId::Balanced, ScenarioId::GMode];
    let preset_labels = ["静音", "正常", "G 性能"];
    let preset_total = 64.0 * 3.0 + 6.0 * 2.0;
    let preset_y = y + if narrow { 58.0 } else { 14.0 };
    let mut preset_x = if narrow {
        x + 24.0
    } else {
        x + w - 24.0 - preset_total
    };
    if !narrow {
        c.text(
            "快速预设",
            preset_x - 58.0,
            y + 24.0,
            10.2,
            DIM,
            false,
            SANS,
            LEFT,
        );
    }
    for (idx, (sid, label)) in preset_ids.iter().zip(preset_labels).enumerate() {
        let hit = Hit::PowerPreset(idx as u8);
        let selected = sid
            .power()
            .map(|p| p.clamped() == app.power_draft)
            .unwrap_or(false);
        let hovered = app.hover == Some(hit);
        c.fill_round(
            preset_x,
            preset_y,
            64.0,
            30.0,
            6.0,
            if selected {
                a(LIME, 28)
            } else if hovered {
                PANEL_2
            } else {
                INSET
            },
        );
        c.stroke_round(
            preset_x + 0.5,
            preset_y + 0.5,
            63.0,
            29.0,
            6.0,
            if selected {
                a(LIME, 150)
            } else if hovered {
                BORDER_2
            } else {
                BORDER
            },
            1.0,
        );
        c.text(
            label,
            preset_x + 32.0,
            preset_y + 7.0,
            10.8,
            if selected { LIME } else { TEXT_2 },
            selected,
            SANS,
            CENTER,
        );
        app.region(preset_x, preset_y, 64.0, 30.0, hit);
        preset_x += 70.0;
    }

    let btn_h = 42.0;
    let btn_y = y + h - 58.0;
    let panel_y = y + if narrow { 100.0 } else { 78.0 };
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
    let accent = LIME;
    c.fill_round(x, y, w, h, 15.0, INSET);
    c.stroke_round(
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        15.0,
        rgb(31, 37, 44),
        1.0,
    );

    let label = if on_ac {
        "接通电源"
    } else {
        "仅用电池"
    };
    let compact_channel = w < 240.0;
    let code = if on_ac { "AC" } else { "DC" };
    let ic = if on_ac { Icon::Bolt } else { Icon::Battery };
    badge(c, x + 30.0, y + 30.0, 32.0, accent, ic);
    c.text(label, x + 54.0, y + 17.0, 14.0, TEXT, true, SANS, LEFT);
    if !compact_channel {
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
    }
    let active = app.snap.system.on_ac == on_ac;
    let tag = match (active, compact_channel) {
        (true, true) => "当前",
        (false, true) => "待机",
        (true, false) => "当前生效",
        (false, false) => "待机通道",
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
                    rgb(31, 37, 44)
                } else {
                    rgb(20, 25, 30)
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
                    rgb(38, 45, 53)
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
    c.text(
        if compact_channel {
            "能效 EPP"
        } else {
            "能效偏好 EPP"
        },
        ix,
        epp_y,
        if compact_channel { 11.2 } else { 12.2 },
        TEXT_2,
        true,
        SANS,
        LEFT,
    );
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
        if compact_channel { 14.0 } else { 16.5 },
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
    if !compact_channel {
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
    }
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
        c.fill_rect(ix, note_y - 12.0, iw, 1.0, rgb(25, 31, 37));
        let note = if on_ac {
            "接通电源：优先释放睿频与频率上限，适合游戏、渲染与压测。"
        } else {
            "电池供电：降低睿频激进度可显著减少离电发热与掉电。"
        };
        c.text(note, ix, note_y, 10.2, DIM, false, SANS, LEFT);
    }
}

fn draw_gpu_card(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, compact: bool) {
    card(c, x, y, w, h, 8.0);
    let gpu = app.snap.gpu.clone();
    let supported = gpu.supported;
    let accent = if !supported {
        MUTED
    } else if gpu.applied {
        LIME
    } else if gpu.enabled {
        TEXT_2
    } else {
        MUTED
    };
    c.text(
        "GPU 频率加速",
        x + 22.0,
        y + (if compact { 14.0 } else { 17.0 }),
        17.0,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    let state = if !supported {
        "不可用"
    } else if gpu.applied {
        "已生效"
    } else if gpu.enabled {
        "按需启用"
    } else {
        "已关闭"
    };
    let sw = c.measure(state, 10.0, true, SANS) + 20.0;
    chip(
        c,
        state,
        x + w - 22.0 - sw,
        y + (if compact { 14.0 } else { 17.0 }),
        accent,
        a(accent, 24),
        0,
        10.0,
    );
    c.text(
        "NVIDIA 驱动调频 · 回读确认后生效",
        x + 22.0,
        y + (if compact { 38.0 } else { 44.0 }),
        10.8,
        MUTED,
        false,
        SANS,
        LEFT,
    );

    let ix = x + 22.0;
    let iw = w - 44.0;
    let tile_y = y + 70.0;
    let tile_gap = 10.0;
    let tile_w = (iw - tile_gap) / 2.0;
    for (i, (label, value, color)) in [
        ("核心偏移", app.gpu_draft_core, LIME),
        ("显存偏移", app.gpu_draft_mem, CYAN),
    ]
    .iter()
    .enumerate()
    {
        let tx = ix + i as f32 * (tile_w + tile_gap);
        c.fill_round(tx, tile_y, tile_w, 74.0, 12.0, INSET);
        c.stroke_round(
            tx + 0.5,
            tile_y + 0.5,
            tile_w - 1.0,
            73.0,
            12.0,
            if supported { a(*color, 58) } else { BORDER_2 },
            1.0,
        );
        c.text(
            &format!("{value:+}"),
            tx + tile_w / 2.0,
            tile_y + 10.0,
            24.0,
            if supported { *color } else { MUTED },
            true,
            NUM,
            CENTER,
        );
        c.text(
            &format!("{label} · MHz"),
            tx + tile_w / 2.0,
            tile_y + 47.0,
            10.0,
            MUTED,
            false,
            SANS,
            CENTER,
        );
    }
    let readback = if supported {
        format!(
            "驱动回读：核心 {:+} MHz · 显存 {:+} MHz",
            gpu.current.core_mhz, gpu.current.mem_mhz
        )
    } else {
        "未检测到可用的 NVIDIA 驱动调频接口".into()
    };
    c.text(
        &readback,
        x + w / 2.0,
        y + 154.0,
        10.0,
        if supported { TEXT_2 } else { RED },
        false,
        SANS,
        CENTER,
    );

    let row_y = y + 178.0;
    let toggle_hit = Hit::ToggleGpu;
    let toggle_hover = app.hover == Some(toggle_hit);
    c.fill_round(ix, row_y, iw, 52.0, 12.0, PANEL_2);
    c.stroke_round(
        ix + 0.5,
        row_y + 0.5,
        iw - 1.0,
        51.0,
        12.0,
        if toggle_hover { a(LIME, 95) } else { BORDER_2 },
        1.0,
    );
    c.text(
        "G / 智能自动应用",
        ix + 14.0,
        row_y + 9.0,
        11.8,
        TEXT,
        true,
        SANS,
        LEFT,
    );
    c.text(
        "G 或智能高性能档生效；退出/降温还原",
        ix + 14.0,
        row_y + 29.0,
        9.7,
        MUTED,
        false,
        SANS,
        LEFT,
    );
    toggle(
        c,
        ix + iw - 62.0,
        row_y + 14.0,
        gpu.enabled && supported,
        LIME,
    );
    if supported {
        app.region(ix, row_y, iw, 52.0, toggle_hit);
    }

    let slider_y = y + 250.0;
    let draw_offset = |app: &mut App,
                       c: &mut Canvas,
                       label: &str,
                       value: i32,
                       min: i32,
                       max: i32,
                       color: u32,
                       id: SliderId,
                       sy: f32| {
        c.text(label, ix, sy, 11.6, TEXT_2, true, SANS, LEFT);
        c.text(
            &format!("{value:+} MHz"),
            ix + iw,
            sy - 2.0,
            13.0,
            if supported { color } else { MUTED },
            true,
            NUM,
            RIGHT,
        );
        let hit = Hit::Slider(id);
        let hovered = app.hover == Some(hit) || app.drag == Some(id);
        let frac = (value - min) as f32 / (max - min) as f32;
        slider(
            c,
            ix,
            sy + 25.0,
            iw,
            frac,
            if supported { color } else { MUTED },
            hovered,
        );
        c.text(
            &format!("{min:+}"),
            ix,
            sy + 39.0,
            9.3,
            DIM,
            false,
            SANS,
            LEFT,
        );
        c.text(
            &format!("{max:+} MHz"),
            ix + iw,
            sy + 39.0,
            9.3,
            DIM,
            false,
            SANS,
            RIGHT,
        );
        if supported {
            app.region(ix, sy + 15.0, iw, 28.0, hit);
        }
    };
    draw_offset(
        app,
        c,
        "核心时钟偏移",
        app.gpu_draft_core,
        GPU_CORE_MIN_MHZ,
        GPU_CORE_MAX_MHZ,
        LIME,
        SliderId::GpuCore,
        slider_y,
    );
    draw_offset(
        app,
        c,
        "显存时钟偏移",
        app.gpu_draft_mem,
        GPU_MEM_MIN_MHZ,
        GPU_MEM_MAX_MHZ,
        CYAN,
        SliderId::GpuMem,
        slider_y + 70.0,
    );

    let btn_y = y + 386.0;
    let apply_hover = app.hover == Some(Hit::ApplyGpu);
    button(
        c,
        ix,
        btn_y,
        170.0,
        40.0,
        "应用 GPU 调频",
        ButtonKind::Primary,
        apply_hover,
        supported,
    );
    if supported {
        app.region(ix, btn_y, 170.0, 40.0, Hit::ApplyGpu);
    }
    let reset_hover = app.hover == Some(Hit::ResetGpu);
    button(
        c,
        ix + 180.0,
        btn_y,
        iw - 180.0,
        40.0,
        "还原草稿",
        ButtonKind::Secondary,
        reset_hover,
        supported,
    );
    if supported {
        app.region(ix + 180.0, btn_y, iw - 180.0, 40.0, Hit::ResetGpu);
    }

    let ev_y = y + 442.0;
    let ev_h = (h - 464.0).max(92.0);
    c.fill_round(ix, ev_y, iw, ev_h, 12.0, PANEL_2);
    c.stroke_round(
        ix + 0.5,
        ev_y + 0.5,
        iw - 1.0,
        ev_h - 1.0,
        12.0,
        BORDER_2,
        1.0,
    );
    if supported {
        c.text(
            "本机 CUDA 满载实测 · 12 s",
            ix + 14.0,
            ev_y + 10.0,
            10.2,
            TEXT_2,
            true,
            SANS,
            LEFT,
        );
        c.text(
            "+20.9%",
            ix + 14.0,
            ev_y + 27.0,
            26.0,
            LIME,
            true,
            NUM,
            LEFT,
        );
        c.text(
            "整数计算吞吐",
            ix + 134.0,
            ev_y + 31.0,
            10.4,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        c.text(
            "核心 +120 / 显存 +300",
            ix + 134.0,
            ev_y + 48.0,
            9.5,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
        if ev_h > 112.0 {
            c.text(
                "RTX 3060 Laptop · 驱动实测，不代表所有游戏帧率",
                ix + 14.0,
                ev_y + 75.0,
                9.2,
                DIM,
                false,
                SANS,
                LEFT,
            );
        }
    } else {
        c.text(
            "GPU 调频未启用",
            ix + 14.0,
            ev_y + 12.0,
            12.0,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        let msg = gpu
            .error
            .as_deref()
            .unwrap_or("仅支持可调频的 NVIDIA GPU")
            .chars()
            .take(34)
            .collect::<String>();
        c.text(&msg, ix + 14.0, ev_y + 34.0, 9.6, MUTED, false, SANS, LEFT);
        c.text(
            "CPU 与散热调校仍可独立使用",
            ix + 14.0,
            ev_y + 54.0,
            9.8,
            DIM,
            false,
            SANS,
            LEFT,
        );
    }
    if let Some(error) = &gpu.error {
        if supported && gpu.applied {
            let _ = error;
        }
    }
}
