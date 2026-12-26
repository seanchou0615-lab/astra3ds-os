//! 全系統整合驗證與雙螢幕 Framebuffer 實繪模擬器 (`cargo run -p os-shell`)
//! 一次驗證：
//! 1. `os-firm` 裸機雙螢幕開機選單 (`400x240` 上螢幕 + `320x240` 下螢幕旋轉 `BGR8` 真實像素渲染)
//! 2. `os-ime` 掛載 `sdcard/rust3ds/dict/cjk_full.bin` 二進位詞庫 + 下螢幕大千式注音/拼音觸控點擊與 `UTF-16LE` 輸出
//! 3. `os-loader` + `os-net` 透過 Horizon IPC 自動隔離切換 Pretendo (Slot 2) 與 Brewtendo (Slot 3) 並啟動原版遊戲

use std::fs;
use std::path::Path;

use os_firm::boot_menu::BareMetalBootMenu;
use os_firm::{PadKeys, ScreenKind};
use os_ime::touch_ui::{process_touch_tap, render_touch_keyboard_bgr8};
use os_ime::MAX_CANDIDATES;
use os_loader::{apply_loader_hooks, Handle, IpcTransport, ResultCode};
use os_net::{brewtendo_titles, sysmodules};
use os_shell::{FirmwareMode, MediaType, SystemShell, TitleEntry, TitleRegion};

struct SimHorizonIpc;

impl IpcTransport for SimHorizonIpc {
    fn connect_to_port(&mut self, _port_name: &str) -> Result<Handle, ResultCode> {
        Ok(0x1001)
    }

    fn send_sync_request(&mut self, _session: Handle, cmd_buf: &mut [u32; 16]) -> ResultCode {
        let cmd_id = (cmd_buf[0] >> 16) as u16;
        cmd_buf[1] = 0; // Result = 0 (Success)
        match cmd_id {
            0x0005 => cmd_buf[3] = 0x2002, // Service handle
            0x0002 => cmd_buf[2] = 0x03D5, // Launched PID or HTTPC context handle
            0x0022 => cmd_buf[2] = 200,    // HTTPC HTTP 200 OK
            0x000B => cmd_buf[2] = 64,     // HTTPC 64 bytes streamed chunk
            _ => {}
        }
        0
    }

    fn close_handle(&mut self, _handle: Handle) -> ResultCode {
        0
    }
}

fn main() {
    let dict_path = Path::new("sdcard/rust3ds/dict/cjk_full.bin");
    let dict_bytes = fs::read(dict_path).unwrap_or_default();

    let mut shell = SystemShell::new();
    let combo_test = PadKeys::from_raw_reg(!(PadKeys::L | PadKeys::DPAD_DOWN | PadKeys::SELECT));
    assert!(combo_test.is_overlay_combo());

    println!("==============================================================");
    println!("  Astra3DS OS v2.0 — 全模組整合驗證 (FIRM + IME + LOADER + NET + 3D 桌面 + 覆蓋選單)");
    println!("==============================================================");

    if !dict_bytes.is_empty() {
        let count = shell
            .load_external_dictionary(&dict_bytes)
            .expect("Valid R3DC binary dictionary");
        println!("[詞庫] 成功零拷貝掛載外部 R3DC 二進位詞庫: {} 筆詞條", count);
    }

    // 1. 驗證裸機雙螢幕 BGR8 開機選單渲染
    let mut top_fb = vec![0u8; ScreenKind::Top.framebuffer_bytes()];
    let mut bot_fb = vec![0u8; ScreenKind::Bottom.framebuffer_bytes()];
    let boot_menu = BareMetalBootMenu::new();
    boot_menu.render_top_screen(&mut top_fb);
    boot_menu.render_bottom_screen(&mut bot_fb);
    let lit_top_pixels = top_fb.chunks_exact(3).filter(|p| **p != [0, 0, 0]).count();
    println!(
        "[裸機開機選單] 400x240 上螢幕 BGR8 渲染完成 ({} 有效像素已點亮)",
        lit_top_pixels
    );

    // 2. 驗證下螢幕 320x240 觸控注音 + 拼音雙模式打字並繪製鍵盤 UI
    // 觸控點擊輸入外部詞庫才有的「薩爾達」(ㄙㄚˋ ㄦˇ ㄉㄚˊ) + 切換拼音打「shangdian」(商店)
    for syllable in ["ㄙㄚˋ", "ㄦˇ", "ㄉㄚˊ"] {
        for ch in syllable.chars() {
            shell.ime.feed_char(ch);
        }
        let mut cands = [""; MAX_CANDIDATES];
        let n = shell.ime.candidates(&mut cands);
        println!("  [注音 {:?}] 候選字: {:?}", syllable, &cands[..n]);
        shell.ime.select_candidate(0);
    }
    // 模擬觸控點擊左下角 [注/拼/ABC] 按鈕 (x=25, y=218) 切換至拼音模式！
    process_touch_tap(&mut shell.ime, 25, 218);
    for py in ["shang", "dian"] {
        for ch in py.chars() {
            shell.ime.feed_char(ch);
        }
        shell.ime.select_candidate(0);
    }
    render_touch_keyboard_bgr8(&shell.ime, &mut bot_fb);
    let mut utf16_out = [0u16; 32];
    let u16_len = shell.ime.encode_swkbd_utf16le(&mut utf16_out);
    println!(
        "[下螢幕觸控鍵盤] 320x240 BGR8 已繪製 | 輸出至遊戲 swkbd: \"{}\" (UTF-16LE {:04X?})",
        shell.ime.committed_text(),
        &utf16_out[..=u16_len]
    );

    // 3. 驗證 Horizon SVC/IPC 啟動原版遊戲與 Pretendo + Brewtendo 自動隔離分流
    let mut ipc = SimHorizonIpc;
    let catalog = [
        TitleEntry {
            title_id: 0x0004_0000_0003_0800,
            product_code: "CTR-P-AMKJ",
            display_name_zh: "瑪利歐賽車 7 (實體卡帶)",
            media: MediaType::GameCard,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::NativeCtr,
        },
        TitleEntry {
            title_id: brewtendo_titles::ESHOP_JPN,
            product_code: "CTR-N-HAAA",
            display_name_zh: "Nintendo eShop (Brewtendo 商店復活)",
            media: MediaType::Nand,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::NativeCtr,
        },
        TitleEntry {
            title_id: 0x0004_8000_4952_424A,
            product_code: "TWL-IRBJ",
            display_name_zh: "寶可夢 黑 (NDS 卡帶 -> TWL_FIRM)",
            media: MediaType::GameCard,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::TwlDs,
        },
    ];

    println!("\n[Horizon IPC 啟動與雙私服自動隔離測試]：");
    for entry in &catalog {
        let res = shell.execute_launch_via_ipc(&mut ipc, entry).unwrap();
        let mut fake_friends_code = *b"\0https://nasc.nintendowifi.net/ac\0";
        let hook = apply_loader_hooks(
            sysmodules::FRIENDS,
            entry.title_id,
            &mut fake_friends_code,
            &shell.net_router,
            true,
        );
        println!(
            "  • {} -> {:?} | FRIENDS 動態修補={} 處 (Slot {})",
            entry.display_name_zh, res, hook.patched_endpoints, hook.active_slot as u8
        );
    }

    // 4. 驗證 SD 卡 .nds 自製程式啟動 (自動產生 nds-bootstrap.ini 並切換 TWL_FIRM)
    let sd_nds_cfg = os_nds::SdNdsLaunchConfig {
        nds_sd_path: "sd:/nds/homebrew_rpg.nds",
        sav_sd_path: "sd:/nds/saves/homebrew_rpg.sav",
        boost_cpu_twl_133mhz: true,
    };
    let mut ini_buf = [0u8; 512];
    let ini_preview = shell
        .launch_sd_nds_via_bootstrap(&mut ipc, &sd_nds_cfg, &mut ini_buf)
        .unwrap();
    println!(
        "\n[SD 卡 .nds 啟動器] 已產生 nds-bootstrap 設定 ({} bytes) 並觸發 TWL_FIRM 切換！",
        ini_preview.len()
    );

    // 5. 驗證相機 QR Code 掃碼取景窗渲染 + http:C 下載合法開源套件與 Universal-DB 商店源
    os_pkg::render_qr_scanner_overlay_bgr8(&mut top_fb, true);
    let mut dl_buf = [0u8; 256];
    for qr_url in [
        os_pkg::DEFAULT_OPEN_SOURCE_UNISTORE_URL,
        "https://github.com/Universal-Team/TWiLightMenu/releases/download/v27.0.0/TWiLightMenu.nds",
    ] {
        let (job, nbytes) = shell
            .download_qr_package_ipc(&mut ipc, qr_url, &mut dl_buf)
            .unwrap();
        println!(
            "[QR 掃碼下載] {:?} -> {}{} (已透過 http:C 接收 {} bytes 測試區塊)",
            job.kind, job.sd_target_dir, job.filename, nbytes
        );
    }
}
