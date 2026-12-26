//! `sdmmc`: 3DS ARM9 裸機 SD/MMC 控制器驅動 (`0x1000_6000`, `#![no_std]`)
//!
//! 實作 Nintendo 3DS ARM9 內部 TMIO/SDIO 控制器的硬體初始化與 512-byte 磁區讀寫：
//! - 支援 SDSC / SDHC / SDXC (自動判斷 CCS 高容量區塊定址)
//! - 支援卡槽插拔偵測 (`SDSTATUS0`) 與 4-bit SD 匯流排時脈設定
//! - 提供統一 [`BlockDevice`] trait 供 [`crate::fatfs::Fat32Volume`] 與測試模擬碟片共用

use core::ptr::{read_volatile, write_volatile};

/// 3DS ARM9 SDMMC1 控制器基底位址 (Port 0 = 外部 SD 卡槽, Port 1 = 內部 eMMC)
pub const SDMMC_BASE: u32 = 0x1000_6000;

pub mod regs {
    use super::SDMMC_BASE;

    pub const SDCMD: u32 = SDMMC_BASE + 0x00;
    pub const SDPORTSEL: u32 = SDMMC_BASE + 0x02;
    pub const SDCMDARG0: u32 = SDMMC_BASE + 0x04;
    pub const SDCMDARG1: u32 = SDMMC_BASE + 0x06;
    pub const SDSTOP: u32 = SDMMC_BASE + 0x08;
    pub const SDBLKCOUNT: u32 = SDMMC_BASE + 0x0A;
    pub const SDRESP0: u32 = SDMMC_BASE + 0x0C;
    pub const SDRESP1: u32 = SDMMC_BASE + 0x0E;
    pub const SDRESP2: u32 = SDMMC_BASE + 0x10;
    pub const SDRESP3: u32 = SDMMC_BASE + 0x12;
    pub const SDRESP4: u32 = SDMMC_BASE + 0x14;
    pub const SDRESP5: u32 = SDMMC_BASE + 0x16;
    pub const SDRESP6: u32 = SDMMC_BASE + 0x18;
    pub const SDRESP7: u32 = SDMMC_BASE + 0x1A;
    pub const SDSTATUS0: u32 = SDMMC_BASE + 0x1C;
    pub const SDSTATUS1: u32 = SDMMC_BASE + 0x1E;
    pub const SDIRMASK0: u32 = SDMMC_BASE + 0x20;
    pub const SDIRMASK1: u32 = SDMMC_BASE + 0x22;
    pub const SDCLKCTL: u32 = SDMMC_BASE + 0x24;
    pub const SDBLKLEN: u32 = SDMMC_BASE + 0x26;
    pub const SDOPT: u32 = SDMMC_BASE + 0x28;
    pub const SDFIFO: u32 = SDMMC_BASE + 0x30;
    pub const DATACTL: u32 = SDMMC_BASE + 0xD8;
    pub const SDRESET: u32 = SDMMC_BASE + 0xE0;
    pub const SDPROTECTED: u32 = SDMMC_BASE + 0xF6;
    pub const DATACTL32: u32 = SDMMC_BASE + 0x100;
    pub const SDBLKLEN32: u32 = SDMMC_BASE + 0x104;
    pub const SDBLKCOUNT32: u32 = SDMMC_BASE + 0x108;
    pub const SDFIFO32: u32 = SDMMC_BASE + 0x10C;
    pub const CLK_AND_WAIT_CTL: u32 = SDMMC_BASE + 0x138;
    pub const RESET_SDIO: u32 = SDMMC_BASE + 0x1E0;
}

/// SDSTATUS0 / SDSTATUS1 狀態旗標
pub mod status {
    pub const CMDRESPEND: u16 = 1 << 0;
    pub const DATAEND: u16 = 1 << 2;
    pub const CARD_INSERTED: u16 = 1 << 5;
    pub const CMD_BUSY: u16 = 1 << 14;
    pub const RX_READY32: u16 = 1 << 8;
    pub const TX_REQ32: u16 = 1 << 9;
    pub const TIMEOUT_ERR: u16 = 1 << 6;
    pub const CRC_ERR: u16 = 1 << 1;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdError {
    NoCard,
    Timeout,
    CrcError,
    UnsupportedCard,
    IoError,
}

/// 512-byte 磁區裝置抽象層（實機使用 [`Arm9Sdmmc`]，測試可使用記憶體磁碟映像）
pub trait BlockDevice {
    fn read_sector(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), SdError>;
    fn write_sector(&mut self, lba: u32, buf: &[u8; 512]) -> Result<(), SdError>;

    /// 批次連續讀取多個 512-byte 磁區直接寫入目標緩衝區（實機覆寫為 `CMD18` 多磁區高速傳輸）
    fn read_sectors(&mut self, start_lba: u32, out_bytes: &mut [u8]) -> Result<(), SdError> {
        for (idx, chunk) in out_bytes.chunks_exact_mut(512).enumerate() {
            let sector_buf = unsafe { &mut *(chunk.as_mut_ptr() as *mut [u8; 512]) };
            self.read_sector(start_lba + idx as u32, sector_buf)?;
        }
        Ok(())
    }
}

/// 3DS ARM9 實體 SD 卡槽控制器狀態
#[derive(Clone, Copy, Debug)]
pub struct Arm9Sdmmc {
    pub rca: u16,
    pub is_sdhc: bool,
    pub initialized: bool,
}

impl Default for Arm9Sdmmc {
    fn default() -> Self {
        Self::new()
    }
}

impl Arm9Sdmmc {
    pub const fn new() -> Self {
        Self {
            rca: 0,
            is_sdhc: false,
            initialized: false,
        }
    }

    #[inline]
    unsafe fn r16(addr: u32) -> u16 {
        read_volatile(addr as *const u16)
    }

    #[inline]
    unsafe fn w16(addr: u32, val: u16) {
        write_volatile(addr as *mut u16, val);
    }

    #[inline]
    unsafe fn r32(addr: u32) -> u32 {
        read_volatile(addr as *const u32)
    }

    #[inline]
    unsafe fn w32(addr: u32, val: u32) {
        write_volatile(addr as *mut u32, val);
    }

    /// 檢查 SD 卡槽是否有插入卡片
    pub fn is_card_inserted(&self) -> bool {
        unsafe { (Self::r16(regs::SDSTATUS0) & status::CARD_INSERTED) != 0 }
    }

    /// 檢查 SD 卡寫入保護開關是否開啟
    pub fn is_write_protected(&self) -> bool {
        unsafe { (Self::r16(regs::SDPROTECTED) & 1) == 0 }
    }

    unsafe fn set_clock(&self, clk_div: u16) {
        Self::w16(regs::SDCLKCTL, clk_div | 0x0100);
        for _ in 0..0x1000 {
            core::hint::spin_loop();
        }
    }

    unsafe fn send_cmd(&self, cmd: u16, arg: u32) -> Result<[u32; 4], SdError> {
        Self::w16(regs::SDSTATUS0, 0);
        Self::w16(regs::SDSTATUS1, 0);
        Self::w16(regs::SDCMDARG0, (arg & 0xFFFF) as u16);
        Self::w16(regs::SDCMDARG1, (arg >> 16) as u16);
        Self::w16(regs::SDCMD, cmd);

        let mut spins = 0u32;
        loop {
            let s0 = Self::r16(regs::SDSTATUS0);
            let s1 = Self::r16(regs::SDSTATUS1);
            if (s1 & status::TIMEOUT_ERR) != 0 {
                return Err(SdError::Timeout);
            }
            if (s1 & status::CRC_ERR) != 0 {
                return Err(SdError::CrcError);
            }
            if (s0 & status::CMDRESPEND) != 0 {
                break;
            }
            spins += 1;
            if spins > 2_000_000 {
                return Err(SdError::Timeout);
            }
            core::hint::spin_loop();
        }

        let r0 = (Self::r16(regs::SDRESP0) as u32) | ((Self::r16(regs::SDRESP1) as u32) << 16);
        let r1 = (Self::r16(regs::SDRESP2) as u32) | ((Self::r16(regs::SDRESP3) as u32) << 16);
        let r2 = (Self::r16(regs::SDRESP4) as u32) | ((Self::r16(regs::SDRESP5) as u32) << 16);
        let r3 = (Self::r16(regs::SDRESP6) as u32) | ((Self::r16(regs::SDRESP7) as u32) << 16);
        Ok([r0, r1, r2, r3])
    }

    /// 初始化 3DS SD 卡槽 (CMD0 -> CMD8 -> ACMD41 -> CMD2 -> CMD3 -> CMD7 -> CMD16 -> ACMD6)
    pub fn init(&mut self) -> Result<(), SdError> {
        unsafe {
            // 軟重置 SDMMC 控制器並選擇 Port 0 (外部 SD 卡)
            Self::w16(regs::SDRESET, 0x0000);
            Self::w16(regs::SDRESET, 0x0001);
            Self::w16(regs::SDPORTSEL, 0x0000);
            Self::w16(regs::SDIRMASK0, 0xFFFF);
            Self::w16(regs::SDIRMASK1, 0xFFFF);
            Self::w16(regs::DATACTL32, 0x0002); // 啟用 32-bit FIFO
            Self::w16(regs::SDBLKLEN32, 512);
            Self::w16(regs::SDBLKCOUNT32, 1);
            Self::w16(regs::SDOPT, 0x40EE);

            if !self.is_card_inserted() {
                return Err(SdError::NoCard);
            }

            // 初始慢速時脈 (~400 kHz)
            self.set_clock(0x0080);

            // CMD0: GO_IDLE_STATE
            let _ = self.send_cmd(0x0000, 0);

            // CMD8: SEND_IF_COND (檢查 SD v2.0 3.3V 支援)
            let v2 = self.send_cmd(0x0408, 0x0000_01AA).is_ok();

            // ACMD41: SD_SEND_OP_COND
            let mut ocr = 0u32;
            for _ in 0..500 {
                let _ = self.send_cmd(0x0037, 0); // CMD55
                let acmd_arg = if v2 { 0x40FF_8000 } else { 0x00FF_8000 };
                if let Ok(resp) = self.send_cmd(0x0429, acmd_arg) {
                    ocr = resp[0];
                    if (ocr & 0x8000_0000) != 0 {
                        break;
                    }
                }
            }
            if (ocr & 0x8000_0000) == 0 {
                return Err(SdError::UnsupportedCard);
            }
            self.is_sdhc = (ocr & 0x4000_0000) != 0;

            // CMD2: ALL_SEND_CID & CMD3: SEND_RELATIVE_ADDR
            let _ = self.send_cmd(0x0602, 0)?;
            let r3 = self.send_cmd(0x0403, 0)?;
            self.rca = (r3[0] >> 16) as u16;

            // 切換高速時脈 (16.7 MHz)
            self.set_clock(0x0000);

            // CMD7: SELECT_CARD
            let _ = self.send_cmd(0x0407, (self.rca as u32) << 16)?;

            // CMD16: SET_BLOCKLEN = 512
            let _ = self.send_cmd(0x0410, 512)?;

            // ACMD6: SET_BUS_WIDTH = 4-bit
            let _ = self.send_cmd(0x0037, (self.rca as u32) << 16)?;
            let _ = self.send_cmd(0x0406, 2)?;
            Self::w16(regs::SDOPT, 0x00EE);

            self.initialized = true;
            Ok(())
        }
    }
}

impl BlockDevice for Arm9Sdmmc {
    fn read_sector(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), SdError> {
        if !self.initialized {
            self.init()?;
        }
        let addr = if self.is_sdhc { lba } else { lba.saturating_mul(512) };
        unsafe {
            Self::w16(regs::SDBLKCOUNT, 1);
            Self::w16(regs::SDBLKLEN, 512);
            Self::w16(regs::SDBLKLEN32, 512);
            Self::w16(regs::SDBLKCOUNT32, 1);
            Self::w16(regs::DATACTL32, 0x0002);

            // CMD17: READ_SINGLE_BLOCK (with data transfer bit 0x1800)
            self.send_cmd(0x1C11, addr)?;

            let mut spins = 0u32;
            while (Self::r16(regs::DATACTL32) & status::RX_READY32) == 0 {
                spins += 1;
                if spins > 2_000_000 {
                    return Err(SdError::Timeout);
                }
                core::hint::spin_loop();
            }

            for chunk in buf.chunks_exact_mut(4) {
                let word = Self::r32(regs::SDFIFO32);
                chunk.copy_from_slice(&word.to_le_bytes());
            }

            // 等待 DATAEND
            while (Self::r16(regs::SDSTATUS0) & status::DATAEND) == 0 {
                core::hint::spin_loop();
            }
            Self::w16(regs::SDSTATUS0, 0);
            Ok(())
        }
    }

    fn read_sectors(&mut self, start_lba: u32, out_bytes: &mut [u8]) -> Result<(), SdError> {
        let total_blocks = out_bytes.len() >> 9;
        if total_blocks == 0 {
            return Ok(());
        }
        if total_blocks == 1 {
            let single = unsafe { &mut *(out_bytes.as_mut_ptr() as *mut [u8; 512]) };
            return self.read_sector(start_lba, single);
        }
        if !self.initialized {
            self.init()?;
        }

        let mut done_blocks = 0usize;
        while done_blocks < total_blocks {
            let batch = (total_blocks - done_blocks).min(0xFFFF);
            let lba = start_lba + done_blocks as u32;
            let addr = if self.is_sdhc {
                lba
            } else {
                lba.saturating_mul(512)
            };

            unsafe {
                // 啟用 TMIO 自動 CMD12 停止計數與 CMD18 多區塊高速連續傳輸
                Self::w16(regs::SDSTOP, 0x0100);
                Self::w16(regs::SDBLKCOUNT, batch as u16);
                Self::w16(regs::SDBLKLEN, 512);
                Self::w16(regs::SDBLKLEN32, 512);
                Self::w16(regs::SDBLKCOUNT32, batch as u16);
                Self::w16(regs::DATACTL32, 0x0002);

                // CMD18: READ_MULTIPLE_BLOCK (0x2000 multi-block | 0x1C00 data read + R1)
                self.send_cmd(0x3C12, addr)?;

                for blk in 0..batch {
                    let mut spins = 0u32;
                    while (Self::r16(regs::DATACTL32) & status::RX_READY32) == 0 {
                        spins += 1;
                        if spins > 2_000_000 {
                            Self::w16(regs::SDSTOP, 0x0001);
                            return Err(SdError::Timeout);
                        }
                        core::hint::spin_loop();
                    }
                    let blk_off = (done_blocks + blk) * 512;
                    let dst_blk = &mut out_bytes[blk_off..blk_off + 512];
                    for chunk in dst_blk.chunks_exact_mut(4) {
                        let word = Self::r32(regs::SDFIFO32);
                        chunk.copy_from_slice(&word.to_le_bytes());
                    }
                }

                let mut end_spins = 0u32;
                while (Self::r16(regs::SDSTATUS0) & status::DATAEND) == 0 {
                    end_spins += 1;
                    if end_spins > 2_000_000 {
                        break;
                    }
                    core::hint::spin_loop();
                }
                Self::w16(regs::SDSTATUS0, 0);
                Self::w16(regs::SDSTOP, 0x0000);
            }
            done_blocks += batch;
        }
        Ok(())
    }

    fn write_sector(&mut self, lba: u32, buf: &[u8; 512]) -> Result<(), SdError> {
        if !self.initialized {
            self.init()?;
        }
        if self.is_write_protected() {
            return Err(SdError::IoError);
        }
        let addr = if self.is_sdhc { lba } else { lba.saturating_mul(512) };
        unsafe {
            Self::w16(regs::SDBLKCOUNT, 1);
            Self::w16(regs::SDBLKLEN, 512);
            Self::w16(regs::SDBLKLEN32, 512);
            Self::w16(regs::SDBLKCOUNT32, 1);
            Self::w16(regs::DATACTL32, 0x0002);

            // CMD24: WRITE_BLOCK
            self.send_cmd(0x1818, addr)?;

            let mut spins = 0u32;
            while (Self::r16(regs::DATACTL32) & status::TX_REQ32) == 0 {
                spins += 1;
                if spins > 2_000_000 {
                    return Err(SdError::Timeout);
                }
                core::hint::spin_loop();
            }

            for chunk in buf.chunks_exact(4) {
                let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                Self::w32(regs::SDFIFO32, word);
            }

            while (Self::r16(regs::SDSTATUS0) & status::DATAEND) == 0 {
                core::hint::spin_loop();
            }
            Self::w16(regs::SDSTATUS0, 0);
            Ok(())
        }
    }
}
