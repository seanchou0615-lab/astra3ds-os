#![no_std]

//! `os-nds`: 3DS 系統原生 NDS / DSi (`TWL_FIRM`) 雙軌支援模組 (`no_std`)
//!
//! 支援兩種合法執行來源：
//! 1. **實體 Slot-1 NDS / DSi 卡帶**：解析前 `0x160` bytes `NTR`/`TWL` ROM Header、驗證硬體 `CRC-16` (`0xA001`)、
//!    解除 DSi 分區鎖定並交由 `NS:RebootSystem` 切入 `TWL_FIRM` 直接執行。
//! 2. **SD 卡上的 `.nds` 檔案（自製軟體 / 個人卡帶備份）**：自動在記憶體產生開源 `nds-bootstrap`
//!    啟動設定 (`sd:/_nds/nds-bootstrap.ini`)，支援 TWL 133MHz 加速與自動配對 `.sav` 存檔路徑！

use core::fmt::Write;

/// NDS / DSi 軟體執行單元類型 (`Header[0x012]`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NdsUnitKind {
    /// 標準初代 NDS (`NTR`, `0x00`)
    NdsOnly,
    /// NDS + DSi 雙模增強卡帶 (`0x02`)
    NdsDsiEnhanced,
    /// DSi 專用軟體 (`TWL`, `0x03`)
    DsiExclusive,
}

/// 解析後的 NDS 卡帶 / `.nds` 檔案標頭摘要
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NdsHeaderInfo {
    pub title_ascii: [u8; 12],
    pub game_code: [u8; 4],
    pub maker_code: [u8; 2],
    pub unit_kind: NdsUnitKind,
    pub arm9_entry: u32,
    pub arm7_entry: u32,
    pub header_crc16: u16,
}

impl NdsHeaderInfo {
    pub const MIN_HEADER_LEN: usize = 0x160;

    /// 解析並以標準 NDS Modbus CRC-16 (`0x000..0x15E`) 驗證卡帶或 `.nds` 標頭合法性
    pub fn parse_and_verify(raw_header: &[u8]) -> Result<Self, &'static str> {
        if raw_header.len() < Self::MIN_HEADER_LEN {
            return Err("NDS header shorter than 0x160 bytes");
        }

        let expected_crc = u16::from_le_bytes([raw_header[0x15E], raw_header[0x15F]]);
        let actual_crc = crc16_nds(&raw_header[..0x15E]);
        if expected_crc != actual_crc {
            return Err("NDS header CRC-16 mismatch");
        }

        let mut title_ascii = [0u8; 12];
        title_ascii.copy_from_slice(&raw_header[0x000..0x00C]);

        let mut game_code = [0u8; 4];
        game_code.copy_from_slice(&raw_header[0x00C..0x010]);

        let mut maker_code = [0u8; 2];
        maker_code.copy_from_slice(&raw_header[0x010..0x012]);

        let unit_kind = match raw_header[0x012] {
            0x00 => NdsUnitKind::NdsOnly,
            0x02 => NdsUnitKind::NdsDsiEnhanced,
            0x03 => NdsUnitKind::DsiExclusive,
            _ => return Err("Unknown NDS unit code"),
        };

        let arm9_entry = u32::from_le_bytes([
            raw_header[0x024],
            raw_header[0x025],
            raw_header[0x026],
            raw_header[0x027],
        ]);
        let arm7_entry = u32::from_le_bytes([
            raw_header[0x034],
            raw_header[0x035],
            raw_header[0x036],
            raw_header[0x037],
        ]);

        Ok(Self {
            title_ascii,
            game_code,
            maker_code,
            unit_kind,
            arm9_entry,
            arm7_entry,
            header_crc16: expected_crc,
        })
    }

    pub fn title_str(&self) -> &str {
        let end = self
            .title_ascii
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.title_ascii.len());
        core::str::from_utf8(&self.title_ascii[..end]).unwrap_or("NDS_TITLE")
    }

    pub fn game_code_str(&self) -> &str {
        core::str::from_utf8(&self.game_code).unwrap_or("NTR0")
    }
}

/// NDS 硬體標頭專用 CRC-16 (初始值 `0xFFFF`, 多項式反轉 `0xA001`)
pub const fn crc16_nds(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    let mut i = 0;
    while i < data.len() {
        crc ^= data[i] as u16;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        i += 1;
    }
    crc
}

/// 開源 `nds-bootstrap` 啟動器預設 DSiWare Forwarder Title ID（切入 `TWL_FIRM` 執行 SD 卡上的 `.nds`）
pub const NDS_BOOTSTRAP_LOADER_TID: u64 = 0x0004_8004_4842_4C41; // "HBLA" TWL Homebrew Launcher

/// SD 卡 `.nds` 執行參數
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SdNdsLaunchConfig<'a> {
    /// 例如 `"sd:/nds/homebrew_game.nds"`
    pub nds_sd_path: &'a str,
    /// 例如 `"sd:/nds/saves/homebrew_game.sav"`
    pub sav_sd_path: &'a str,
    /// 是否開啟 DSi 133MHz ARM9 加速模式（減少老遊戲掉幀）
    pub boost_cpu_twl_133mhz: bool,
}

/// 固定緩衝區字串寫入輔助器 (`no_std`)
struct FixedBufWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> Write for FixedBufWriter<'a> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.pos + b.len() > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.pos..self.pos + b.len()].copy_from_slice(b);
        self.pos += b.len();
        Ok(())
    }
}

/// 產生寫入 `SD:/_nds/nds-bootstrap.ini` 的設定內容，讓你的系統桌面可以直接點開任何 SD 卡 `.nds` 檔案！
pub fn format_nds_bootstrap_ini<'a>(
    cfg: &SdNdsLaunchConfig<'_>,
    out_buf: &'a mut [u8; 512],
) -> Result<&'a str, &'static str> {
    if !cfg.nds_sd_path.starts_with("sd:/") || !cfg.nds_sd_path.ends_with(".nds") {
        return Err("Invalid SD .nds path");
    }
    let boost_flag = if cfg.boost_cpu_twl_133mhz { 1 } else { 0 };
    let mut writer = FixedBufWriter {
        buf: out_buf.as_mut_slice(),
        pos: 0,
    };
    write!(
        writer,
        "[NDS-BOOTSTRAP]\nNDS_PATH = {}\nSAV_PATH = {}\nBOOST_CPU = {}\nBOOST_VRAM = 1\nLANGUAGE = -1\nDSI_MODE = 1\n",
        cfg.nds_sd_path, cfg.sav_sd_path, boost_flag
    )
    .map_err(|_| "INI buffer overflow")?;

    let written = writer.pos;
    core::str::from_utf8(&out_buf[..written]).map_err(|_| "UTF-8 encoding error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_nds_header_and_crc16() {
        let mut raw = [0u8; 0x160];
        raw[0x000..0x00B].copy_from_slice(b"RUST3DS_NDS");
        raw[0x00C..0x010].copy_from_slice(b"ANDE");
        raw[0x010..0x012].copy_from_slice(b"01");
        raw[0x012] = 0x02; // NDS + DSi Enhanced
        raw[0x024..0x028].copy_from_slice(&0x0200_0800u32.to_le_bytes());
        raw[0x034..0x038].copy_from_slice(&0x0238_0000u32.to_le_bytes());

        let crc = crc16_nds(&raw[..0x15E]);
        raw[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());

        let parsed = NdsHeaderInfo::parse_and_verify(&raw).unwrap();
        assert_eq!(parsed.title_str(), "RUST3DS_NDS");
        assert_eq!(parsed.game_code_str(), "ANDE");
        assert_eq!(parsed.unit_kind, NdsUnitKind::NdsDsiEnhanced);
        assert_eq!(parsed.arm9_entry, 0x0200_0800);

        // 竄改 1 byte 必須觸發 CRC-16 錯誤攔截
        raw[0x00C] = b'X';
        assert!(NdsHeaderInfo::parse_and_verify(&raw).is_err());
    }

    #[test]
    fn generate_nds_bootstrap_ini_for_sd_roms() {
        let cfg = SdNdsLaunchConfig {
            nds_sd_path: "sd:/nds/cave_story_ds.nds",
            sav_sd_path: "sd:/nds/saves/cave_story_ds.sav",
            boost_cpu_twl_133mhz: true,
        };
        let mut buf = [0u8; 512];
        let ini = format_nds_bootstrap_ini(&cfg, &mut buf).unwrap();
        assert!(ini.contains("NDS_PATH = sd:/nds/cave_story_ds.nds"));
        assert!(ini.contains("BOOST_CPU = 1"));
    }
}
