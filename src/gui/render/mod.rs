//! Page compositor. Each page module draws into a top-left `Area` and
//! registers clickable regions with the same geometry it paints.

mod cooling;
mod dashboard;
mod diagnostics;
mod memory;
mod rules;
mod scenarios;
mod tuning;

use super::app::{unix_ms, App, Hit, Page, SIDEBAR_W, TITLE_H};
use super::gdi::{rgb, Canvas};
use super::theme::{self, *};
use crate::domain::*;

#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
}

impl App {
    pub(crate) fn render(&mut self, c: &mut Canvas) {
        // The palette is applied at the Canvas boundary, so switching theme
        // recolours every pixel on the next repaint without duplicating layouts.
        theme::set_active_theme(theme::ThemeId::parse(&self.snap.theme));
        c.clear(BG);
        self.regions.clear();
        self.curve_plot = None;
        self.draw_sidebar(c);
        self.draw_topbar(c);
        let top = TITLE_H + 24.0;
        let area = Area {
            x: SIDEBAR_W + 32.0,
            y: top,
            w: (self.canvas_w as f32 - SIDEBAR_W - 64.0).max(1.0),
            h: (self.canvas_h as f32 - top - 24.0).max(1.0),
        };
        let enter = self.page_enter_progress();
        let travel = if self.motion_reduced {
            0.0
        } else {
            (1.0 - enter) * 10.0 * self.page_dir as f32
        };
        c.clip_rect(
            SIDEBAR_W,
            TITLE_H,
            (self.canvas_w as f32 - SIDEBAR_W).max(1.0),
            (self.canvas_h as f32 - TITLE_H).max(1.0),
        );
        let animated_area = Area {
            x: area.x + travel,
            ..area
        };
        match self.page {
            Page::Dashboard => dashboard::render(self, c, animated_area),
            Page::Cooling => cooling::render(self, c, animated_area),
            Page::Scenarios => scenarios::render(self, c, animated_area),
            Page::Tuning => tuning::render(self, c, animated_area),
            Page::Diagnostics => diagnostics::render(self, c, animated_area),
            Page::Rules => rules::render(self, c, animated_area),
            Page::Memory => memory::render(self, c, animated_area),
        }
        c.reset_clip();
        self.draw_click_flash(c);
        self.draw_window_controls(c);
        self.draw_toast(c);
    }

    /// Global device / session status. The caption stays useful without adding
    /// another row to every individual page.
    fn draw_topbar(&mut self, c: &mut Canvas) {
        let w = self.canvas_w as f32;
        let left = SIDEBAR_W + 28.0;
        c.fill_rect(SIDEBAR_W, TITLE_H - 1.0, w - SIDEBAR_W, 1.0, a(BORDER, 110));

        let model = short_model(&self.snap.caps);
        c.text(&model, left, 12.0, 12.5, TEXT_2, true, SANS, LEFT);
        c.text(
            &format!("BIOS {}  ·  本地控制", trim_bios(&self.snap.caps.bios)),
            left,
            33.0,
            9.8,
            DIM,
            false,
            SANS,
            LEFT,
        );

        let controls_start = w - 150.0;
        let refresh_x = controls_start - 52.0;
        let refresh_hover = self.hover == Some(Hit::Refresh);
        c.fill_round(
            refresh_x,
            14.0,
            34.0,
            34.0,
            RADIUS_CONTROL,
            if refresh_hover { PANEL_2 } else { SIDEBAR },
        );
        c.stroke_round(
            refresh_x + 0.5,
            14.5,
            33.0,
            33.0,
            RADIUS_CONTROL,
            if refresh_hover { a(LIME, 150) } else { BORDER },
            1.0,
        );
        icon(
            c,
            refresh_x + 17.0,
            31.0,
            8.0,
            if refresh_hover { LIME } else { MUTED },
            Icon::Refresh,
        );
        self.region(refresh_x, 14.0, 34.0, 34.0, Hit::Refresh);

        let active = effective_scenario(&self.snap);
        let mode = if self.snap.auto_enabled {
            format!("自动 · {}", active.map(|id| id.name()).unwrap_or("均衡"))
        } else {
            active
                .map(|id| id.name().to_string())
                .unwrap_or_else(|| "固件自管".into())
        };
        let mode_w = c.measure(&mode, 10.8, true, SANS) + 38.0;
        let mode_x = refresh_x - 14.0 - mode_w;
        c.fill_round(mode_x, 16.0, mode_w, 30.0, RADIUS_CONTROL, a(LIME, 18));
        c.stroke_round(
            mode_x + 0.5,
            16.5,
            mode_w - 1.0,
            29.0,
            RADIUS_CONTROL,
            a(LIME, 80),
            1.0,
        );
        dot(c, mode_x + 14.0, 31.0, 3.0, LIME);
        c.text(&mode, mode_x + 25.0, 22.0, 10.8, LIME, true, SANS, LEFT);

        let power = if self.snap.system.on_ac {
            "AC 已接电"
        } else {
            "DC 电池"
        };
        c.text(power, mode_x - 22.0, 23.0, 10.5, TEXT_2, false, SANS, RIGHT);
        let power_w = c.measure(power, 10.5, false, SANS);
        let power_icon_x = mode_x - 22.0 - power_w - 16.0;
        icon(
            c,
            power_icon_x,
            31.0,
            7.0,
            if self.snap.system.on_ac { LIME } else { CYAN },
            if self.snap.system.on_ac {
                Icon::Plug
            } else {
                Icon::Battery
            },
        );

        // Palette switcher: cycles 冷钢蓝 → 赤焰蓝 → 熔橙蓝, persisted in config.
        let theme_id = theme::ThemeId::parse(&self.snap.theme);
        let theme_label = theme_id.name();
        let theme_w = c.measure(theme_label, 10.2, true, SANS) + 44.0;
        let theme_x = power_icon_x - 52.0 - theme_w;
        let theme_hover = self.hover == Some(Hit::ThemeCycle);
        c.fill_round(
            theme_x,
            16.0,
            theme_w,
            30.0,
            RADIUS_CONTROL,
            if theme_hover { PANEL_2 } else { SIDEBAR },
        );
        c.stroke_round(
            theme_x + 0.5,
            16.5,
            theme_w - 1.0,
            29.0,
            RADIUS_CONTROL,
            if theme_hover { a(LIME, 150) } else { BORDER },
            1.0,
        );
        dot(c, theme_x + 13.0, 31.0, 3.4, LIME);
        dot(c, theme_x + 23.0, 31.0, 3.4, CYAN);
        c.text(
            theme_label,
            theme_x + 32.0,
            22.0,
            10.2,
            if theme_hover { TEXT } else { TEXT_2 },
            true,
            SANS,
            LEFT,
        );
        self.region(theme_x, 16.0, theme_w, 30.0, Hit::ThemeCycle);
    }

    /// Native-looking caption buttons for the custom frameless window. Their
    /// hit regions are rebuilt with the pixels so DPI and resize stay aligned.
    fn draw_window_controls(&mut self, c: &mut Canvas) {
        let maximized =
            unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd).as_bool() };
        let (bw, bh, gap, top) = (40.0_f32, 32.0_f32, 8.0_f32, 10.0_f32);
        let start = self.canvas_w as f32 - (bw * 3.0 + gap * 2.0) - 14.0;
        let controls = [
            (Hit::WinMin, "最小化"),
            (Hit::WinMax, if maximized { "还原" } else { "最大化" }),
            (Hit::WinClose, "关闭"),
        ];
        for (index, (hit, _label)) in controls.iter().enumerate() {
            let x = start + index as f32 * (bw + gap);
            let hovered = self.hover == Some(*hit);
            let close = *hit == Hit::WinClose;
            let (bg, border, fg) = if close && hovered {
                (rgb(170, 76, 82), rgb(210, 128, 132), rgb(246, 248, 250))
            } else if close {
                (rgb(25, 31, 37), rgb(62, 73, 84), TEXT_2)
            } else if hovered {
                (rgb(38, 45, 53), rgb(77, 92, 106), TEXT)
            } else {
                (rgb(20, 25, 30), rgb(48, 56, 65), TEXT_2)
            };
            c.fill_round(x, top, bw, bh, RADIUS_CONTROL, bg);
            c.stroke_round(
                x + 0.5,
                top + 0.5,
                bw - 1.0,
                bh - 1.0,
                RADIUS_CONTROL,
                border,
                1.0,
            );
            let (cx, cy) = (x + bw / 2.0, top + bh / 2.0);
            match *hit {
                Hit::WinMin => {
                    c.line(cx - 6.0, cy + 0.5, cx + 6.0, cy + 0.5, fg, 1.6);
                }
                Hit::WinMax if maximized => {
                    // Restore: two overlapping window outlines.
                    c.line(cx - 2.5, cy - 6.0, cx + 6.0, cy - 6.0, fg, 1.5);
                    c.line(cx + 6.0, cy - 6.0, cx + 6.0, cy + 2.5, fg, 1.5);
                    c.stroke_round(cx - 6.0, cy - 2.5, 8.5, 8.5, 1.5, fg, 1.5);
                }
                Hit::WinMax => {
                    c.stroke_round(cx - 5.5, cy - 5.5, 11.0, 11.0, 1.5, fg, 1.55);
                }
                Hit::WinClose => {
                    c.line(cx - 4.8, cy - 4.8, cx + 4.8, cy + 4.8, fg, 1.65);
                    c.line(cx + 4.8, cy - 4.8, cx - 4.8, cy + 4.8, fg, 1.65);
                }
                _ => {}
            }
            self.regions.push(super::app::Region {
                x,
                y: top,
                w: bw,
                h: bh,
                hit: *hit,
            });
        }
    }

    fn draw_sidebar(&mut self, c: &mut Canvas) {
        let h = self.canvas_h as f32;
        c.fill_rect(0.0, 0.0, SIDEBAR_W, h, SIDEBAR);
        c.fill_rect(SIDEBAR_W - 1.0, 0.0, 1.0, h, rgb(25, 31, 37));

        // Brand mark: a solid machined tile, not a glowing gradient.
        let bx = 26.0;
        let by = 30.0;
        c.fill_round_diag(bx, by, 38.0, 38.0, 11.0, LIME, LIME_2);
        icon(c, bx + 19.0, by + 19.0, 10.5, LIME_INK, Icon::Fan);
        c.text(
            "GaleDeck",
            bx + 50.0,
            by - 1.0,
            20.0,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        c.text(
            "游匣性能中枢",
            bx + 50.0,
            by + 25.0,
            10.5,
            MUTED,
            false,
            SANS,
            LEFT,
        );
        c.fill_rect(24.0, 88.0, SIDEBAR_W - 48.0, 1.0, rgb(25, 31, 37));

        c.text("工作台", 30.0, 108.0, 10.5, DIM, true, SANS, LEFT);
        let items = [
            (Page::Dashboard, "性能总览", "OVERVIEW", Icon::Grid),
            (Page::Cooling, "散热工坊", "THERMALS", Icon::Fan),
        ];
        let mut y = 132.0;
        for (idx, (page, label, en, ic)) in items.iter().enumerate() {
            self.nav_item(c, 14.0, y, *page, label, en, *ic, idx + 1);
            y += 50.0;
            if idx == 0 {
                // second group header comes after all "workbench" items; handled below
            }
        }
        // The nav is intentionally grouped: overview/cooling, then control, then system.
        // We already drew the first two; re-drawing headers below keeps code compact.
        let _ = y;
        c.text("场景与调校", 30.0, 248.0, 10.5, DIM, true, SANS, LEFT);
        self.nav_item(
            c,
            14.0,
            270.0,
            Page::Scenarios,
            "场景中心",
            "SCENARIOS",
            Icon::Layers,
            3,
        );
        self.nav_item(
            c,
            14.0,
            320.0,
            Page::Tuning,
            "电源调校",
            "POWER TUNING",
            Icon::Sliders,
            4,
        );
        c.text("系统", 30.0, 374.0, 10.5, DIM, true, SANS, LEFT);
        self.nav_item(
            c,
            14.0,
            396.0,
            Page::Diagnostics,
            "诊断与日志",
            "DIAGNOSTICS",
            Icon::Pulse,
            5,
        );
        self.nav_item(
            c,
            14.0,
            446.0,
            Page::Rules,
            "自动与预设",
            "AUTOMATION & PRESETS",
            Icon::Folder,
            6,
        );
        self.nav_item(
            c,
            14.0,
            496.0,
            Page::Memory,
            "内存优化",
            "MEMORY",
            Icon::Memory,
            7,
        );

        // Bottom: device card + telemetry status.
        let card_y = (h - 168.0).max(536.0);
        let cx = 18.0;
        let cw = SIDEBAR_W - 36.0;
        c.fill_round(cx, card_y, cw, 96.0, 16.0, rgb(20, 25, 30));
        c.stroke_round(
            cx + 0.5,
            card_y + 0.5,
            cw - 1.0,
            95.0,
            16.0,
            rgb(31, 37, 44),
            1.0,
        );
        badge(c, cx + 30.0, card_y + 33.0, 34.0, LIME, Icon::Gamepad);
        c.text(
            "游匣 G 系列",
            cx + 56.0,
            card_y + 18.0,
            12.5,
            TEXT,
            true,
            SANS,
            LEFT,
        );
        let model = short_model(&self.snap.caps);
        c.text(
            &model,
            cx + 56.0,
            card_y + 37.0,
            10.5,
            MUTED,
            false,
            SANS,
            LEFT,
        );
        c.fill_rect(cx + 14.0, card_y + 59.0, cw - 28.0, 1.0, rgb(31, 37, 44));
        let (b_col, b_txt) = if self.snap.caps.is_simulated() {
            (CYAN, "模拟遥测")
        } else {
            (LIME, "真实硬件")
        };
        dot(c, cx + 22.0, card_y + 77.0, 3.5, b_col);
        c.text(
            b_txt,
            cx + 34.0,
            card_y + 68.0,
            11.0,
            TEXT_2,
            false,
            SANS,
            LEFT,
        );
        c.text(
            &format!("BIOS {}", trim_bios(&self.snap.caps.bios)),
            cx + cw - 13.0,
            card_y + 69.0,
            10.0,
            DIM,
            false,
            NUM,
            RIGHT,
        );

        let ver_y = h - 58.0;
        c.text(
            concat!("GALE ", env!("CARGO_PKG_VERSION")),
            26.0,
            ver_y,
            10.5,
            MUTED,
            true,
            NUM,
            LEFT,
        );
        c.text(
            "开源 · 本地运行",
            26.0,
            ver_y + 17.0,
            10.0,
            DIM,
            false,
            SANS,
            LEFT,
        );
        let (dot_col, status) = if self.fatal.is_some() {
            (RED, "控制线程异常")
        } else if self.snap.telemetry_ok {
            (LIME, "遥测在线")
        } else {
            (ORANGE, "等待遥测")
        };
        dot(c, SIDEBAR_W - 82.0, ver_y + 9.0, 3.2, dot_col);
        c.text(
            status,
            SIDEBAR_W - 24.0,
            ver_y + 1.0,
            10.0,
            TEXT_2,
            false,
            SANS,
            RIGHT,
        );
        let _ = unix_ms;
    }

    fn nav_item(
        &mut self,
        c: &mut Canvas,
        x: f32,
        y: f32,
        page: Page,
        label: &str,
        en: &str,
        ic: Icon,
        _num: usize,
    ) {
        let w = SIDEBAR_W - 28.0;
        let h = 44.0;
        let active = self.page == page;
        let hovered = self.hover == Some(Hit::Nav(page));
        let active_enter = if active {
            self.page_enter_progress()
        } else {
            1.0
        };
        if active {
            c.fill_round(
                x,
                y,
                w,
                h,
                RADIUS_CONTROL,
                a(LIME, (30.0 * active_enter) as u8),
            );
            c.stroke_round(
                x + 0.5,
                y + 0.5,
                w - 1.0,
                h - 1.0,
                RADIUS_CONTROL,
                a(LIME, (95.0 * active_enter) as u8),
                1.0,
            );
            c.fill_round(
                x,
                y + 11.0,
                3.0,
                h - 22.0,
                1.5,
                a(LIME, (255.0 * active_enter) as u8),
            );
        } else if hovered {
            c.fill_round(x, y, w, h, RADIUS_CONTROL, PANEL);
        }
        let fg = if active {
            a(LIME, (255.0 * active_enter) as u8)
        } else if hovered {
            TEXT
        } else {
            MUTED
        };
        icon(c, x + 27.0, y + h / 2.0, 9.0, fg, ic);
        c.text(
            label,
            x + 50.0,
            y + 7.0,
            14.0,
            if active {
                a(TEXT, (255.0 * active_enter) as u8)
            } else if hovered {
                TEXT
            } else {
                TEXT_2
            },
            active,
            SANS,
            LEFT,
        );
        c.text(
            en,
            x + 50.0,
            y + 26.0,
            8.0,
            if active {
                a(LIME, (190.0 * active_enter) as u8)
            } else {
                DIM
            },
            false,
            NUM,
            LEFT,
        );
        self.region(x, y, w, h, Hit::Nav(page));
    }

    fn draw_click_flash(&self, c: &mut Canvas) {
        let Some((region, _)) = self.click_flash else {
            return;
        };
        let progress = self.click_flash_progress();
        if progress >= 1.0 {
            return;
        }
        let alpha = ((1.0 - progress) * 18.0).round() as u8;
        if alpha == 0 {
            return;
        }
        let radius = (region.h * 0.28).clamp(6.0, 14.0);
        c.fill_round(
            region.x,
            region.y,
            region.w,
            region.h,
            radius,
            a(TEXT, alpha),
        );
    }

    fn draw_toast(&mut self, c: &mut Canvas) {
        let Some((msg, at, level)) = self.toast.clone() else {
            return;
        };
        if at.elapsed() > std::time::Duration::from_millis(4600) {
            return;
        }
        let accent = match level {
            LogLevel::Good => LIME,
            LogLevel::Warn => ORANGE,
            LogLevel::Error => RED,
            LogLevel::Action => CYAN,
            LogLevel::Info => BLUE,
        };
        let enter = self.toast_enter_progress();
        let max_w = (self.canvas_w as f32 - SIDEBAR_W - 80.0).min(720.0);
        let tw = c.measure(&msg, 12.5, false, SANS).min(max_w - 58.0);
        let w = tw + 58.0;
        let x = SIDEBAR_W + (self.canvas_w as f32 - SIDEBAR_W - w) / 2.0;
        let y = self.canvas_h as f32 - 66.0;
        c.fill_round(
            x,
            y,
            w,
            42.0,
            13.0,
            a(rgb(20, 25, 30), (255.0 * enter) as u8),
        );
        c.stroke_round(
            x + 0.5,
            y + 0.5,
            w - 1.0,
            41.0,
            13.0,
            a(accent, (130.0 * enter) as u8),
            1.0,
        );
        c.fill_circle(x + 22.0, y + 21.0, 4.0, a(accent, (255.0 * enter) as u8));
        c.text(
            &msg,
            x + 36.0,
            y + 11.0,
            12.5,
            a(TEXT, (255.0 * enter) as u8),
            false,
            SANS,
            LEFT,
        );
    }
}

// ---------- shared telemetry helpers ----------

/// Which scenario is really in effect, derived from the runtime snapshot.
///
/// `active_scenario == None` does not mean Balanced: it is also the state right
/// after launch when Dell's firmware reports Custom (0x00) and GaleDeck has
/// not taken ownership yet. Treating that as G mode (or as Balanced) made the
/// hero and the highlighted card contradict each other. G mode is only active
/// when GaleDeck actually owns it; bare firmware profile ids never impersonate
/// an owned scenario here.
pub fn effective_scenario(s: &Snapshot) -> Option<ScenarioId> {
    if let Some(id) = s.active_scenario {
        return Some(id);
    }
    match s.fan_mode {
        FanMode::Extreme => return Some(ScenarioId::GMode),
        FanMode::Adaptive => return Some(ScenarioId::Smart),
        FanMode::Manual => return Some(ScenarioId::Manual),
        FanMode::Firmware => {}
    }
    let p = s.thermal.profile_id;
    if p == CUSTOM_PROFILE || p == G_MODE_PROFILE {
        return None;
    }
    if p == s.caps.balanced_profile || p == BALANCED_PERF_PROFILE {
        return Some(ScenarioId::Balanced);
    }
    if s.caps.find_profile(&[QUIET_PROFILE]) == Some(p) {
        return Some(ScenarioId::Quiet);
    }
    // A bare firmware power-saver profile is not GaleDeck's closed-loop Smart
    // mode. Do not highlight an owned mode until the worker actually owns it.
    None
}

pub fn short_model(caps: &DeviceCapabilities) -> String {
    let m = caps.model.trim();
    if m.is_empty() {
        "Dell G Series".into()
    } else {
        m.to_string()
    }
}

pub fn trim_bios(bios: &str) -> String {
    let b = bios.trim();
    if b.is_empty() {
        "--".into()
    } else if b.len() > 14 {
        b[..14].to_string()
    } else {
        b.to_string()
    }
}

pub fn cpu_sensor_info<'a>(caps: &'a DeviceCapabilities) -> Option<&'a SensorInfo> {
    caps.sensors
        .iter()
        .find(|x| {
            let l = x.label.to_ascii_lowercase();
            l.contains("cpu") || l.contains("package") || x.label.contains("处理器")
        })
        .or_else(|| caps.sensors.first())
}

pub fn gpu_sensor_info<'a>(caps: &'a DeviceCapabilities) -> Option<&'a SensorInfo> {
    caps.sensors.iter().find(|x| {
        let l = x.label.to_ascii_lowercase();
        l.contains("gpu") || l.contains("graphics") || x.label.contains("显卡")
    })
}

pub fn cpu_temp_of(s: &Snapshot) -> Option<f32> {
    cpu_sensor_info(&s.caps)
        .and_then(|info| s.thermal.sensor(info.id))
        .or_else(|| s.thermal.sensors.iter().find_map(|x| x.celsius))
}

pub fn gpu_temp_of(s: &Snapshot) -> Option<f32> {
    gpu_sensor_info(&s.caps)
        .and_then(|info| s.thermal.sensor(info.id))
        .or_else(|| s.system.gpu.as_ref().and_then(|g| g.temp_c))
        .or_else(|| {
            s.caps
                .sensors
                .iter()
                .find(|x| {
                    !x.label.to_ascii_lowercase().contains("cpu") && !x.label.contains("处理器")
                })
                .and_then(|info| s.thermal.sensor(info.id))
        })
}

pub fn max_temp_of(s: &Snapshot) -> Option<f32> {
    s.thermal.max_temp().or_else(|| cpu_temp_of(s))
}

pub fn fan_rpm_of(s: &Snapshot, idx: usize) -> Option<u32> {
    s.thermal.fans.get(idx).and_then(|f| f.rpm)
}

pub fn duty_of(s: &Snapshot, idx: usize) -> Option<u8> {
    s.targets.get(idx).map(|t| t.percent)
}

pub fn fan_name(s: &Snapshot, idx: usize) -> String {
    s.caps
        .fans
        .get(idx)
        .map(|f| f.label.clone())
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| {
            if idx == 0 {
                "CPU 风扇".into()
            } else {
                "GPU 风扇".into()
            }
        })
}

pub fn energy_bit(s: &Snapshot) -> String {
    match s.system.on_ac {
        true => "已接通电源".into(),
        false => match s.system.battery_pct {
            Some(p) => format!("电池供电 · {p:.0}%"),
            None => "电池供电".into(),
        },
    }
}

pub fn ecu_power_chip(s: &Snapshot) -> (&'static str, u32) {
    if s.system.on_ac {
        ("AC", ORANGE)
    } else {
        ("DC", CYAN)
    }
}

pub fn primary_label(id: ScenarioId) -> &'static str {
    id.name()
}

/// Right-hand header status pill used on every page.
pub fn header_status(
    app: &mut App,
    c: &mut Canvas,
    area: &Area,
    text: &str,
    accent: u32,
    right: f32,
    y: f32,
) {
    let tw = c.measure(text, 11.0, false, SANS);
    let w = tw + 46.0;
    let x = area.x + area.w - right - w;
    c.fill_round(x, y, w, 30.0, 15.0, a(accent, 22));
    c.stroke_round(x + 0.5, y + 0.5, w - 1.0, 29.0, 15.0, a(accent, 80), 1.0);
    dot(c, x + 16.0, y + 15.0, 3.0, accent);
    c.text(text, x + 28.0, y + 7.0, 11.0, accent, false, SANS, LEFT);
    let _ = app;
}

pub fn page_header(
    app: &mut App,
    c: &mut Canvas,
    area: &Area,
    title: &str,
    subtitle: &str,
    compact: bool,
) -> f32 {
    let y = area.y;
    c.text(title, area.x, y - 3.0, 29.0, TEXT, true, SANS, LEFT);
    c.text(subtitle, area.x, y + 38.0, 12.2, MUTED, false, SANS, LEFT);
    let hh = if compact { 58.0 } else { 68.0 };
    let _ = app;
    hh
}

pub fn badge_text(c: &mut Canvas, text: &str, x: f32, y: f32, fg: u32, bg: u32) -> f32 {
    chip(c, text, x, y, fg, bg, 0, 10.5)
}

pub fn free_space_label(_c: &mut Canvas, _x: f32, _y: f32) {}

// Re-export often-used drawing names to submodules.
pub use super::gdi::Point as GPoint;
#[allow(unused_imports)]
pub(crate) use theme::{ButtonKind, Icon};
