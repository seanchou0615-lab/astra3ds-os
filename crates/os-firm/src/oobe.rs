//! `oobe`: 星雙系統 Astra3DS 首次開機引導精靈 (First-Boot Setup Wizard, `#![no_std]`)
//!
//! 在首次開機（尚未建立 `SD:/rust3ds/oobe_done.cfg`）時自動引導玩家完成 4 項基礎設定：
//! 1. 主機機種確認與記憶體策略（`O3DS 96MB Mode 3` / `N3DS 804MHz+L2`）
//! 2. 預設中文輸入法（`大千注音` / `QWERTY 拼音`，繁體 / 簡體）
//! 3. 雙私服分流策略（`Pretendo + Brewtendo 智慧分流` / 單一私服 / 離線）
//! 4. 桌面風格選擇（`PS2 經典星雲` / `極簡純白` / `極簡霧灰`）

use crate::boot_menu::BootSelection;
use crate::desktop::THEMES;
use crate::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
use crate::touch::{TouchPoint, TouchRect};
use crate::{PadKeys, ScreenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OobeImeDefault {
    ZhuyinTrad,
    PinyinTrad,
    PinyinSimp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstBootConfig {
    pub o3ds_ram_boost: bool,
    pub ime_default: OobeImeDefault,
    pub boot_policy: BootSelection,
    pub theme_idx: usize,
}

impl Default for FirstBootConfig {
    fn default() -> Self {
        Self {
            o3ds_ram_boost: true,
            ime_default: OobeImeDefault::ZhuyinTrad,
            boot_policy: BootSelection::BootSmartDual,
            theme_idx: 0, // PS2 NEBULA
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OobeEvent {
    None,
    Redraw,
    Completed(FirstBootConfig),
}

pub struct FirstBootWizard {
    pub step: usize, // 0..=3
    pub cursor: usize,
    pub is_new3ds: bool,
    pub config: FirstBootConfig,
    prev_keys: PadKeys,
}

impl Default for FirstBootWizard {
    fn default() -> Self {
        Self::new(false)
    }
}

impl FirstBootWizard {
    pub const fn new(is_new3ds: bool) -> Self {
        Self {
            step: 0,
            cursor: 0,
            is_new3ds,
            config: FirstBootConfig {
                o3ds_ram_boost: !is_new3ds,
                ime_default: OobeImeDefault::ZhuyinTrad,
                boot_policy: BootSelection::BootSmartDual,
                theme_idx: 0,
            },
            prev_keys: PadKeys(0),
        }
    }

    fn option_count(&self) -> usize {
        match self.step {
            0 => 2, // Hardware opt
            1 => 3, // IME default
            2 => 4, // Private server policy
            _ => 3, // Theme
        }
    }

    fn apply_step_selection(&mut self) -> OobeEvent {
        match self.step {
            0 => {
                self.config.o3ds_ram_boost = self.cursor == 0;
            }
            1 => {
                self.config.ime_default = match self.cursor {
                    0 => OobeImeDefault::ZhuyinTrad,
                    1 => OobeImeDefault::PinyinTrad,
                    _ => OobeImeDefault::PinyinSimp,
                };
            }
            2 => {
                self.config.boot_policy = match self.cursor {
                    0 => BootSelection::BootSmartDual,
                    1 => BootSelection::BootForcePretendo,
                    2 => BootSelection::BootForceBrewtendo,
                    _ => BootSelection::BootOfflineStock,
                };
            }
            _ => {
                self.config.theme_idx = self.cursor % THEMES.len();
                return OobeEvent::Completed(self.config);
            }
        }
        self.step += 1;
        self.cursor = 0;
        OobeEvent::Redraw
    }

    pub fn handle_keys(&mut self, current: PadKeys) -> OobeEvent {
        let newly = PadKeys(current.0 & !self.prev_keys.0);
        self.prev_keys = current;

        let count = self.option_count();
        if newly.is_pressed(PadKeys::DPAD_DOWN) {
            self.cursor = (self.cursor + 1) % count;
            return OobeEvent::Redraw;
        }
        if newly.is_pressed(PadKeys::DPAD_UP) {
            self.cursor = if self.cursor == 0 { count - 1 } else { self.cursor - 1 };
            return OobeEvent::Redraw;
        }
        if newly.is_pressed(PadKeys::B) && self.step > 0 {
            self.step -= 1;
            self.cursor = 0;
            return OobeEvent::Redraw;
        }
        if newly.is_pressed(PadKeys::A) {
            return self.apply_step_selection();
        }
        OobeEvent::None
    }

    pub fn handle_touch(&mut self, pt: TouchPoint) -> OobeEvent {
        let count = self.option_count();
        for idx in 0..count {
            let ry = (56 + idx * 34) as u16;
            if TouchRect::new(16, ry, 288, 28).contains(pt) {
                self.cursor = idx;
                return self.apply_step_selection();
            }
        }
        if self.step > 0 && TouchRect::new(16, 206, 90, 24).contains(pt) {
            self.step -= 1;
            self.cursor = 0;
            return OobeEvent::Redraw;
        }
        OobeEvent::None
    }

    pub fn render_top_screen(&self, top_fb: &mut [u8]) {
        let t = &THEMES[self.config.theme_idx % THEMES.len()];
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 240, t.bg_dark);
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 32, t.top_bar);
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            16,
            11,
            "ASTRA3DS 首次開機引導 SETUP",
            t.accent_gold,
        );

        draw_border_bgr8(top_fb, ScreenKind::Top, 24, 48, 352, 160, t.accent_primary);
        let (title, desc1, desc2) = match self.step {
            0 => (
                "STEP 1/4 : 機種與記憶體最佳化",
                if self.is_new3ds {
                    "DETECTED: NEW 3DS (256MB)"
                } else {
                    "DETECTED: OLD 3DS (128MB)"
                },
                "O3DS MODE3 可釋放至 96MB 給遊戲",
            ),
            1 => (
                "STEP 2/4 : 預設中文輸入法",
                "支援大千 41 鍵注音與 QWERTY 拼音",
                "內建 BIG5 13,059 萬字詞庫",
            ),
            2 => (
                "STEP 3/4 : 雙私服連線設定",
                "PRETENDO (對戰) + BREWTENDO (ESHOP)",
                "ACT 帳號槽自動隔離不互撞",
            ),
            _ => (
                "STEP 4/4 : 選擇系統風格",
                "PS2 經典星雲 / 極簡純白 / 極簡霧灰",
                "完成後隨時可按 R 或進選單切換",
            ),
        };
        draw_text_bgr8(top_fb, ScreenKind::Top, 40, 72, title, t.accent_gold);
        draw_text_bgr8(top_fb, ScreenKind::Top, 40, 110, desc1, t.text_main);
        draw_text_bgr8(top_fb, ScreenKind::Top, 40, 138, desc2, t.accent_primary);

        // Step progress dots
        for s in 0..4 {
            let color = if s <= self.step {
                t.accent_primary
            } else {
                t.card_fill
            };
            fill_rect_bgr8(top_fb, ScreenKind::Top, 160 + s * 22, 184, 14, 6, color);
        }
    }

    pub fn render_bottom_screen(&self, bot_fb: &mut [u8]) {
        let t = &THEMES[self.config.theme_idx % THEMES.len()];
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, t.bg_dark);
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 28, t.top_bar);
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            14,
            9,
            "請選擇設定項目 (觸控或按 A)",
            t.accent_gold,
        );

        let labels: [&str; 4] = match self.step {
            0 => [
                "O3DS MODE3 96MB 釋放 (推薦)",
                "原廠標準 64MB 模式",
                "",
                "",
            ],
            1 => [
                "繁體中文 — 大千注音 (預設)",
                "繁體中文 — QWERTY 拼音",
                "簡體中文 — QWERTY 拼音",
                "",
            ],
            2 => [
                "雙私服智慧分流 (PRETENDO+BREW)",
                "僅使用 PRETENDO (SLOT 2)",
                "僅使用 BREWTENDO (SLOT 3)",
                "離線原廠相容 (SLOT 1)",
            ],
            _ => [
                "PS2 經典星雲 (COBALT NEBULA)",
                "極簡純白 (MINIMAL WHITE)",
                "極簡霧灰 (MINIMAL SLATE)",
                "",
            ],
        };

        let count = self.option_count();
        for idx in 0..count {
            let ry = 56 + idx * 34;
            let sel = idx == self.cursor;
            fill_rect_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                16,
                ry,
                288,
                28,
                if sel { t.top_bar } else { t.card_fill },
            );
            draw_border_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                16,
                ry,
                288,
                28,
                if sel { t.accent_primary } else { t.top_bar },
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                28,
                ry + 8,
                labels[idx],
                if sel { t.accent_gold } else { t.text_main },
            );
        }

        if self.step > 0 {
            draw_border_bgr8(bot_fb, ScreenKind::Bottom, 16, 206, 90, 24, t.accent_primary);
            draw_text_bgr8(bot_fb, ScreenKind::Bottom, 28, 213, "[B] 上一步", t.text_main);
        }
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            156,
            213,
            if self.step == 3 { "[A] 完成設定" } else { "[A] 下一步" },
            t.accent_primary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_boot_wizard_completes_four_steps() {
        let mut wiz = FirstBootWizard::new(false);
        assert_eq!(wiz.step, 0);
        // Step 0 -> Step 1
        assert_eq!(wiz.handle_keys(PadKeys(PadKeys::A)), OobeEvent::Redraw);
        assert_eq!(wiz.step, 1);
        // Back to Step 0 via B
        assert_eq!(wiz.handle_keys(PadKeys(0)), OobeEvent::None);
        assert_eq!(wiz.handle_keys(PadKeys(PadKeys::B)), OobeEvent::Redraw);
        assert_eq!(wiz.step, 0);

        // Touch step 0..3 to complete
        assert_eq!(
            wiz.handle_touch(TouchPoint { x: 80, y: 65 }),
            OobeEvent::Redraw
        );
        assert_eq!(
            wiz.handle_touch(TouchPoint { x: 80, y: 65 }),
            OobeEvent::Redraw
        );
        assert_eq!(
            wiz.handle_touch(TouchPoint { x: 80, y: 65 }),
            OobeEvent::Redraw
        );
        match wiz.handle_touch(TouchPoint { x: 80, y: 98 }) {
            OobeEvent::Completed(cfg) => {
                assert!(cfg.o3ds_ram_boost);
                assert_eq!(cfg.theme_idx, 1); // MINIMAL WHITE
            }
            _ => panic!("expected Completed"),
        }
    }
}
