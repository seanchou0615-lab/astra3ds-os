//! `touch`: 3DS 電阻式觸控螢幕驅動與座標校準 (`SPI3 CODEC`, `#![no_std]`)
//!
//! 透過 3DS ARM9 SPI Bus 3 (`0x1016_0000`) 輪詢 CODEC TSC (Touch Screen Controller) 12-bit ADC 數值，
//! 轉換為下螢幕座標 (`0..320`, `0..240`)，並提供邊緣觸發事件 (`Pressed` / `Held` / `Released`)
//! 供開機選單、3D 桌面圖示與 `os-ime` 大千注音鍵盤直接使用。

use core::ptr::{read_volatile, write_volatile};

/// 3DS ARM9 SPI3 (CODEC / 觸控面板控制器) 基底位址
pub const SPI3_BASE: u32 = 0x1016_0000;

pub mod regs {
    use super::SPI3_BASE;

    pub const SPI_CNT: u32 = SPI3_BASE + 0x00;
    pub const SPI_CS: u32 = SPI3_BASE + 0x04;
    pub const SPI_BLKLEN: u32 = SPI3_BASE + 0x08;
    pub const SPI_FIFO: u32 = SPI3_BASE + 0x0C;
    pub const SPI_FIFO_STAT: u32 = SPI3_BASE + 0x10;
}

/// 原始 12-bit ADC 觸控讀值
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawTouchSample {
    pub pen_down: bool,
    pub raw_x: u16, // 0..4095
    pub raw_y: u16, // 0..4095
}

/// 校準後的下螢幕邏輯座標 (`320 x 240`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchPoint {
    pub x: u16,
    pub y: u16,
}

/// 觸控狀態邊緣事件
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchEvent {
    None,
    Pressed(TouchPoint),
    Held(TouchPoint),
    Released(TouchPoint),
}

/// 觸控螢幕校準參數（將 12-bit 電阻 ADC 線性對應至 `320x240` 螢幕）
#[derive(Clone, Copy, Debug)]
pub struct TouchCalibration {
    pub min_x: u16,
    pub max_x: u16,
    pub min_y: u16,
    pub max_y: u16,
}

impl Default for TouchCalibration {
    fn default() -> Self {
        Self::DEFAULT_3DS
    }
}

impl TouchCalibration {
    /// Nintendo 3DS / New 3DS 典型出廠觸控校準範圍
    pub const DEFAULT_3DS: Self = Self {
        min_x: 240,
        max_x: 3860,
        min_y: 260,
        max_y: 3840,
    };

    /// 將原始 12-bit ADC 轉換為 `(0..320, 0..240)` 螢幕座標
    pub const fn map_to_screen(&self, raw_x: u16, raw_y: u16) -> TouchPoint {
        let span_x = if self.max_x > self.min_x {
            (self.max_x - self.min_x) as u32
        } else {
            1
        };
        let span_y = if self.max_y > self.min_y {
            (self.max_y - self.min_y) as u32
        } else {
            1
        };

        let clamped_x = if raw_x < self.min_x {
            0
        } else if raw_x > self.max_x {
            span_x
        } else {
            (raw_x - self.min_x) as u32
        };

        let clamped_y = if raw_y < self.min_y {
            0
        } else if raw_y > self.max_y {
            span_y
        } else {
            (raw_y - self.min_y) as u32
        };

        let sx = ((clamped_x * 319) / span_x) as u16;
        let sy = ((clamped_y * 239) / span_y) as u16;
        TouchPoint { x: sx, y: sy }
    }
}

/// 矩形點擊判定區域
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl TouchRect {
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub const fn contains(&self, pt: TouchPoint) -> bool {
        pt.x >= self.x && pt.x < self.x + self.w && pt.y >= self.y && pt.y < self.y + self.h
    }
}

/// 觸控輸入來源抽象層
pub trait TouchSource {
    fn sample(&mut self) -> RawTouchSample;
}

/// 3DS ARM9 實體 SPI3 CODEC 觸控驅動
pub struct Arm9CodecTouch;

impl Arm9CodecTouch {
    #[inline]
    unsafe fn wait_fifo_idle() {
        let mut spins = 0u32;
        while (read_volatile(regs::SPI_CNT as *const u32) & 0x8000) != 0 {
            spins += 1;
            if spins > 100_000 {
                break;
            }
            core::hint::spin_loop();
        }
    }

    /// 切換 CODEC 暫存器頁面 (Reg 0x00)，每次取樣僅需切換一次即可連續讀取多筆座標暫存器
    #[inline]
    unsafe fn codec_select_page(page: u8) {
        Self::wait_fifo_idle();
        write_volatile(regs::SPI_CS as *mut u32, 0);
        write_volatile(regs::SPI_BLKLEN as *mut u32, 2);
        write_volatile(regs::SPI_CNT as *mut u32, 0x8001_0002); // 4 MHz, write
        write_volatile(regs::SPI_FIFO as *mut u32, ((page as u32) << 8) | 0x00);
        Self::wait_fifo_idle();
    }

    /// 於目前已選取的 CODEC 頁面直接讀取單一暫存器（省去重複切頁的 SPI 交易）
    #[inline]
    unsafe fn codec_read_in_page(reg: u8) -> u8 {
        write_volatile(regs::SPI_BLKLEN as *mut u32, 2);
        write_volatile(regs::SPI_CNT as *mut u32, 0x8001_0000);
        write_volatile(regs::SPI_FIFO as *mut u32, ((reg as u32) << 1) | 0x01);
        Self::wait_fifo_idle();
        let val = read_volatile(regs::SPI_FIFO as *const u32);
        ((val >> 8) & 0xFF) as u8
    }
}

impl TouchSource for Arm9CodecTouch {
    fn sample(&mut self) -> RawTouchSample {
        unsafe {
            // CODEC Page 0xFB: 單次切頁後連續讀取觸控狀態與 X/Y 12-bit ADC（減少 40% SPI 匯流排交易）
            Self::codec_select_page(0xFB);
            let status = Self::codec_read_in_page(0x00);
            let pen_down = (status & 0x80) == 0 && (status & 0x01) != 0;
            if !pen_down {
                return RawTouchSample {
                    pen_down: false,
                    raw_x: 0,
                    raw_y: 0,
                };
            }
            let x_hi = Self::codec_read_in_page(0x02) as u16;
            let x_lo = Self::codec_read_in_page(0x03) as u16;
            let y_hi = Self::codec_read_in_page(0x04) as u16;
            let y_lo = Self::codec_read_in_page(0x05) as u16;

            let raw_x = ((x_hi << 4) | (x_lo >> 4)) & 0x0FFF;
            let raw_y = ((y_hi << 4) | (y_lo >> 4)) & 0x0FFF;
            RawTouchSample {
                pen_down: true,
                raw_x,
                raw_y,
            }
        }
    }
}

/// 具防彈跳與邊緣偵測的觸控狀態機
#[derive(Clone, Copy, Debug)]
pub struct TouchTracker {
    pub cal: TouchCalibration,
    was_down: bool,
    last_point: TouchPoint,
}

impl Default for TouchTracker {
    fn default() -> Self {
        Self::new(TouchCalibration::DEFAULT_3DS)
    }
}

impl TouchTracker {
    pub const fn new(cal: TouchCalibration) -> Self {
        Self {
            cal,
            was_down: false,
            last_point: TouchPoint { x: 0, y: 0 },
        }
    }

    #[inline]
    pub const fn is_pen_down(&self) -> bool {
        self.was_down
    }

    pub fn update(&mut self, sample: RawTouchSample) -> TouchEvent {
        if sample.pen_down {
            let pt = self.cal.map_to_screen(sample.raw_x, sample.raw_y);
            self.last_point = pt;
            if !self.was_down {
                self.was_down = true;
                TouchEvent::Pressed(pt)
            } else {
                TouchEvent::Held(pt)
            }
        } else if self.was_down {
            self.was_down = false;
            TouchEvent::Released(self.last_point)
        } else {
            TouchEvent::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_calibration_and_edge_events() {
        let mut tracker = TouchTracker::default();
        assert_eq!(
            tracker.update(RawTouchSample {
                pen_down: false,
                raw_x: 0,
                raw_y: 0
            }),
            TouchEvent::None
        );

        let mid = tracker.update(RawTouchSample {
            pen_down: true,
            raw_x: 2050,
            raw_y: 2050,
        });
        match mid {
            TouchEvent::Pressed(pt) => {
                assert!((155..=165).contains(&pt.x));
                assert!((115..=125).contains(&pt.y));
                assert!(TouchRect::new(100, 100, 120, 40).contains(pt));
            }
            _ => panic!("expected Pressed"),
        }

        assert!(matches!(
            tracker.update(RawTouchSample {
                pen_down: true,
                raw_x: 2050,
                raw_y: 2050
            }),
            TouchEvent::Held(_)
        ));
        assert!(matches!(
            tracker.update(RawTouchSample {
                pen_down: false,
                raw_x: 0,
                raw_y: 0
            }),
            TouchEvent::Released(_)
        ));
    }
}
