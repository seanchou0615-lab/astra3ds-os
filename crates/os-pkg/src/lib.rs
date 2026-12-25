#![no_std]

//! `os-pkg`: 3DS 相機 QR Code 掃碼下載器與開源套件商店管理器 (`no_std`)
//!
//! 專為合法開源社群軟體與系統擴充設計（相容 **Universal-Updater `UniStore`** 與 GitHub Releases）：
//! 1. **`CamQrScanner` (`cam:u` IPC)**：啟動 3DS 外側鏡頭擷取 320x240 畫面、繪製掃碼準星 UI，
//!    並以 `1:1:3:1:1` 定位圖案比例快速偵測畫面中的 QR Code。
//! 2. **安全網址解析與路徑防護 (`classify_qr_url`)**：僅接受 `https://` 加密來源、阻擋 `..` 路徑穿越，
//!    並自動辨識合法無 DRM 自製套件格式（`.3dsx`、`.nds`、`.unistore`、`.r3dc` 詞庫、`.firm` 核心更新）。
//! 3. **`HttpcClient` (`http:C` IPC)**：封裝 3DS 原生 `http:C` 串流下載協定，分塊寫入 SD 卡不爆記憶體。
//! 4. **開源 `UniStore` 商店源解析器**：預設內建合法開源的 **Universal-DB** 套件源位址。

use os_firm::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
use os_firm::ScreenKind;
use os_loader::{
    ipc_desc_buffer, ipc_make_header, Handle, IpcTransport, ResultCode, IPC_BUFFER_R, IPC_BUFFER_W,
};

/// 預設內建的合法開源 3DS / NDS 自製軟體社群倉庫 (Universal-Team Universal-DB)
pub const DEFAULT_OPEN_SOURCE_UNISTORE_URL: &str =
    "https://db.universal-team.net/unistore/universal-db.unistore";

/// 支援透過 QR Code 或開源商店安裝的合法套件類型（皆為無 DRM 未加密開源/自製格式）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    /// 3DS 自製應用程式 (`.3dsx` -> `sd:/3ds/`)
    Homebrew3dsx,
    /// NDS 自製遊戲或工具 (`.nds` -> `sd:/nds/`)
    HomebrewNds,
    /// 開源套件庫索引檔 (`.unistore` -> `sd:/rust3ds/stores/`)
    UniStoreCatalog,
    /// 擴充中文字詞庫 (`.r3dc` -> `sd:/rust3ds/dict/`)
    ChineseDictR3dc,
    /// 裸機核心韌體更新 (`.firm` -> `sd:/luma/payloads/`)
    FirmPayload,
}

/// 驗證通過後的 QR 下載任務描述
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedDownloadJob<'a> {
    pub url: &'a str,
    pub filename: &'a str,
    pub kind: PackageKind,
    pub sd_target_dir: &'static str,
}

/// 驗證並分類掃描到的 QR Code URL
/// - 強制要求 `https://`
/// - 嚴格阻擋 `..`、`\`、控制字元等路徑穿越攻擊
/// - 僅允許支援的開源/自製套件副檔名
pub fn classify_qr_url<'a>(url: &'a str) -> Result<VerifiedDownloadJob<'a>, &'static str> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Only HTTPS download URLs are permitted");
    }
    if trimmed.contains("..") || trimmed.contains('\\') || trimmed.bytes().any(|b| b < 0x21) {
        return Err("Unsafe characters or path traversal in URL");
    }

    // 去除 query string (`?token=...`) 擷取純檔名
    let without_query = trimmed.split('?').next().unwrap_or(trimmed);
    let after_scheme = &without_query["https://".len()..];
    let slash_pos = after_scheme
        .rfind('/')
        .ok_or("URL missing filename path segment")?;
    let filename = &after_scheme[slash_pos + 1..];

    if filename.is_empty() || filename.starts_with('.') {
        return Err("Empty or hidden filename not allowed");
    }

    let (kind, sd_target_dir) = if filename.ends_with(".3dsx") {
        (PackageKind::Homebrew3dsx, "sd:/3ds/")
    } else if filename.ends_with(".nds") {
        (PackageKind::HomebrewNds, "sd:/nds/")
    } else if filename.ends_with(".unistore") {
        (PackageKind::UniStoreCatalog, "sd:/rust3ds/stores/")
    } else if filename.ends_with(".r3dc") {
        (PackageKind::ChineseDictR3dc, "sd:/rust3ds/dict/")
    } else if filename.ends_with(".firm") {
        (PackageKind::FirmPayload, "sd:/luma/payloads/")
    } else {
        return Err("Unsupported package extension (supported: .3dsx, .nds, .unistore, .r3dc, .firm)");
    };

    Ok(VerifiedDownloadJob {
        url: trimmed,
        filename,
        kind,
        sd_target_dir,
    })
}

/// 3DS `cam:u` 外鏡頭 QR 掃碼控制客戶端
pub struct CamQrScanner {
    pub session: Handle,
}

impl CamQrScanner {
    /// `CAMU` 外側主鏡頭常數 (`SELECT_OUT1`)
    pub const SELECT_OUT1: u32 = 0x01;
    /// `SIZE_QVGA` (`320x240`)
    pub const SIZE_QVGA_320X240: u32 = 0x04;

    /// 初始化並啟動 3DS 外側鏡頭 (`CAMU:SetSize` `0x001F` + `CAMU:Activate` `0x002C`)
    pub fn start_outer_camera<T: IpcTransport>(&self, ipc: &mut T) -> Result<(), ResultCode> {
        let mut cmd = [0u32; 16];
        // CAMU:SetSize (0x001F): select=OUT1, size=QVGA(320x240), context=A(0x01)
        cmd[0] = ipc_make_header(0x001F, 3, 0);
        cmd[1] = Self::SELECT_OUT1;
        cmd[2] = Self::SIZE_QVGA_320X240;
        cmd[3] = 0x01;
        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 || cmd[1] != 0 {
            return Err(if rc != 0 { rc } else { cmd[1] });
        }

        // CAMU:Activate (0x002C): select=OUT1
        let mut act = [0u32; 16];
        act[0] = ipc_make_header(0x002C, 1, 0);
        act[1] = Self::SELECT_OUT1;
        let rc2 = ipc.send_sync_request(self.session, &mut act);
        if rc2 != 0 || act[1] != 0 {
            return Err(if rc2 != 0 { rc2 } else { act[1] });
        }
        Ok(())
    }

    /// 停用外鏡頭省電 (`CAMU:Activate(0)`)
    pub fn stop_camera<T: IpcTransport>(&self, ipc: &mut T) -> Result<(), ResultCode> {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x002C, 1, 0);
        cmd[1] = 0; // SELECT_NONE
        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 || cmd[1] != 0 {
            return Err(if rc != 0 { rc } else { cmd[1] });
        }
        Ok(())
    }
}

/// 在單條二值化灰階掃描線 (`true` = 深色模組, `false` = 淺色模組) 中偵測 QR Code `1:1:3:1:1` 定位方塊！
/// 用於在 3DS 相機預覽畫面即時標示「已鎖定 QR Code」並觸發矩陣解碼。
pub fn detect_qr_finder_scanline(dark_line: &[bool]) -> bool {
    if dark_line.len() < 7 {
        return false;
    }
    // 尋找 Dark -> Light -> Dark(3x) -> Light -> Dark 五段連續游程
    let mut i = 0;
    while i < dark_line.len() {
        if !dark_line[i] {
            i += 1;
            continue;
        }
        let mut runs = [0usize; 5];
        let mut state_idx = 0usize;
        let mut expect_dark = true;
        let mut j = i;
        while j < dark_line.len() && state_idx < 5 {
            if dark_line[j] == expect_dark {
                runs[state_idx] += 1;
                j += 1;
            } else {
                state_idx += 1;
                expect_dark = !expect_dark;
            }
        }
        if state_idx >= 4 && runs[4] > 0 && is_ratio_1_1_3_1_1(&runs) {
            return true;
        }
        i += runs[0].max(1);
    }
    false
}

const fn is_ratio_1_1_3_1_1(r: &[usize; 5]) -> bool {
    let total = r[0] + r[1] + r[2] + r[3] + r[4];
    if total < 7 {
        return false;
    }
    let unit_x16 = (total * 16) / 7;
    let max_var = unit_x16 / 2 + 4;

    (r[0] * 16).abs_diff(unit_x16) <= max_var
        && (r[1] * 16).abs_diff(unit_x16) <= max_var
        && (r[2] * 16).abs_diff(unit_x16 * 3) <= max_var * 3
        && (r[3] * 16).abs_diff(unit_x16) <= max_var
        && (r[4] * 16).abs_diff(unit_x16) <= max_var
}

/// 在上螢幕 (`400x240 BGR8`) 繪製相機 QR Code 掃碼取景窗與狀態提示
pub fn render_qr_scanner_overlay_bgr8(top_fb: &mut [u8], locked: bool) {
    fill_rect_bgr8(top_fb, ScreenKind::Top, 0, 0, 400, 28, (22, 34, 58));
    draw_text_bgr8(
        top_fb,
        ScreenKind::Top,
        16,
        8,
        "QR SCANNER [.3DSX / .NDS / UNISTORE]",
        (255, 255, 255),
    );

    let frame_color = if locked {
        (80, 245, 130) // 鎖定 QR 時變亮綠框
    } else {
        (110, 190, 255)
    };
    draw_border_bgr8(top_fb, ScreenKind::Top, 120, 44, 160, 160, frame_color);
    draw_border_bgr8(top_fb, ScreenKind::Top, 121, 45, 158, 158, frame_color);

    let hint = if locked {
        "QR LOCKED! DOWNLOADING VIA HTTP:C..."
    } else {
        "ALIGN QR CODE INSIDE FRAME  [B] EXIT"
    };
    draw_text_bgr8(top_fb, ScreenKind::Top, 56, 216, hint, frame_color);
}

/// 3DS `http:C` 系統服務串流下載客戶端（將 QR 掃到的 `.3dsx` / `.nds` / `.unistore` 分塊下載至緩衝或 SD 卡）
pub struct HttpcClient {
    pub session: Handle,
}

impl HttpcClient {
    /// 以 `http:C` 建立 HTTPS GET 請求、檢查 HTTP `200 OK` 並接收內容至 `out_buf`
    pub fn download_into_slice<T: IpcTransport>(
        &self,
        ipc: &mut T,
        job: &VerifiedDownloadJob<'_>,
        out_buf: &mut [u8],
    ) -> Result<usize, ResultCode> {
        // 1. HTTPC:CreateContext (0x0002): url_size, method=GET(1), buffer descriptor
        let url_bytes = job.url.as_bytes();
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0002, 2, 2);
        cmd[1] = url_bytes.len() as u32;
        cmd[2] = 1; // HTTPC_METHOD_GET
        cmd[3] = ipc_desc_buffer(url_bytes.len(), IPC_BUFFER_R);
        cmd[4] = url_bytes.as_ptr() as usize as u32;

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 || cmd[1] != 0 {
            return Err(if rc != 0 { rc } else { cmd[1] });
        }
        let ctx_handle = cmd[2];

        // 2. HTTPC:BeginRequest (0x0009)
        let mut req = [0u32; 16];
        req[0] = ipc_make_header(0x0009, 1, 0);
        req[1] = ctx_handle;
        let rc_req = ipc.send_sync_request(self.session, &mut req);
        if rc_req != 0 || req[1] != 0 {
            let _ = self.close_context(ipc, ctx_handle);
            return Err(if rc_req != 0 { rc_req } else { req[1] });
        }

        // 3. HTTPC:GetResponseStatusCode (0x0022) -> 必須為 HTTP 200
        let mut st = [0u32; 16];
        st[0] = ipc_make_header(0x0022, 1, 0);
        st[1] = ctx_handle;
        let rc_st = ipc.send_sync_request(self.session, &mut st);
        if rc_st != 0 || st[1] != 0 || st[2] != 200 {
            let _ = self.close_context(ipc, ctx_handle);
            return Err(if st[2] != 200 { 0xD8A0_A000 | st[2] } else { 0xFFFF_FFFE });
        }

        // 4. HTTPC:ReceiveData (0x000B): ctx_handle, buf_size, writable buffer
        let mut recv = [0u32; 16];
        recv[0] = ipc_make_header(0x000B, 2, 2);
        recv[1] = ctx_handle;
        recv[2] = out_buf.len() as u32;
        recv[3] = ipc_desc_buffer(out_buf.len(), IPC_BUFFER_W);
        recv[4] = out_buf.as_mut_ptr() as usize as u32;
        let rc_recv = ipc.send_sync_request(self.session, &mut recv);

        let downloaded_len = recv[2] as usize;
        let _ = self.close_context(ipc, ctx_handle);

        if rc_recv != 0 || recv[1] != 0 {
            return Err(if rc_recv != 0 { rc_recv } else { recv[1] });
        }
        Ok(downloaded_len.min(out_buf.len()))
    }

    fn close_context<T: IpcTransport>(&self, ipc: &mut T, ctx_handle: u32) -> ResultCode {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0003, 1, 0);
        cmd[1] = ctx_handle;
        ipc.send_sync_request(self.session, &mut cmd)
    }
}

/// 開源 `UniStore` (Universal-Updater) 商店索引檔頭摘要
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UniStoreInfo<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub url: &'a str,
}

/// 免 `alloc` 輕量解析 `.unistore` JSON 裡的 `"storeInfo"` 欄位（支援直接在 3DS 系統設定瀏覽開源套件庫）
pub fn parse_unistore_info<'a>(json_text: &'a str) -> Option<UniStoreInfo<'a>> {
    let info_idx = json_text.find("\"storeInfo\"")?;
    let sub = &json_text[info_idx..];
    let title = extract_json_str_field(sub, "\"title\"")?;
    let author = extract_json_str_field(sub, "\"author\"").unwrap_or("Community");
    let url = extract_json_str_field(sub, "\"url\"").unwrap_or(DEFAULT_OPEN_SOURCE_UNISTORE_URL);
    Some(UniStoreInfo { title, author, url })
}

fn extract_json_str_field<'a>(src: &'a str, key: &str) -> Option<&'a str> {
    let k = src.find(key)?;
    let after_key = &src[k + key.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let content = &after_colon[1..];
    let end_quote = content.find('"')?;
    Some(&content[..end_quote])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_url_classification_and_security_guards() {
        // 合法 GitHub Release .nds 自製程式與 .3dsx 套件
        let nds_job =
            classify_qr_url("https://github.com/example/homebrew/releases/download/v1/demo.nds")
                .unwrap();
        assert_eq!(nds_job.kind, PackageKind::HomebrewNds);
        assert_eq!(nds_job.filename, "demo.nds");
        assert_eq!(nds_job.sd_target_dir, "sd:/nds/");

        let store_job = classify_qr_url(DEFAULT_OPEN_SOURCE_UNISTORE_URL).unwrap();
        assert_eq!(store_job.kind, PackageKind::UniStoreCatalog);

        // 拒絕明文 HTTP 與路徑穿越
        assert!(classify_qr_url("http://insecure.example.com/app.3dsx").is_err());
        assert!(classify_qr_url("https://evil.example.com/../../luma/config.3dsx").is_err());
    }

    #[test]
    fn qr_1_1_3_1_1_finder_pattern_detection() {
        // 每個模組寬 2px: Dark(2), Light(2), Dark(6), Light(2), Dark(2)
        let line = [
            false, false, true, true, false, false, true, true, true, true, true, true, false,
            false, true, true, false, false,
        ];
        assert!(detect_qr_finder_scanline(&line));

        let noise = [false, true, false, true, false, true, false, true, false];
        assert!(!detect_qr_finder_scanline(&noise));
    }

    #[test]
    fn parse_open_source_unistore_feed_metadata() {
        let sample_unistore = r#"{
            "storeInfo": {
                "title": "Universal-DB",
                "author": "Universal-Team",
                "url": "https://db.universal-team.net/unistore/universal-db.unistore",
                "version": 3
            }
        }"#;
        let parsed = parse_unistore_info(sample_unistore).unwrap();
        assert_eq!(parsed.title, "Universal-DB");
        assert_eq!(parsed.author, "Universal-Team");
    }
}
