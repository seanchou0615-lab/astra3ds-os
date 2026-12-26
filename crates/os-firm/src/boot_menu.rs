//! `os-firm` 裸機雙螢幕開機選單與 `.firm` 鏈式載入器 (Chainloader)
//!
//! 開機按住指定熱鍵（或直接首次啟動）時：
//! - **上螢幕 (400x240)**：顯示 `Rust3DS-OS` 系統旗艦橫幅、硬體與中文/雙私服狀態儀表板
//! - **下螢幕 (320x240)**：互動式開機/救援/私服模式選單（支援十字鍵上下選擇、`A` 執行）

use crate::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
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

    /// 在指定位置繪製「星雙系統 Astra3DS」雙星像素徽章 Logo (`24x24`)
    fn draw_astra_dual_star_logo(&self, fb: &mut [u8], screen: ScreenKind, ox: usize, oy: usize) {
        // 外環星框（青曜綠 + 琥珀金雙星交疊，象徵雙螢幕/雙核心/雙輸入/雙私服）
        fill_rect_bgr8(fb, screen, ox + 10, oy, 4, 24, (255, 204, 77));
        fill_rect_bgr8(fb, screen, ox, oy + 10, 24, 4, (255, 204, 77));
        fill_rect_bgr8(fb, screen, ox + 5, oy + 5, 14, 14, (24, 198, 184));
        fill_rect_bgr8(fb, screen, ox + 8, oy + 8, 8, 8, (11, 22, 34));
        fill_rect_bgr8(fb, screen, ox + 10, oy + 10, 4, 4, (255, 235, 145));
    }

    /// 繪製上螢幕 (400x240 BGR8)：「星雙系統 Astra3DS」星夜青金主題與系統總覽
    pub fn render_top_screen(&self, top_fb: &mut [u8]) {
        // 星夜深青底色
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 240, (9, 18, 28));
        // 頂部青曜金雙色橫幅
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 40, (14, 94, 98));
        fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 38, 400, 2, (245, 194, 66));
        self.draw_astra_dual_star_logo(top_fb, ScreenKind::Top, 12, 8);
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            44,
            14,
            "ASTRA3DS 星雙OS V2.0 [中文+雙私服]",
            (255, 244, 204),
        );

        // 系統架構卡片框
        draw_border_bgr8(top_fb, ScreenKind::Top, 14, 50, 372, 176, (32, 182, 172));
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            64,
            "BRAND  : ASTRA3DS 星雙 (ARM9 + ARM11)",
            (102, 242, 228),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            86,
            "GAMES  : 3DS / NDS(TWL) / GBA(AGB) 100%",
            (170, 248, 195),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            108,
            "IME    : 中文 13K萬字 (注音+拼音 UTF16)",
            (255, 214, 102),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            130,
            "NET 1  : PRETENDO NETWORK [ACT SLOT 2]",
            (142, 225, 255),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            152,
            "NET 2  : BREWTENDO ESHOP  [ACT SLOT 3]",
            (255, 182, 135),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            174,
            "STORE  : QR CAM:U + UNIVERSAL-DB STORE",
            (195, 232, 255),
        );
        draw_text_bgr8(
            top_fb,
            ScreenKind::Top,
            28,
            198,
            "HOTKEY : L + DOWN + SELECT IN-GAME MENU",
            (150, 180, 188),
        );
    }

    /// 單獨繪製下螢幕指定一列選單項目（供局部髒矩形重繪使用，避免整張 320x240 畫面重刷）
    pub fn render_menu_row(&self, bot_fb: &mut [u8], idx: usize) {
        if idx >= MENU_ITEMS.len() {
            return;
        }
        let (_, label) = MENU_ITEMS[idx];
        let row_y = 34 + idx * 25;
        let selected = idx == self.cursor;
        if selected {
            fill_rect_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                10,
                row_y,
                300,
                22,
                (20, 132, 128),
            );
            draw_border_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                10,
                row_y,
                300,
                22,
                (245, 198, 78),
            );
            draw_text_bgr8(bot_fb, ScreenKind::Bottom, 18, row_y + 5, ">", (255, 224, 96));
        } else {
            fill_rect_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                10,
                row_y,
                300,
                22,
                (18, 34, 48),
            );
        }
        let fg = if selected {
            (255, 255, 255)
        } else {
            (168, 198, 206)
        };
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 32, row_y + 5, label, fg);
    }

    /// 游標上下移動時僅重繪「舊游標列」與「新游標列」，減少 >90% VRAM 寫入流量
    pub fn render_cursor_delta(&self, bot_fb: &mut [u8], prev_cursor: usize) {
        if prev_cursor != self.cursor {
            self.render_menu_row(bot_fb, prev_cursor);
        }
        self.render_menu_row(bot_fb, self.cursor);
    }

    /// 繪製下螢幕 (320x240 BGR8)：「星夜青金」互動式開機模式與電源救援選單
    pub fn render_bottom_screen(&self, bot_fb: &mut [u8]) {
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, (11, 22, 33));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 28, (18, 72, 80));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            12,
            8,
            "ASTRA3DS 星雙 BOOT &雙私服 SELECT",
            (255, 232, 168),
        );

        for idx in 0..MENU_ITEMS.len() {
            self.render_menu_row(bot_fb, idx);
        }

        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            12,
            218,
            "[UP/DN/TOUCH]   [A] OK   [X] 3D DESKTOP",
            (130, 155, 190),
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
