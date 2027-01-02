#![no_std]

//! `os-firm`: 3DS Bare-Metal `.firm` Boot Core (`no_std`)
//!
//! 負責：
//! 1. 定義 3DS 原生 `.firm` 512-byte 韌體檔頭與區段結構
//! 2. 接收 boot9strap / Luma Chainloader 傳入的 `BootArgs`（雙螢幕 VRAM Framebuffer 位址）
//! 3. 直接操作 3DS 硬體暫存器：`HID_PAD` (`0x10146000`) 按鍵讀取、旋轉 90 度 `BGR8` 畫面繪製
//! 4. ARM9 I2C MCU 電源控制（關機 / 重開機 / 鏈式載入 Horizon 核心以執行所有原版遊戲）

/// 3DS 硬體記憶體映射位址常數 (Memory-Mapped I/O)
pub mod mmio {
    /// ARM9 內部專用記憶體起始位址 (1 MB)
    pub const ARM9_MEM_BASE: u32 = 0x0800_0000;
    /// `.firm` ARM9 核心安全載入位址（避開 B9S 工作區）
    pub const ARM9_ENTRY_DEFAULT: u32 = 0x0800_6000;
    /// AXI WRAM 起始位址（通常放置 ARM11 啟動 Stub）
    pub const AXI_WRAM_BASE: u32 = 0x1FF8_0000;
    /// FCRAM 主記憶體起始位址（Old 3DS: 128MB, New 3DS: 256MB）
    pub const FCRAM_BASE: u32 = 0x2000_0000;
    /// VRAM 視訊記憶體起始位址 (6 MB)
    pub const VRAM_BASE: u32 = 0x1800_0000;
    /// B9S 預設上螢幕左眼 Framebuffer 位址 (240x400 BGR8)
    pub const TOP_FB_DEFAULT: u32 = 0x1830_0000;
    /// B9S 預設下螢幕 Framebuffer 位址 (240x320 BGR8)
    pub const BOTTOM_FB_DEFAULT: u32 = 0x1834_6500;
    /// 按鍵狀態暫存器 (16-bit, Active-Low: 0 = 按下, 1 = 放開)
    pub const HID_PAD_REG: u32 = 0x1014_6000;
    /// ARM9 I2C Bus 2 (連接電源管理 MCU) 基底位址
    pub const I2C2_BASE: u32 = 0x1014_4000;
}

/// 3DS 實體按鍵遮罩 (`HID_PAD` 反相後的 Active-High 位元)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadKeys(pub u16);

impl PadKeys {
    pub const A: u16 = 1 << 0;
    pub const B: u16 = 1 << 1;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const DPAD_RIGHT: u16 = 1 << 4;
    pub const DPAD_LEFT: u16 = 1 << 5;
    pub const DPAD_UP: u16 = 1 << 6;
    pub const DPAD_DOWN: u16 = 1 << 7;
    pub const R: u16 = 1 << 8;
    pub const L: u16 = 1 << 9;
    pub const X: u16 = 1 << 10;
    pub const Y: u16 = 1 << 11;

    /// 將硬體暫存器原始值 (Active-Low) 轉為邏輯按鍵狀態
    #[inline]
    pub const fn from_raw_reg(raw_active_low: u16) -> Self {
        Self((!raw_active_low) & 0x0FFF)
    }

    #[inline]
    pub const fn is_pressed(self, mask: u16) -> bool {
        (self.0 & mask) == mask
    }

    /// 檢查是否觸發「遊戲中呼出系統背景選單」快捷鍵 (預設 L + Down + Select)
    #[inline]
    pub const fn is_overlay_combo(self) -> bool {
        self.is_pressed(Self::L | Self::DPAD_DOWN | Self::SELECT)
    }
}

/// `.firm` 區段複製方式
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmCopyMethod {
    Ndma = 0,
    Xdma = 1,
    Memcpy = 2,
}

/// `.firm` 區段描述子 (`0x30` bytes)
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirmSectionHeader {
    pub byte_offset: u32,
    pub load_address: u32,
    pub byte_size: u32,
    pub copy_method: u32,
    pub sha256: [u8; 32],
}

/// `.firm` 512-byte (`0x200`) 原生檔頭結構
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FirmHeader {
    pub magic: [u8; 4], // b"FIRM"
    pub boot_priority: u32,
    pub arm11_entry: u32,
    pub arm9_entry: u32,
    pub reserved: [u8; 0x30],
    pub sections: [FirmSectionHeader; 4],
    pub rsa2048_signature: [u8; 0x100],
}

impl FirmHeader {
    pub const MAGIC: [u8; 4] = *b"FIRM";
    pub const HEADER_SIZE: usize = 0x200;

    pub const fn is_valid(&self) -> bool {
        self.magic[0] == b'F'
            && self.magic[1] == b'I'
            && self.magic[2] == b'R'
            && self.magic[3] == b'M'
            && self.arm9_entry != 0
    }
}

/// boot9strap (`argc >= 2`) 傳入的雙螢幕 Framebuffer 指標結構
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct B9sFramebuffers {
    pub top_left: *mut u8,
    pub top_right: *mut u8,
    pub bottom: *mut u8,
}

/// 3DS 螢幕尺寸規格（注意：3DS 硬體面板原生為直向 240 高，逆時針旋轉 90 度存放 BGR8）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKind {
    Top,    // 400 x 240
    Bottom, // 320 x 240
}

impl ScreenKind {
    pub const fn width(self) -> usize {
        match self {
            ScreenKind::Top => 400,
            ScreenKind::Bottom => 320,
        }
    }

    pub const fn height(self) -> usize {
        240
    }

    pub const fn framebuffer_bytes(self) -> usize {
        self.width() * self.height() * 3
    }

    /// 計算邏輯橫向座標 `(x, y)` 對應至 3DS 旋轉 BGR8 Framebuffer 的 byte offset
    /// 原點 `(0, 0)` 為左上角：`x` 向右遞增 (`0..width`)，`y` 向下遞增 (`0..240`)
    #[inline]
    pub const fn pixel_offset(self, x: usize, y: usize) -> Option<usize> {
        let w = self.width();
        let h = self.height();
        if x >= w || y >= h {
            return None;
        }
        // 3DS 每一個直行 (column x) 由下往上存放 240 個像素
        let rotated_row = (h - 1) - y;
        Some((x * h + rotated_row) * 3)
    }
}

/// 在给定的 BGR8 緩衝區畫出單一像素（同時支援實機 VRAM slice 與電腦端模擬測試）
#[inline]
pub fn put_pixel_bgr8(buf: &mut [u8], screen: ScreenKind, x: usize, y: usize, rgb: (u8, u8, u8)) {
    if let Some(off) = screen.pixel_offset(x, y) {
        if off + 2 < buf.len() {
            buf[off] = rgb.2;     // Blue
            buf[off + 1] = rgb.1; // Green
            buf[off + 2] = rgb.0; // Red
        }
    }
}

/// ARM9 MCU 電源動作指令碼（寫入 I2C Device `0x4A`, Register `0x20`）
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McuPowerCommand {
    PowerOff = 1 << 0,
    RebootSystem = 1 << 2,
}

pub mod audio;
pub mod boot_menu;
pub mod chainload;
pub mod desktop;
pub mod fatfs;
pub mod font;
pub mod game;
pub mod i2c_mcu;
pub mod oobe;
pub mod sdmmc;
pub mod touch;

/// ARM9 裸機硬體迴圈核心（支援首次開機引導 OOBE + D-Pad + SPI3 觸控筆 + 3D 桌面 + 內建裸眼 3D 遊戲 + `L+↓+Select` 覆蓋選單）
pub unsafe fn run_arm9_boot_menu_loop(
    top_left_fb_ptr: *mut u8,
    top_right_fb_ptr: *mut u8,
    bot_fb_ptr: *mut u8,
    first_boot: bool,
) -> boot_menu::BootSelection {
    let top_left_fb =
        core::slice::from_raw_parts_mut(top_left_fb_ptr, ScreenKind::Top.framebuffer_bytes());
    let mut top_right_opt = if !top_right_fb_ptr.is_null() && top_right_fb_ptr != top_left_fb_ptr {
        Some(core::slice::from_raw_parts_mut(
            top_right_fb_ptr,
            ScreenKind::Top.framebuffer_bytes(),
        ))
    } else {
        None
    };
    let bot_fb =
        core::slice::from_raw_parts_mut(bot_fb_ptr, ScreenKind::Bottom.framebuffer_bytes());

    let mut menu = boot_menu::BareMetalBootMenu::new();
    let mut desk = desktop::BareMetalDesktop::new();
    #[cfg(target_arch = "arm")]
    desk.detect_hardware();
    let mut wiz = oobe::FirstBootWizard::new(desk.is_new3ds);
    let mut star_game = game::StarfighterGame::new();
    let mut touch_hw = touch::Arm9CodecTouch;
    let mut touch_tracker = touch::TouchTracker::default();
    let mut in_oobe = first_boot;
    let mut in_desktop = false;
    let mut in_game = false;

    if in_oobe {
        wiz.render_top_screen(top_left_fb);
        wiz.render_bottom_screen(bot_fb);
    } else {
        menu.render_top_screen(top_left_fb);
        menu.render_bottom_screen(bot_fb);
    }

    let mut idle_tick: u8 = 0;

    loop {
        let raw_pad = core::ptr::read_volatile(mmio::HID_PAD_REG as *const u16);
        let keys = PadKeys::from_raw_reg(raw_pad);

        // 觸控筆未按下時每 4 個週期才輪詢一次 SPI3 CODEC（遊戲進行中或按下期間每週期即時取樣）
        let touch_ev = if in_game || touch_tracker.is_pen_down() || (idle_tick & 3) == 0 {
            touch_tracker.update(touch::TouchSource::sample(&mut touch_hw))
        } else {
            touch::TouchEvent::None
        };
        idle_tick = idle_tick.wrapping_add(1);

        let mut did_work = false;

        if in_game {
            let active_touch = match touch_ev {
                touch::TouchEvent::Pressed(pt) | touch::TouchEvent::Held(pt) => Some(pt),
                _ => None,
            };
            match star_game.tick(keys, active_touch) {
                game::GameLoopOutcome::Continue => {}
                game::GameLoopOutcome::Redraw => {
                    star_game.render_top_stereo(
                        top_left_fb,
                        top_right_opt.as_deref_mut(),
                        desk.slider_3d,
                    );
                    star_game.render_bottom(bot_fb);
                }
                game::GameLoopOutcome::ExitToDesktop => {
                    in_game = false;
                    desk.render_top_stereo(top_left_fb, top_right_opt.as_deref_mut());
                    desk.render_bottom(bot_fb);
                }
            }
            // ARM9 ~60 FPS 影格節拍控制
            for _ in 0..24_000u32 {
                core::hint::spin_loop();
            }
            continue;
        }

        if in_oobe {
            let mut oev = wiz.handle_keys(keys);
            if oev == oobe::OobeEvent::None {
                if let touch::TouchEvent::Pressed(pt) = touch_ev {
                    oev = wiz.handle_touch(pt);
                }
            }
            match oev {
                oobe::OobeEvent::None => {}
                oobe::OobeEvent::Redraw => {
                    did_work = true;
                    wiz.render_top_screen(top_left_fb);
                    wiz.render_bottom_screen(bot_fb);
                }
                oobe::OobeEvent::Completed(cfg) => {
                    did_work = true;
                    desk.theme_idx = cfg.theme_idx;
                    desk.o3ds_ram_boost = cfg.o3ds_ram_boost;
                    in_oobe = false;
                    in_desktop = true;
                    desk.render_top_stereo(top_left_fb, top_right_opt.as_deref_mut());
                    desk.render_bottom(bot_fb);
                }
            }
        } else if !in_desktop {
            let prev_cursor = menu.cursor;
            let mut ev = menu.handle_input(keys);
            if ev == boot_menu::MenuEvent::None {
                if let touch::TouchEvent::Pressed(pt) = touch_ev {
                    ev = menu.handle_touch(pt);
                }
            }
            match ev {
                boot_menu::MenuEvent::None => {}
                boot_menu::MenuEvent::CursorMoved(_) => {
                    did_work = true;
                    menu.render_cursor_delta(bot_fb, prev_cursor);
                }
                boot_menu::MenuEvent::EnterDesktop => {
                    did_work = true;
                    in_desktop = true;
                    desk.render_top_stereo(top_left_fb, top_right_opt.as_deref_mut());
                    desk.render_bottom(bot_fb);
                }
                boot_menu::MenuEvent::McuPower(cmd) => {
                    let mut bus = i2c_mcu::Arm9HwI2c2;
                    let _ = i2c_mcu::trigger_mcu_power(&mut bus, cmd);
                }
                boot_menu::MenuEvent::ChainloadHorizon(selection) => {
                    return selection;
                }
            }
        } else {
            let mut act = desk.handle_keys(keys);
            if act == desktop::DesktopAction::None {
                if let touch::TouchEvent::Pressed(pt) = touch_ev {
                    act = desk.handle_touch(pt);
                }
            }
            match act {
                desktop::DesktopAction::None => {}
                desktop::DesktopAction::Redraw => {
                    did_work = true;
                    desk.render_top_stereo(top_left_fb, top_right_opt.as_deref_mut());
                    desk.render_bottom(bot_fb);
                }
                desktop::DesktopAction::RedrawOverlay => {
                    did_work = true;
                    desk.render_overlay_panel(bot_fb);
                }
                desktop::DesktopAction::LaunchStarfighter3d => {
                    did_work = true;
                    in_game = true;
                    star_game.reset();
                    star_game.render_top_stereo(
                        top_left_fb,
                        top_right_opt.as_deref_mut(),
                        desk.slider_3d,
                    );
                    star_game.render_bottom(bot_fb);
                }
                desktop::DesktopAction::BackToBootMenu => {
                    did_work = true;
                    in_desktop = false;
                    menu.render_top_screen(top_left_fb);
                    menu.render_bottom_screen(bot_fb);
                }
                desktop::DesktopAction::Chainload(selection) => {
                    return selection;
                }
            }
        }

        // 無輸入事件時於 ARM9 I-Cache 內執行輕量退避延遲，避免 134MHz 滿載轟炸 AHB/APB 周邊匯流排
        if !did_work && keys.0 == 0 && !touch_tracker.is_pen_down() {
            for _ in 0..4096u32 {
                core::hint::spin_loop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn firm_header_is_512_bytes() {
        assert_eq!(size_of::<FirmSectionHeader>(), 0x30);
        assert_eq!(size_of::<FirmHeader>(), FirmHeader::HEADER_SIZE);
    }

    #[test]
    fn pad_keys_active_low_conversion() {
        assert_eq!(PadKeys::from_raw_reg(0xFFFF).0, 0);
        let raw = !(PadKeys::L | PadKeys::DPAD_DOWN | PadKeys::SELECT);
        let keys = PadKeys::from_raw_reg(raw);
        assert!(keys.is_overlay_combo());
    }

    #[test]
    fn rotated_framebuffer_offset_check() {
        assert_eq!(ScreenKind::Top.pixel_offset(0, 0), Some(239 * 3));
        assert_eq!(ScreenKind::Top.pixel_offset(0, 239), Some(0));
        assert_eq!(ScreenKind::Bottom.pixel_offset(320, 0), None);
    }

    #[test]
    fn boot_menu_navigation_and_mcu_power_protocol() {
        let mut menu = boot_menu::BareMetalBootMenu::new();
        // 按下 Down 兩次選到 Brewtendo eShop 模式，再放開、按下 A
        assert_eq!(
            menu.handle_input(PadKeys(PadKeys::DPAD_DOWN)),
            boot_menu::MenuEvent::CursorMoved(1)
        );
        assert_eq!(menu.handle_input(PadKeys(0)), boot_menu::MenuEvent::None);
        assert_eq!(
            menu.handle_input(PadKeys(PadKeys::DPAD_DOWN)),
            boot_menu::MenuEvent::CursorMoved(2)
        );
        assert_eq!(
            menu.handle_input(PadKeys(PadKeys::A)),
            boot_menu::MenuEvent::ChainloadHorizon(boot_menu::BootSelection::BootForceBrewtendo)
        );

        // 驗證 I2C MCU 關機封包序列 (0x4A -> 0x20 -> 0x01)
        struct MockBus {
            log: [(u8, u8); 4],
            len: usize,
        }
        impl i2c_mcu::I2cBus for MockBus {
            fn wait_busy(&mut self) {}
            fn write_byte(&mut self, data: u8, cnt_flags: u8) -> bool {
                self.log[self.len] = (data, cnt_flags);
                self.len += 1;
                true
            }
        }
        let mut mock = MockBus {
            log: [(0, 0); 4],
            len: 0,
        };
        assert!(i2c_mcu::trigger_mcu_power(&mut mock, McuPowerCommand::PowerOff));
        assert_eq!(mock.len, 3);
        assert_eq!(mock.log[0].0, 0x4A);
        assert_eq!(mock.log[1].0, 0x20);
        assert_eq!(mock.log[2].0, 0x01);
    }
}
