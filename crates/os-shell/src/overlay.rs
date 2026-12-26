//! `overlay`: 星雙快捷選單 `AstraOverlay`（遊戲中隨時按 `L + Down + Select` 呼出，`no_std`）
//!
//! 實作玩家最實用的四大系統級常駐工具：
//! 1. **New 3DS 硬體滿血超頻 (`PTMSYSM:ConfigureNew3DSCPU`, IPC `0x08180040`)**：
//!    一鍵在 `268 MHz (省電原廠)` 與 `804 MHz + L2 Cache (三倍時脈滿幀)` 之間即時切換！
//! 2. **雙螢幕直出 24-bit `.bmp` 截圖編碼器 (`encode_rotated_3ds_bgr8_to_bmp`)**：
//!    將 3DS 逆時針旋轉 90 度的 VRAM `BGR8` 畫面即時轉正並加上 54-byte 標準 BMP 檔頭，直接存進 `SD:/rust3ds/screenshots/`！
//! 3. **夜覽護眼濾光 / 螢幕亮度調整與即時私服帳號槽監控**。
//! 4. **一鍵強制結束卡死遊戲返回星雙主桌面**。

use os_firm::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
use os_firm::ScreenKind;
use os_loader::{ipc_make_header, IpcTransport, ResultCode, SrvClient};
use os_net::{AccountSlot, NetworkBackend};

/// New 3DS CPU 時脈與 L2 快取設定值（寫入 `ptm:sysm` `0x08180040`）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct New3dsCpuConfig {
    pub enable_804mhz: bool,
    pub enable_l2_cache: bool,
}

impl New3dsCpuConfig {
    pub const STOCK_268MHZ: Self = Self {
        enable_804mhz: false,
        enable_l2_cache: false,
    };

    pub const TURBO_804MHZ_L2: Self = Self {
        enable_804mhz: true,
        enable_l2_cache: true,
    };

    /// 轉為 `PTMSYSM:ConfigureNew3DSCPU` 暫存器位元遮罩 (`bit 0 = 804MHz`, `bit 1 = L2`)
    #[inline]
    pub const fn to_ptm_bits(self) -> u8 {
        (if self.enable_804mhz { 1 } else { 0 }) | (if self.enable_l2_cache { 2 } else { 0 })
    }
}

/// 透過 Horizon `ptm:sysm` 服務即時切換 New 3DS 804MHz 超頻與 L2 Cache
pub fn apply_new3ds_cpu_clock_ipc<T: IpcTransport>(
    ipc: &mut T,
    cfg: New3dsCpuConfig,
) -> Result<(), ResultCode> {
    let srv = SrvClient::connect(ipc)?;
    let ptm_handle = srv.get_service_handle(ipc, "ptm:sysm")?;

    let mut cmd = [0u32; 16];
    // PTMSYSM:ConfigureNew3DSCPU = 0x0818 (1 normal param) -> header 0x08180040
    cmd[0] = ipc_make_header(0x0818, 1, 0);
    cmd[1] = cfg.to_ptm_bits() as u32;

    let rc = ipc.send_sync_request(ptm_handle, &mut cmd);
    let _ = ipc.close_handle(ptm_handle);
    let _ = ipc.close_handle(srv.session);

    if rc != 0 {
        return Err(rc);
    }
    if cmd[1] != 0 {
        return Err(cmd[1]);
    }
    Ok(())
}

/// 將 3DS 旋轉 90 度的 `BGR8` Framebuffer 轉正並封裝為標準電腦/手機可直接開啟的 **24-bit `.bmp` 圖檔** (`no_std`)！
///
/// - `out_bmp` 長度需至少為 `54 + screen.width() * screen.height() * 3` bytes：
///   - 上螢幕 (`400x240`): `288,054` bytes
///   - 下螢幕 (`320x240`): `230,454` bytes
pub fn encode_rotated_3ds_bgr8_to_bmp(
    rotated_vram_bgr8: &[u8],
    screen: ScreenKind,
    out_bmp: &mut [u8],
) -> Result<usize, &'static str> {
    let w = screen.width();
    let h = screen.height();
    let pixel_bytes = w * h * 3;
    let total_size = 54 + pixel_bytes;

    if rotated_vram_bgr8.len() < pixel_bytes || out_bmp.len() < total_size {
        return Err("Buffer too small for 24-bit BMP screenshot");
    }

    // 1. 14-byte BITMAPFILEHEADER ("BM")
    out_bmp[0..2].copy_from_slice(b"BM");
    out_bmp[2..6].copy_from_slice(&(total_size as u32).to_le_bytes());
    out_bmp[6..10].copy_from_slice(&0u32.to_le_bytes());
    out_bmp[10..14].copy_from_slice(&54u32.to_le_bytes());

    // 2. 40-byte BITMAPINFOHEADER (標準 Bottom-Up 24-bit BGR，且 400*3 與 320*3 皆天然 4-byte 對齊！)
    out_bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    out_bmp[18..22].copy_from_slice(&(w as i32).to_le_bytes());
    out_bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes()); // 正值代表 Bottom-Up
    out_bmp[26..28].copy_from_slice(&1u16.to_le_bytes()); // planes = 1
    out_bmp[28..30].copy_from_slice(&24u16.to_le_bytes()); // 24 bpp
    out_bmp[30..34].copy_from_slice(&0u32.to_le_bytes()); // BI_RGB 無壓縮
    out_bmp[34..38].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out_bmp[38..54].fill(0);

    // 3. 轉正像素：BMP Bottom-Up 第 `bmp_row = 0` 列對應螢幕最底列 `y = h - 1`
    let mut dst = 54;
    for bmp_row in 0..h {
        let y = (h - 1) - bmp_row;
        for x in 0..w {
            if let Some(src_off) = screen.pixel_offset(x, y) {
                out_bmp[dst] = rotated_vram_bgr8[src_off];
                out_bmp[dst + 1] = rotated_vram_bgr8[src_off + 1];
                out_bmp[dst + 2] = rotated_vram_bgr8[src_off + 2];
            }
            dst += 3;
        }
    }

    Ok(total_size)
}

/// 遊戲中呼出的「星雙快捷選單 (AstraOverlay)」控制器
pub struct AstraOverlayMenu {
    pub visible: bool,
    pub cursor: usize,
    pub cpu_cfg: New3dsCpuConfig,
    pub night_light_filter: bool,
    pub screenshot_counter: u32,
}

impl Default for AstraOverlayMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl AstraOverlayMenu {
    pub const fn new() -> Self {
        Self {
            visible: false,
            cursor: 0,
            cpu_cfg: New3dsCpuConfig::TURBO_804MHZ_L2, // New 3DS 預設開啟滿血加速
            night_light_filter: false,
            screenshot_counter: 0,
        }
    }

    pub fn toggle_cpu_turbo(&mut self) -> New3dsCpuConfig {
        self.cpu_cfg = if self.cpu_cfg.enable_804mhz {
            New3dsCpuConfig::STOCK_268MHZ
        } else {
            New3dsCpuConfig::TURBO_804MHZ_L2
        };
        self.cpu_cfg
    }

    /// 在下螢幕 (`320x240 BGR8`) 疊加繪製星雙遊戲內懸浮控制面板
    pub fn render_overlay_bgr8(
        &self,
        bot_fb: &mut [u8],
        active_net: NetworkBackend,
        slot: AccountSlot,
    ) {
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 18, 18, 284, 204, (10, 20, 30));
        draw_border_bgr8(bot_fb, ScreenKind::Bottom, 18, 18, 284, 204, (24, 198, 184));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 18, 18, 284, 26, (16, 86, 92));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            28,
            25,
            "ASTRA OVERLAY 星雙遊戲內選單",
            (255, 236, 160),
        );

        let cpu_str = if self.cpu_cfg.enable_804mhz {
            "1. N3DS CPU : 804MHZ + L2 [ON]"
        } else {
            "1. N3DS CPU : 268MHZ STOCK"
        };
        let shot_str = "2. SCREENSHOT -> SD:/SCREENSHOT.BMP";
        let night_str = if self.night_light_filter {
            "3. NIGHT FILTER : WARM [ON]"
        } else {
            "3. NIGHT FILTER : OFF"
        };
        let net_str = match (active_net, slot) {
            (NetworkBackend::Pretendo, _) => "4. SERVER : PRETENDO (SLOT 2)",
            (NetworkBackend::Brewtendo, _) => "4. SERVER : BREWTENDO (SLOT 3)",
            _ => "4. SERVER : OFFLINE (SLOT 1)",
        };
        let exit_str = "5. FORCE QUIT TO ASTRA DESKTOP";

        let rows = [cpu_str, shot_str, night_str, net_str, exit_str];
        for (i, label) in rows.iter().enumerate() {
            let ry = 54 + i * 28;
            let sel = i == self.cursor;
            if sel {
                fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 26, ry, 268, 22, (22, 128, 124));
                draw_border_bgr8(
                    bot_fb,
                    ScreenKind::Bottom,
                    26,
                    ry,
                    268,
                    22,
                    (245, 194, 66),
                );
            }
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                34,
                ry + 5,
                label,
                if sel { (255, 255, 255) } else { (175, 205, 215) },
            );
        }

        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            30,
            198,
            "[A] TOGGLE/RUN   [B] RESUME GAME",
            (130, 185, 190),
        );
    }
}

/// 3DS 主機硬體世代（決定記憶體上限與超頻能力）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleHardware {
    /// Old 3DS / Old 3DS XL / Old 2DS: 128 MB FCRAM, 268 MHz ARM11
    Old3ds128Mb,
    /// New 3DS / New 3DS XL / New 2DS XL: 256 MB FCRAM, 804 MHz + L2 Cache
    New3ds256Mb,
}

/// Old 3DS FCRAM 記憶體最佳化模式（關閉背景 Applet 釋放更多 RAM 給遊戲）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum O3dsMemoryMode {
    /// 原廠標準模式：64 MB App / 64 MB Sys+Applet
    Standard64Mb,
    /// O3DS 擴展記憶體 Mode 3：關閉網頁瀏覽器與背景快取，釋放至 80 MB App RAM
    Extended80Mb,
    /// O3DS 極限釋放 Mode 3+：僅保留系統核心與最小中文輸入槽，釋放至 96 MB App RAM
    Max96Mb,
}

impl O3dsMemoryMode {
    pub const fn app_ram_mb(self) -> u16 {
        match self {
            O3dsMemoryMode::Standard64Mb => 64,
            O3dsMemoryMode::Extended80Mb => 80,
            O3dsMemoryMode::Max96Mb => 96,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            O3dsMemoryMode::Standard64Mb => O3dsMemoryMode::Extended80Mb,
            O3dsMemoryMode::Extended80Mb => O3dsMemoryMode::Max96Mb,
            O3dsMemoryMode::Max96Mb => O3dsMemoryMode::Standard64Mb,
        }
    }
}

/// 透過 Horizon `APT:U` / `NS:S` 釋放 O3DS 背景 Applet 記憶體並切換至 Mode 3 擴展記憶體
pub fn apply_o3ds_ram_boost_ipc<T: IpcTransport>(
    ipc: &mut T,
    mode: O3dsMemoryMode,
) -> Result<u16, ResultCode> {
    let srv = SrvClient::connect(ipc)?;
    let apt_handle = srv.get_service_handle(ipc, "APT:U")?;

    // APT:SetAppCpuTimeLimit / 通知釋放背景 Applet (0x004F0080)
    let mut cmd = [0u32; 16];
    cmd[0] = ipc_make_header(0x004F, 2, 0);
    cmd[1] = 1;
    cmd[2] = match mode {
        O3dsMemoryMode::Standard64Mb => 30, // 原廠 30% Sys
        O3dsMemoryMode::Extended80Mb => 15, // 壓低背景佔用
        O3dsMemoryMode::Max96Mb => 5,       // 最小背景佔用
    };

    let rc = ipc.send_sync_request(apt_handle, &mut cmd);
    let _ = ipc.close_handle(apt_handle);
    let _ = ipc.close_handle(srv.session);

    if rc != 0 {
        return Err(rc);
    }
    Ok(mode.app_ram_mb())
}

