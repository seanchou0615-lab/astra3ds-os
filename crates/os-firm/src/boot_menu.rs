//! `os-firm` 裸機雙螢幕開機選單與 `.firm` 鏈式載入器 (Chainloader)
//!
//! 開機按住指定熱鍵（或直接首次啟動）時：
//! - **上螢幕 (400x240)**：顯示 `Rust3DS-OS` 系統旗艦橫幅、硬體與中文/雙私服狀態儀表板
//! - **下螢幕 (320x240)**：互動式開機/救援/私服模式選單（支援十字鍵上下選擇、`A` 執行）

use crate::font::{draw_text_bgr8, fill_bevel_card_bgr8, fill_rect_bgr8};
use crate::touch::{TouchPoint, TouchRect};
use crate::{FirmHeader, McuPowerCommand, PadKeys, ScreenKind};

/// 開機選單預設啟動模式選項
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootSelection {
    /// 預設：雙私服智慧分流 (Pretendo Slot 2 + Brewtendo Slot 3) + 全域中文鍵盤
    BootSmartDual,
    /// 強制全域 Pretendo 連線模式 (Slot 2 PNID)
    BootForcePretendo,
    /// 強制全域 Brewtendo 復活 eShop 模式 (Slot 3 Axiom)
    BootForceBrewtendo,
    /// 原廠離線相容模式 (Slot 1 Official)
    BootOfflineStock,
    /// 進入星雙 3D 桌面與覆蓋選單 (支援觸控與 L+↓+Select)
    EnterDesktop3d,
    /// 重新開機 (I2C MCU Reboot)
    RebootConsole,
    /// 安全關機 (I2C MCU PowerOff)
    PowerOffConsole,
}

pub const MENU_ITEMS: [(BootSelection, &str); 7] = [
    (
        BootSelection::BootSmartDual,
        "開機: 雙私服 PRETENDO+BREWTENDO",
    ),
    (
        BootSelection::BootForcePretendo,
        "開機: PRETENDO ONLY (SLOT 2)",
    ),
    (
        BootSelection::BootForceBrewtendo,
        "開機: BREWTENDO ESHOP (SLOT 3)",
    ),
    (
        BootSelection::BootOfflineStock,
        "開機: STOCK OFFLINE (SLOT 1)",
    ),
    (
        BootSelection::EnterDesktop3d,
        "桌面: ASTRA3DS 3D 桌面與選單",
    ),
    (BootSelection::RebootConsole, "重開機 REBOOT SYSTEM"),
    (BootSelection::PowerOffConsole, "關機 POWER OFF"),
];

/// 開機選單互動結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    None,
    CursorMoved(usize),
    ChainloadHorizon(BootSelection),
    EnterDesktop,
    McuPower(McuPowerCommand),
}

/// 裸機開機選單控制器（含按鍵邊緣觸發防彈跳與觸控點擊判定）
pub struct BareMetalBootMenu {
    pub cursor: usize,
    prev_keys: PadKeys,
}

impl Default for BareMetalBootMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl BareMetalBootMenu {
    pub const fn new() -> Self {
        Self {
            cursor: 0,
            prev_keys: PadKeys(0),
        }
    }

    fn activate_cursor(&self) -> MenuEvent {
        let (choice, _) = MENU_ITEMS[self.cursor];
        match choice {
            BootSelection::RebootConsole => MenuEvent::McuPower(McuPowerCommand::RebootSystem),
            BootSelection::PowerOffConsole => MenuEvent::McuPower(McuPowerCommand::PowerOff),
            BootSelection::EnterDesktop3d => MenuEvent::EnterDesktop,
            mode => MenuEvent::ChainloadHorizon(mode),
        }
    }

    /// 處理下螢幕觸控點擊 (320x240)，點選任一列直接移動游標並觸發
    pub fn handle_touch(&mut self, pt: TouchPoint) -> MenuEvent {
        for idx in 0..MENU_ITEMS.len() {
            let row_y = (34 + idx * 25) as u16;
            if TouchRect::new(10, row_y, 300, 22).contains(pt) {
                self.cursor = idx;
                return self.activate_cursor();
            }
        }
        MenuEvent::None
    }

    /// 輸入當前按鍵狀態，以邊緣觸發 (Newly Pressed) 處理上下選單與確認
    pub fn handle_input(&mut self, current: PadKeys) -> MenuEvent {
        let newly_pressed = PadKeys(current.0 & !self.prev_keys.0);
        self.prev_keys = current;

        if newly_pressed.is_pressed(PadKeys::DPAD_DOWN) {
            self.cursor = (self.cursor + 1) % MENU_ITEMS.len();
            return MenuEvent::CursorMoved(self.cursor);
        }
        if newly_pressed.is_pressed(PadKeys::DPAD_UP) {
            self.cursor = if self.cursor == 0 {
                MENU_ITEMS.len() - 1
            } else {
                self.cursor - 1
            };
            return MenuEvent::CursorMoved(self.cursor);
        }
        if newly_pressed.is_pressed(PadKeys::A) {
            return self.activate_cursor();
        }
        if newly_pressed.is_pressed(PadKeys::X) {
            return MenuEvent::EnterDesktop;
        }
        MenuEvent::None
    }

    /// 在指定位置繪製「星雙系統 Astra3DS」PS2 冰藍水晶雙星徽章 (`20x20`)
    fn draw_astra_dual_star_logo(&self, fb: &mut [u8], screen: ScreenKind, ox: usize, oy: usize) {
        fill_rect_bgr8(fb, screen, ox + 8, oy, 4, 20, (122, 184, 255));
        fill_rect_bgr8(fb, screen, ox, oy + 8, 20, 4, (122, 184, 255));
        fill_bevel_card_bgr8(
            fb,
            screen,
            ox + 4,
            oy + 4,
            12,
            12,
            (18, 36, 76),
            (186, 218, 255),
        );
        fill_rect_bgr8(fb, screen, ox + 8, oy + 8, 4, 4, (238, 246, 255));
    }

    /// 繪製上螢幕 (400x240 BGR8)：「PS2 經典深鈷星雲」極簡開機總覽
    pub fn render_top_screen(&self, top_fb: &mut [u8]) {
        // PS2 深海鈷藍星雲背景
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 240, (4, 9, 24));
        // 遠景星雲水晶光點（低飽和冰藍，不刺眼）
        for &(ox, oy) in &[
            (54usize, 46usize),
            (338, 48),
            (28, 134),
            (368, 152),
            (72, 216),
            (318, 220),
        ] {
            fill_rect_bgr8(top_fb, ScreenKind::Top, ox, oy, 3, 3, (32, 62, 122));
            fill_rect_bgr8(top_fb, ScreenKind::Top, ox + 1, oy + 1, 1, 1, (148, 198, 255));
        }

        // 極簡頂部霧面橫幅 + 1px 柔和分隔細線
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 34, (10, 20, 46));
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 33, 400, 1, (44, 78, 138));
        self.draw_astra_dual_star_logo(top_fb, ScreenKind::Top, 14, 7);
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            42,
            11,
            "ASTRA3DS 星雙OS V2.0  [中文 + 雙私服]",
            (236, 244, 255),
        );

        // 圓潤切角主資訊卡（取代生硬直角青色方框）
        fill_bevel_card_bgr8(
            top_fb,
            ScreenKind::Top,
            16,
            46,
            368,
            178,
            (10, 22, 50),
            (46, 82, 146),
        );
        // 左側靜謐冰藍飾條
        fill_rect_bgr8(top_fb, ScreenKind::Top, 26, 60, 3, 150, (110, 172, 248));

        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            62,
            "CORE   : ASTRA3DS 星雙 (ARM9 + ARM11)",
            (226, 236, 255),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            84,
            "COMPAT : 3DS / NDS(TWL) / GBA(AGB) 100%",
            (168, 198, 238),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            106,
            "IME    : 中文 13K (注音 + 拼音 UTF16)",
            (132, 190, 255),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            128,
            "SLOT 2 : PRETENDO NETWORK (PNID)",
            (194, 218, 252),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            150,
            "SLOT 3 : BREWTENDO ESHOP  (AXIOM)",
            (194, 218, 252),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            172,
            "STORE  : QR CAM:U + UNIVERSAL-DB",
            (154, 182, 224),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            38,
            196,
            "MENU   : L + DOWN + SELECT 選單",
            (126, 154, 198),
        );
    }

    /// 單獨繪製下螢幕指定一列選單項目（圓潤切角膠囊列 + 局部髒矩形重繪）
    pub fn render_menu_row(&self, bot_fb: &mut [u8], idx: usize) {
        if idx >= MENU_ITEMS.len() {
            return;
        }
        let (_, label) = MENU_ITEMS[idx];
        let row_y = 34 + idx * 25;
        let selected = idx == self.cursor;
        // 先鋪平單列底色確保切角邊緣乾淨
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 10, row_y, 300, 22, (6, 12, 28));
        if selected {
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                10,
                row_y,
                300,
                22,
                (22, 48, 98),
                (122, 184, 255),
            );
            fill_rect_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                16,
                row_y + 5,
                3,
                12,
                (186, 220, 255),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                26,
                row_y + 5,
                label,
                (248, 252, 255),
            );
        } else {
            fill_bevel_card_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                10,
                row_y,
                300,
                22,
                (11, 22, 46),
                (28, 48, 86),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                26,
                row_y + 5,
                label,
                (164, 186, 218),
            );
        }
    }

    /// 游標上下移動時僅重繪「舊游標列」與「新游標列」，減少 >90% VRAM 寫入流量
    pub fn render_cursor_delta(&self, bot_fb: &mut [u8], prev_cursor: usize) {
        if prev_cursor != self.cursor {
            self.render_menu_row(bot_fb, prev_cursor);
        }
        self.render_menu_row(bot_fb, self.cursor);
    }

    /// 繪製下螢幕 (320x240 BGR8)：「PS2 深鈷極簡」互動式開機與私服選單
    pub fn render_bottom_screen(&self, bot_fb: &mut [u8]) {
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, (6, 12, 28));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 28, (12, 24, 52));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 27, 320, 1, (40, 70, 124));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            14,
            8,
            "ASTRA3DS 星雙開機與雙私服選單",
            (220, 234, 255),
        );

        for idx in 0..MENU_ITEMS.len() {
            self.render_menu_row(bot_fb, idx);
        }

        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            14,
            218,
            "[DPAD/TOUCH] 選擇   [A] 開機   [X] 桌面",
            (132, 158, 198),
        );
    }
}

/// 驗證準備鏈式載入的底層 `.firm` 映像區段完整性（邊界檢查，防止損毀映像寫壞記憶體）
pub fn validate_chainload_firm(firm_bytes: &[u8]) -> Result<(u32, u32, usize), &'static str> {
    if firm_bytes.len() < FirmHeader::HEADER_SIZE {
        return Err("FIRM image smaller than 512-byte header");
    }
    // 安全解析前 512 bytes Header
    let hdr = unsafe { &*(firm_bytes.as_ptr() as *const FirmHeader) };
    if !hdr.is_valid() {
        return Err("Invalid FIRM magic or zero ARM9 entry");
    }

    let mut active_sections = 0usize;
    for sec in &hdr.sections {
        if sec.byte_size == 0 {
            continue;
        }
        let end = (sec.byte_offset as usize)
            .checked_add(sec.byte_size as usize)
            .ok_or("FIRM section offset overflow")?;
        if end > firm_bytes.len() {
            return Err("FIRM section truncated");
        }
        active_sections += 1;
    }

    if active_sections == 0 {
        return Err("FIRM contains no loadable sections");
    }
    Ok((hdr.arm9_entry, hdr.arm11_entry, active_sections))
}
