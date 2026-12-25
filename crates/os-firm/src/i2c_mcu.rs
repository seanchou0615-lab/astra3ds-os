//! 3DS ARM9 I2C Bus 2 (`0x10144000`) 電源管理 MCU (`0x4A`) 裸機驅動
//!
//! 用途：
//! - 實作 `McuPowerCommand::PowerOff` 與 `McuPowerCommand::RebootSystem`（寫入 MCU 暫存器 `0x20`）
//! - 讀取電源鍵/蓋子狀態或調整背光亮度

use crate::McuPowerCommand;

/// I2C Bus 2 暫存器偏移量 (`0x10144000`)
pub mod regs {
    use crate::mmio;

    pub const I2C2_DATA: u32 = mmio::I2C2_BASE + 0x00;
    pub const I2C2_CNT: u32 = mmio::I2C2_BASE + 0x01;

    pub const CNT_STOP: u8 = 1 << 0;
    pub const CNT_START: u8 = 1 << 1;
    pub const CNT_ACK: u8 = 1 << 4;
    pub const CNT_DIR_READ: u8 = 1 << 5;
    pub const CNT_ENABLE: u8 = 1 << 7;
}

/// 3DS 電源與硬體管理微控制器 (MCU) 於 I2C Bus 2 上的 8-bit 寫入位址
pub const I2C_DEV_MCU_ADDR: u8 = 0x4A;
/// MCU 電源控制暫存器（bit 0 = 關機, bit 2 = 重新開機）
pub const MCU_REG_POWER: u8 = 0x20;

/// 抽象化 I2C 匯流排傳輸介面，方便實機 ARM9 MMIO 與電腦端單元測試共用同一套協定狀態機
pub trait I2cBus {
    fn wait_busy(&mut self);
    fn write_byte(&mut self, data: u8, cnt_flags: u8) -> bool;
}

/// 向 MCU 指定暫存器寫入 1 byte 指令
pub fn mcu_write_register<B: I2cBus>(bus: &mut B, reg: u8, value: u8) -> bool {
    bus.wait_busy();
    // 1. 送出 START + MCU 裝置寫入位址 (0x4A)
    if !bus.write_byte(I2C_DEV_MCU_ADDR, regs::CNT_ENABLE | regs::CNT_START) {
        return false;
    }
    // 2. 送出目標暫存器編號 (例如 0x20)
    if !bus.write_byte(reg, regs::CNT_ENABLE) {
        return false;
    }
    // 3. 送出資料值 + STOP 結束傳輸
    bus.write_byte(value, regs::CNT_ENABLE | regs::CNT_STOP)
}

/// 觸發實機安全關機或重開機
pub fn trigger_mcu_power<B: I2cBus>(bus: &mut B, cmd: McuPowerCommand) -> bool {
    mcu_write_register(bus, MCU_REG_POWER, cmd as u8)
}

/// 實機 ARM9 硬體暫存器實作 (`0x10144000`)
pub struct Arm9HwI2c2;

impl I2cBus for Arm9HwI2c2 {
    #[inline]
    fn wait_busy(&mut self) {
        #[cfg(target_arch = "arm")]
        unsafe {
            let cnt_ptr = regs::I2C2_CNT as *const u8;
            while (core::ptr::read_volatile(cnt_ptr) & regs::CNT_ENABLE) != 0 {}
        }
    }

    #[inline]
    fn write_byte(&mut self, data: u8, cnt_flags: u8) -> bool {
        #[cfg(target_arch = "arm")]
        unsafe {
            let data_ptr = regs::I2C2_DATA as *mut u8;
            let cnt_ptr = regs::I2C2_CNT as *mut u8;
            core::ptr::write_volatile(data_ptr, data);
            core::ptr::write_volatile(cnt_ptr, cnt_flags);
            self.wait_busy();
            (core::ptr::read_volatile(cnt_ptr) & regs::CNT_ACK) != 0
        }
        #[cfg(not(target_arch = "arm"))]
        {
            let _ = (data, cnt_flags);
            true
        }
    }
}
