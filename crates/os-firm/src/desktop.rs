//! `desktop`: 3DS 裸機立體 3D 雙螢幕桌面與 `L + ↓ + Select` 系統覆蓋選單 (`#![no_std]`)
//!
//! 直接在 ARM9 `.firm` 開機環境執行，整合：
//! - **上螢幕裸眼 3D 雙緩衝區視差渲染**（左眼 + 右眼，依 3D 滑桿調整視差）
//! - **下螢幕 3x2 觸控圖示磚 + 頂部 4 顆快捷按鈕**（支援十字鍵與觸控筆點擊）
//! - **遊戲/系統中 `L + ↓ + Select` 覆蓋選單**：804MHz+L2 超頻標記、夜間護眼濾鏡、私服策略切換、佈景主題切換、一鍵鏈式進入 Horizon

use crate::boot_menu::BootSelection;
use crate::font::{draw_text_bgr8, fill_bevel_card_bgr8, fill_rect_bgr8};
use crate::touch::{TouchPoint, TouchRect};
use crate::{PadKeys, ScreenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BareTheme {
    pub name: &'static str,
    pub bg_dark: (u8, u8, u8),
    pub top_bar: (u8, u8, u8),
    pub card_fill: (u8, u8, u8),
    pub card_border: (u8, u8, u8),
    pub accent_primary: (u8, u8, u8),
    pub accent_gold: (u8, u8, u8),
    pub text_main: (u8, u8, u8),
}

pub const THEMES: [BareTheme; 3] = [
    BareTheme {
        name: "PS2 NEBULA",
        bg_dark: (4, 9, 24),
        top_bar: (10, 20, 46),
        card_fill: (11, 24, 54),
        card_border: (36, 66, 122),
        accent_primary: (122, 184, 255),
        accent_gold: (212, 230, 255),
        text_main: (242, 246, 255),
    },
    BareTheme {
        name: "MINIMAL WHITE",
        bg_dark: (241, 245, 249),
        top_bar: (255, 255, 255),
        card_fill: (255, 255, 255),
        card_border: (203, 213, 225),
        accent_primary: (37, 99, 235),
        accent_gold: (15, 23, 42),
        text_main: (30, 41, 59),
    },
    BareTheme {
        name: "MINIMAL SLATE",
        bg_dark: (20, 23, 29),
        top_bar: (28, 32, 40),
        card_fill: (32, 36, 46),
        card_border: (62, 70, 86),
        accent_primary: (148, 178, 248),
        accent_gold: (226, 232, 240),
        text_main: (241, 245, 249),
    },
];

pub const TILES: [(&str, &str); 6] = [
    ("SMART DUAL", "PRETENDO+BREW"),
    ("PRETENDO", "SLOT 2 PNID"),
    ("BREWTENDO", "SLOT 3 ESHOP"),
    ("STOCK", "SLOT 1 OFFLINE"),
    ("NDS / GBA", "TWL+AGB COMPAT"),
    ("STAR 3D", "PLAYABLE GAME"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopAction {
    None,
    Redraw,
    /// 僅重繪下螢幕覆蓋選單面板（游標移動時免重刷上螢幕雙眼 576KB 與下螢幕背景）
    RedrawOverlay,
    /// 啟動內建裸眼 3D 原生射擊遊戲《星雙戰機 3D》
    LaunchStarfighter3d,
    Chainload(BootSelection),
    BackToBootMenu,
}

pub struct BareMetalDesktop {
    pub theme_idx: usize,
    pub selected_tile: usize,
    pub slider_3d: u8,
    pub is_new3ds: bool,
    pub n3ds_overclock: bool,
    pub o3ds_ram_boost: bool,
    pub night_filter: bool,
    pub overlay_open: bool,
    pub overlay_cursor: usize,
    prev_keys: PadKeys,
}

impl Default for BareMetalDesktop {
    fn default() -> Self {
        Self::new()
    }
}

impl BareMetalDesktop {
    pub const fn new() -> Self {
        Self {
            theme_idx: 0,
            selected_tile: 0,
            slider_3d: 180,
            is_new3ds: false,
            n3ds_overclock: true,
            o3ds_ram_boost: true,
            night_filter: false,
            overlay_open: false,
            overlay_cursor: 0,
            prev_keys: PadKeys(0),
        }
    }

    /// 偵測實機是否為 New 3DS (`PDN_MPCORE_CFG` 0x1014_0FFC != 0)
    #[cfg(target_arch = "arm")]
    pub unsafe fn detect_hardware(&mut self) {
        let cfg = core::ptr::read_volatile(0x1014_0FFC as *const u8);
        self.is_new3ds = (cfg & 0x02) != 0 || cfg > 1;
        if !self.is_new3ds {
            self.n3ds_overclock = false;
            self.o3ds_ram_boost = true;
        }
    }

    pub fn theme(&self) -> &'static BareTheme {
        &THEMES[self.theme_idx % THEMES.len()]
    }

    fn activate_tile(&mut self) -> DesktopAction {
        match self.selected_tile {
            0 => DesktopAction::Chainload(BootSelection::BootSmartDual),
            1 => DesktopAction::Chainload(BootSelection::BootForcePretendo),
            2 => DesktopAction::Chainload(BootSelection::BootForceBrewtendo),
            3 => DesktopAction::Chainload(BootSelection::BootOfflineStock),
            4 => DesktopAction::Chainload(BootSelection::BootSmartDual),
            _ => DesktopAction::LaunchStarfighter3d,
        }
    }

    fn activate_overlay_item(&mut self) -> DesktopAction {
        match self.overlay_cursor {
            0 => {
                if self.is_new3ds {
                    self.n3ds_overclock = !self.n3ds_overclock;
                } else {
                    self.o3ds_ram_boost = !self.o3ds_ram_boost;
                }
                DesktopAction::Redraw
            }
            1 => {
                self.night_filter = !self.night_filter;
                DesktopAction::Redraw
            }
            2 => {
                self.theme_idx = (self.theme_idx + 1) % THEMES.len();
                DesktopAction::Redraw
            }
            3 => {
                self.slider_3d = if self.slider_3d > 0 { 0 } else { 180 };
                DesktopAction::Redraw
            }
            4 => DesktopAction::Chainload(BootSelection::BootSmartDual),
            _ => {
                self.overlay_open = false;
                DesktopAction::BackToBootMenu
            }
        }
    }

    pub fn handle_keys(&mut self, current: PadKeys) -> DesktopAction {
        let newly = PadKeys(current.0 & !self.prev_keys.0);
        self.prev_keys = current;

        if current.is_overlay_combo()
            && (newly.0 & (PadKeys::L | PadKeys::DPAD_DOWN | PadKeys::SELECT)) != 0
        {
            self.overlay_open = !self.overlay_open;
            return DesktopAction::Redraw;
        }

        if self.overlay_open {
            if newly.is_pressed(PadKeys::B) {
                self.overlay_open = false;
                return DesktopAction::Redraw;
            }
            if newly.is_pressed(PadKeys::DPAD_DOWN) {
                self.overlay_cursor = (self.overlay_cursor + 1) % 6;
                return DesktopAction::RedrawOverlay;
            }
            if newly.is_pressed(PadKeys::DPAD_UP) {
                self.overlay_cursor = if self.overlay_cursor == 0 {
                    5
                } else {
                    self.overlay_cursor - 1
                };
                return DesktopAction::RedrawOverlay;
            }
            if newly.is_pressed(PadKeys::A) {
                return self.activate_overlay_item();
            }
            return DesktopAction::None;
        }

        if newly.is_pressed(PadKeys::DPAD_RIGHT) {
            self.selected_tile = (self.selected_tile + 1) % TILES.len();
            return DesktopAction::Redraw;
        }
        if newly.is_pressed(PadKeys::DPAD_LEFT) {
            self.selected_tile = if self.selected_tile == 0 {
                TILES.len() - 1
            } else {
                self.selected_tile - 1
            };
            return DesktopAction::Redraw;
        }
        if newly.is_pressed(PadKeys::DPAD_DOWN) || newly.is_pressed(PadKeys::DPAD_UP) {
            self.selected_tile = (self.selected_tile + 3) % TILES.len();
            return DesktopAction::Redraw;
        }
        if newly.is_pressed(PadKeys::R) {
            self.theme_idx = (self.theme_idx + 1) % THEMES.len();
            return DesktopAction::Redraw;
        }
        if newly.is_pressed(PadKeys::A) {
            return self.activate_tile();
        }
        if newly.is_pressed(PadKeys::B) {
            return DesktopAction::BackToBootMenu;
        }
        DesktopAction::None
    }

    pub fn handle_touch(&mut self, pt: TouchPoint) -> DesktopAction {
        if self.overlay_open {
            for idx in 0..6 {
                let ry = (50 + idx * 24) as u16;
                if TouchRect::new(26, ry, 268, 22).contains(pt) {
                    self.overlay_cursor = idx;
                    return self.activate_overlay_item();
                }
            }
            return DesktopAction::None;
        }

        // 頂部 4 顆快捷按鈕 (y: 6..28)
        for i in 0..4 {
            let bx = (10 + i * 76) as u16;
            if TouchRect::new(bx, 6, 70, 22).contains(pt) {
                match i {
                    0 => return DesktopAction::BackToBootMenu,
                    1 => {
                        self.slider_3d = if self.slider_3d > 0 { 0 } else { 180 };
                        return DesktopAction::Redraw;
                    }
                    2 => {
                        self.overlay_open = true;
                        return DesktopAction::Redraw;
                    }
                    _ => {
                        self.theme_idx = (self.theme_idx + 1) % THEMES.len();
                        return DesktopAction::Redraw;
                    }
                }
            }
        }

        // 3x2 主圖示磚
        for idx in 0..TILES.len() {
            let col = idx % 3;
            let row = idx / 3;
            let tx = (12 + col * 100) as u16;
            let ty = (44 + row * 82) as u16;
            if TouchRect::new(tx, ty, 94, 72).contains(pt) {
                if self.selected_tile == idx {
                    return self.activate_tile();
                } else {
                    self.selected_tile = idx;
                    return DesktopAction::Redraw;
                }
            }
        }
        DesktopAction::None
    }

    /// 渲染上螢幕裸眼立體 3D 雙緩衝區（無除法移位視差計算，2D 模式免重複渲染右眼）
    pub fn render_top_stereo(&self, left_fb: &mut [u8], right_fb: Option<&mut [u8]>) {
        // slider_3d (0..=255) -> 視差位移 0..=4 px，以移位取代 ARM9 軟體除法
        let shift = ((self.slider_3d as isize) * 3) >> 7;
        self.render_top_eye(left_fb, -shift);
        if let Some(rfb) = right_fb {
            if shift > 0 {
                self.render_top_eye(rfb, shift);
            } else {
                let n = left_fb.len().min(rfb.len());
                rfb[..n].copy_from_slice(&left_fb[..n]);
            }
        }
    }

    #[inline]
    fn tint(&self, c: (u8, u8, u8)) -> (u8, u8, u8) {
        if self.night_filter {
            // 定點數移位近似 0.88 (~225/256) 與 0.62 (~159/256)，免除 ARM9 軟體除法
            (
                c.0,
                ((c.1 as u16 * 225) >> 8) as u8,
                ((c.2 as u16 * 159) >> 8) as u8,
            )
        } else {
            c
        }
    }

    fn render_top_eye(&self, fb: &mut [u8], dx: isize) {
        let t = self.theme();
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 240, self.tint(t.bg_dark));

        // 遠景 PS2 經典七星水晶光團（隨裸眼 3D 滑桿產生反向背景深邃視差）
        let orb_dx = -(dx / 2);
        for &(ox, oy) in &[
            (52isize, 44usize),
            (132, 38),
            (272, 42),
            (348, 52),
            (24, 128),
            (374, 136),
            (200, 214),
        ] {
            let px = (ox + orb_dx).clamp(4, 392) as usize;
            fill_rect_bgr8(fb, ScreenKind::Top, px, oy, 4, 4, self.tint(t.card_border));
            fill_rect_bgr8(
                fb,
                ScreenKind::Top,
                px + 1,
                oy + 1,
                2,
                2,
                self.tint(t.accent_primary),
            );
        }

        // 極簡頂部狀態列 + 1px 柔和細線
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 26, self.tint(t.top_bar));
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 25, 400, 1, self.tint(t.card_border));

        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            12,
            8,
            "ASTRA3DS 2.0",
            self.tint(t.accent_gold),
        );
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            148,
            8,
            if self.is_new3ds {
                if self.n3ds_overclock {
                    "N3DS 804M"
                } else {
                    "N3DS 268M"
                }
            } else if self.o3ds_ram_boost {
                "O3DS 96M"
            } else {
                "O3DS 64M"
            },
            self.tint(t.text_main),
        );
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            264,
            8,
            if self.slider_3d > 0 { "3D:ON" } else { "3D:2D" },
            self.tint(t.accent_primary),
        );
        // 極簡電量膠囊圖示
        fill_bevel_card_bgr8(
            fb,
            ScreenKind::Top,
            354,
            7,
            32,
            12,
            self.tint(t.card_fill),
            self.tint(t.card_border),
        );
        fill_rect_bgr8(
            fb,
            ScreenKind::Top,
            357,
            10,
            24,
            6,
            self.tint(t.accent_primary),
        );

        // 中央懸浮展示圓角切角卡片 + 立體圖示徽章
        let card_x = (36isize + dx).clamp(8, 72) as usize;
        fill_bevel_card_bgr8(
            fb,
            ScreenKind::Top,
            card_x,
            50,
            328,
            146,
            self.tint(t.card_fill),
            self.tint(t.card_border),
        );
        // 左側立體圓潤方塊大徽章
        fill_bevel_card_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 16,
            68,
            48,
            48,
            self.tint(t.top_bar),
            self.tint(t.accent_primary),
        );
        let (title, sub) = TILES[self.selected_tile];
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 32,
            87,
            &title[..2],
            self.tint(t.accent_gold),
        );

        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 78,
            70,
            title,
            self.tint(t.accent_gold),
        );
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 78,
            94,
            sub,
            self.tint(t.text_main),
        );
        fill_rect_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 16,
            128,
            296,
            1,
            self.tint(t.card_border),
        );
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 18,
            140,
            "IME: BIG5 13K ZHUYIN + PINYIN",
            self.tint(t.accent_primary),
        );
        draw_text_bgr8(
            fb,
            ScreenKind::Top,
            card_x + 18,
            164,
            "[A] 開機啟動   [L+DN+SEL] 快捷選單",
            self.tint(t.text_main),
        );
    }

    /// 渲染下螢幕 320x240 觸控桌面或覆蓋選單
    pub fn render_bottom(&self, bot_fb: &mut [u8]) {
        let t = self.theme();
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, self.tint(t.bg_dark));

        let bar_labels = ["BOOT", "3D", "MENU", "THEME"];
        for (i, lbl) in bar_labels.iter().enumerate() {
            let bx = 10 + i * 76;
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                bx,
                6,
                70,
                22,
                self.tint(t.top_bar),
                self.tint(t.card_border),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                bx + 14,
                12,
                lbl,
                self.tint(t.text_main),
            );
        }

        for (idx, (title, _)) in TILES.iter().enumerate() {
            let col = idx % 3;
            let row = idx / 3;
            let tx = 12 + col * 100;
            let ty = 42 + row * 82;
            let sel = idx == self.selected_tile;
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                tx,
                ty,
                94,
                72,
                self.tint(if sel { t.top_bar } else { t.card_fill }),
                self.tint(if sel { t.accent_primary } else { t.card_border }),
            );
            // 每個圖示磚上方精緻小圖標方塊
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                tx + 33,
                ty + 10,
                28,
                24,
                self.tint(t.bg_dark),
                self.tint(if sel { t.accent_primary } else { t.card_border }),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                tx + 39,
                ty + 17,
                &title[..2],
                self.tint(t.accent_primary),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                tx + 7,
                ty + 46,
                title,
                self.tint(if sel { t.accent_gold } else { t.text_main }),
            );
        }

        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 212, 320, 28, self.tint(t.top_bar));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 212, 320, 1, self.tint(t.card_border));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            14,
            220,
            "[TOUCH/DPAD] 選擇   [R] 切換風格",
            self.tint(t.text_main),
        );

        if self.overlay_open {
            self.render_overlay_panel(bot_fb);
        }
    }

    /// 單獨重繪下螢幕 `L + ↓ + Select` 系統覆蓋選單面板（PS2 深鈷圓角切角質感，游標移動時僅更新 280x196 區域）
    pub fn render_overlay_panel(&self, bot_fb: &mut [u8]) {
        if !self.overlay_open {
            return;
        }
        let t = self.theme();
        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            20,
            20,
            280,
            200,
            (8, 16, 36),
            (72, 118, 194),
        );
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            34,
            30,
            "ASTRA 星雙快捷選單 [L+DN+SEL]",
            (212, 230, 255),
        );
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 30, 45, 260, 1, (36, 64, 116));

        let items = [
            if self.is_new3ds {
                if self.n3ds_overclock {
                    "N3DS CPU: 804MHZ+L2 [ON]"
                } else {
                    "N3DS CPU: 268MHZ [OFF]"
                }
            } else if self.o3ds_ram_boost {
                "O3DS RAM: MODE3 96MB [ON]"
            } else {
                "O3DS RAM: STOCK 64MB [OFF]"
            },
            if self.night_filter {
                "NIGHT FILTER: ON"
            } else {
                "NIGHT FILTER: OFF"
            },
            t.name,
            if self.slider_3d > 0 {
                "3D PARALLAX: ON"
            } else {
                "3D PARALLAX: OFF"
            },
            "BOOT HORIZON NOW",
            "BACK TO BOOT MENU",
        ];
        for (idx, lbl) in items.iter().enumerate() {
            let ry = 52 + idx * 24;
            let active = idx == self.overlay_cursor;
            fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 28, ry, 264, 20, (8, 16, 36));
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                28,
                ry,
                264,
                20,
                if active { (24, 52, 108) } else { (13, 26, 54) },
                if active { (122, 184, 255) } else { (30, 52, 92) },
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                38,
                ry + 5,
                lbl,
                if active {
                    (248, 252, 255)
                } else {
                    (168, 192, 224)
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_metal_desktop_overlay_and_touch() {
        let mut desk = BareMetalDesktop::new();
        assert!(!desk.overlay_open);
        // L + Down + Select toggles overlay
        assert_eq!(
            desk.handle_keys(PadKeys(PadKeys::L | PadKeys::DPAD_DOWN | PadKeys::SELECT)),
            DesktopAction::Redraw
        );
        assert!(desk.overlay_open);

        // Toggle O3DS RAM boost off via A (default is O3DS)
        assert_eq!(desk.handle_keys(PadKeys(0)), DesktopAction::None);
        assert_eq!(desk.handle_keys(PadKeys(PadKeys::A)), DesktopAction::Redraw);
        assert!(!desk.o3ds_ram_boost);

        // Switch to N3DS mode and toggle 804MHz overclock off via A
        desk.is_new3ds = true;
        assert_eq!(desk.handle_keys(PadKeys(0)), DesktopAction::None);
        assert_eq!(desk.handle_keys(PadKeys(PadKeys::A)), DesktopAction::Redraw);
        assert!(!desk.n3ds_overclock);

        // Close overlay with B
        assert_eq!(desk.handle_keys(PadKeys(PadKeys::B)), DesktopAction::Redraw);
        assert!(!desk.overlay_open);

        // Touch tile 1 twice -> Chainload Pretendo
        assert_eq!(
            desk.handle_touch(TouchPoint { x: 140, y: 70 }),
            DesktopAction::Redraw
        );
        assert_eq!(
            desk.handle_touch(TouchPoint { x: 140, y: 70 }),
            DesktopAction::Chainload(BootSelection::BootForcePretendo)
        );
    }
}
