#![no_std]

//! `os-shell`: Rust 3DS 自製系統主桌面、跨區全原版遊戲啟動器與背景快捷選單核心 (`no_std`)
//!
//! 整合：
//! - 全原版遊戲相容啟動（支援實體 3DS 卡帶、NDS `TWL_FIRM` 卡帶、GBA `AGB_FIRM` VC、SD 卡數位版與系統軟體）
//! - 自動跨區解鎖（Region-Free + 語系模擬）
//! - 全系統預設中文輸入法（`os-ime`：注音 + 拼音 + `swkbd` 攔截掛載）
//! - 預設 Pretendo + Brewtendo 雙私服智慧分流（`os-net`）

use os_ime::{ChineseIme, InputMode};
use os_loader::{ActClient, AmClient, IpcTransport, NsClient, ResultCode, SrvClient};
use os_net::{AccountSlot, NetworkBackend, PrivateServerRouter, RoutingPolicy};

/// 3DS 可執行的原版軟體硬體模式（決定要由 `NATIVE_FIRM`、`TWL_FIRM` 還是 `AGB_FIRM` 執行）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareMode {
    NativeCtr,
    TwlDs,
    AgbGba,
}

/// 遊戲或系統程式來源媒介 (`FS_MediaType`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaType {
    Nand = 0,
    SdCard = 1,
    GameCard = 2,
}

/// 軟體原始分區（本系統預設全域跨區 Region-Free）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleRegion {
    Japan,
    NorthAmerica,
    Europe,
    TaiwanHongKong,
    RegionFree,
}

/// 主桌面上顯示的單一遊戲或系統應用項目
#[derive(Clone, Copy, Debug)]
pub struct TitleEntry<'a> {
    pub title_id: u64,
    pub product_code: &'a str,
    pub display_name_zh: &'a str,
    pub media: MediaType,
    pub region: TitleRegion,
    pub firm_mode: FirmwareMode,
}

/// 啟動遊戲時由 `os-shell` 交給底層 `os-loader` / `NS:LaunchTitle` 的完整啟動計畫
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchPlan<'a> {
    pub title_id: u64,
    pub media: MediaType,
    pub firm_mode: FirmwareMode,
    pub region_free_patch: bool,
    pub hook_chinese_swkbd: bool,
    pub mount_traditional_chinese_shared_font: bool,
    pub active_network: NetworkBackend,
    pub isolated_account_slot: AccountSlot,
    pub nasc_endpoint: &'a str,
    pub proxy: Option<(&'a str, u16)>,
}

/// IPC 啟動結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchResult {
    LaunchedCtrProcess { pid: u32, account_slot: AccountSlot },
    RebootingToCompatFirm(FirmwareMode),
}

/// 自製系統核心狀態（同時服務主桌面與 `L + Down + Select` 遊戲內背景選單）
pub struct SystemShell<'dict> {
    pub ime: ChineseIme<'dict>,
    pub net_router: PrivateServerRouter,
    pub selected_index: usize,
    pub region_free_enabled: bool,
    pub chinese_swkbd_global: bool,
}

impl Default for SystemShell<'static> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'dict> SystemShell<'dict> {
    pub const fn new() -> Self {
        Self {
            ime: ChineseIme::new(),
            net_router: PrivateServerRouter::new(),
            selected_index: 0,
            region_free_enabled: true,
            chinese_swkbd_global: true,
        }
    }

    /// 掛載 `SD:/rust3ds/dict/cjk_full.bin` 外部零拷貝萬字詞庫
    pub fn load_external_dictionary(&mut self, dict_bytes: &'dict [u8]) -> Result<usize, &'static str> {
        self.ime.attach_external_dict(dict_bytes)
    }

    pub fn switch_input_mode(&mut self) -> InputMode {
        self.ime.cycle_mode()
    }

    pub fn cycle_network_policy(&mut self) -> RoutingPolicy {
        self.net_router.policy = match self.net_router.policy {
            RoutingPolicy::SmartDual => RoutingPolicy::ForcePretendo,
            RoutingPolicy::ForcePretendo => RoutingPolicy::ForceBrewtendo,
            RoutingPolicy::ForceBrewtendo => RoutingPolicy::OfflineStock,
            RoutingPolicy::OfflineStock | RoutingPolicy::CustomServer => RoutingPolicy::SmartDual,
        };
        self.net_router.policy
    }

    pub fn prepare_launch<'a>(&'a self, entry: &TitleEntry<'_>) -> LaunchPlan<'a> {
        let net_cfg = self.net_router.resolve_for_title(entry.title_id);
        let is_ctr = entry.firm_mode == FirmwareMode::NativeCtr;

        LaunchPlan {
            title_id: entry.title_id,
            media: entry.media,
            firm_mode: entry.firm_mode,
            region_free_patch: self.region_free_enabled,
            hook_chinese_swkbd: is_ctr && self.chinese_swkbd_global,
            mount_traditional_chinese_shared_font: is_ctr,
            active_network: if is_ctr {
                net_cfg.backend
            } else {
                NetworkBackend::StockOffline
            },
            isolated_account_slot: net_cfg.account_slot,
            nasc_endpoint: net_cfg.nasc_url,
            proxy: if is_ctr {
                net_cfg.proxy_host_port
            } else {
                None
            },
        }
    }

    /// 透過 Horizon `srv:` -> `am:u` 掃描指定儲存媒介（SD 卡 / 卡帶槽 / NAND）內已安裝的所有原版 Title ID
    pub fn scan_installed_titles_ipc<T: IpcTransport>(
        &self,
        ipc: &mut T,
        media: MediaType,
        out_ids: &mut [u64],
    ) -> Result<usize, ResultCode> {
        let srv = SrvClient::connect(ipc)?;
        let am_handle = srv.get_service_handle(ipc, "am:u")?;
        let am = AmClient { session: am_handle };
        let count = am.get_title_list(ipc, media as u8, out_ids)?;
        let _ = ipc.close_handle(am_handle);
        let _ = ipc.close_handle(srv.session);
        Ok(count)
    }

    /// 透過 Horizon `srv:` -> `act:a` + `ns:s` 真正執行帳號槽隔離切換並啟動原版遊戲！
    pub fn execute_launch_via_ipc<T: IpcTransport>(
        &self,
        ipc: &mut T,
        entry: &TitleEntry<'_>,
    ) -> Result<LaunchResult, ResultCode> {
        let plan = self.prepare_launch(entry);
        let srv = SrvClient::connect(ipc)?;
        let ns_handle = srv.get_service_handle(ipc, "ns:s")?;
        let ns = NsClient { session: ns_handle };

        let result = match plan.firm_mode {
            FirmwareMode::NativeCtr => {
                // 啟動前先透過 ACT 服務切換隔離帳號槽（Slot 2 Pretendo / Slot 3 Brewtendo / Slot 1 Stock）
                let act_handle = srv.get_service_handle(ipc, "act:a")?;
                let act = ActClient {
                    session: act_handle,
                };
                act.switch_isolated_account_slot(ipc, plan.isolated_account_slot)?;
                let _ = ipc.close_handle(act_handle);

                // 若為實體卡帶槽 (MediaType::GameCard)，傳入 title_id = 0 代表直接啟動插槽卡帶
                let launch_tid = if plan.media == MediaType::GameCard {
                    0
                } else {
                    plan.title_id
                };
                let pid = ns.launch_title(ipc, launch_tid, 0)?;
                Ok(LaunchResult::LaunchedCtrProcess {
                    pid,
                    account_slot: plan.isolated_account_slot,
                })
            }
            FirmwareMode::TwlDs | FirmwareMode::AgbGba => {
                ns.reboot_to_compat_firm(ipc, plan.title_id, plan.media as u8)?;
                Ok(LaunchResult::RebootingToCompatFirm(plan.firm_mode))
            }
        };

        let _ = ipc.close_handle(ns_handle);
        let _ = ipc.close_handle(srv.session);
        result
    }

    /// 啟動 SD 卡上的 `.nds` 檔案（自製軟體或個人卡帶備份）：
    /// 自動產生 `sd:/_nds/nds-bootstrap.ini` 設定內容，並透過 `ns:s` 重開機切入 `TWL_FIRM` Forwarder！
    pub fn launch_sd_nds_via_bootstrap<'a, T: IpcTransport>(
        &self,
        ipc: &mut T,
        nds_cfg: &os_nds::SdNdsLaunchConfig<'_>,
        ini_out_buf: &'a mut [u8; 512],
    ) -> Result<&'a str, ResultCode> {
        let ini_text =
            os_nds::format_nds_bootstrap_ini(nds_cfg, ini_out_buf).map_err(|_| 0xE0E0_1BF5u32)?;
        let srv = SrvClient::connect(ipc)?;
        let ns_handle = srv.get_service_handle(ipc, "ns:s")?;
        let ns = NsClient { session: ns_handle };
        // 呼叫 TWL_FIRM 啟動開源 nds-bootstrap loader title
        ns.reboot_to_compat_firm(
            ipc,
            os_nds::NDS_BOOTSTRAP_LOADER_TID,
            MediaType::Nand as u8,
        )?;
        let _ = ipc.close_handle(ns_handle);
        let _ = ipc.close_handle(srv.session);
        Ok(ini_text)
    }

    /// 透過 QR Code 掃描到的 HTTPS 網址下載合法開源套件（`.3dsx` / `.nds` / `.unistore` / `.r3dc` / `.firm`）
    pub fn download_qr_package_ipc<'a, T: IpcTransport>(
        &self,
        ipc: &mut T,
        scanned_url: &'a str,
        recv_buf: &mut [u8],
    ) -> Result<(os_pkg::VerifiedDownloadJob<'a>, usize), ResultCode> {
        let job = os_pkg::classify_qr_url(scanned_url).map_err(|_| 0xD8E0_8025u32)?;
        let srv = SrvClient::connect(ipc)?;
        let http_handle = srv.get_service_handle(ipc, "http:C")?;
        let http = os_pkg::HttpcClient {
            session: http_handle,
        };
        let bytes_read = http.download_into_slice(ipc, &job, recv_buf)?;
        let _ = ipc.close_handle(http_handle);
        let _ = ipc.close_handle(srv.session);
        Ok((job, bytes_read))
    }
}

pub mod desktop_ui;
pub mod overlay;

#[cfg(test)]
mod tests {
    use super::*;
    use os_firm::{put_pixel_bgr8, ScreenKind};
    use os_loader::Handle;
    use os_net::brewtendo_titles;

    #[test]
    fn retail_3ds_ds_gba_and_eshop_launch_plans() {
        let shell = SystemShell::new();

        let mhxx = TitleEntry {
            title_id: 0x0004_0000_0019_7100,
            product_code: "CTR-P-BXXJ",
            display_name_zh: "魔物獵人 XX (實體卡帶)",
            media: MediaType::GameCard,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::NativeCtr,
        };
        let plan_mh = shell.prepare_launch(&mhxx);
        assert!(plan_mh.region_free_patch);
        assert!(plan_mh.hook_chinese_swkbd);
        assert_eq!(plan_mh.active_network, NetworkBackend::Pretendo);
        assert_eq!(plan_mh.isolated_account_slot, AccountSlot::PretendoPnid);

        let eshop = TitleEntry {
            title_id: brewtendo_titles::ESHOP_JPN,
            product_code: "CTR-N-HAAA",
            display_name_zh: "Nintendo eShop (Brewtendo 復活版)",
            media: MediaType::Nand,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::NativeCtr,
        };
        let plan_shop = shell.prepare_launch(&eshop);
        assert_eq!(plan_shop.active_network, NetworkBackend::Brewtendo);
        assert_eq!(plan_shop.isolated_account_slot, AccountSlot::BrewtendoAxiom);
        assert!(plan_shop.proxy.is_some());

        let nds_cart = TitleEntry {
            title_id: 0x0004_8000_4952_424A,
            product_code: "TWL-IRBJ-JPN",
            display_name_zh: "寶可夢 黑 (NDS 實體卡帶)",
            media: MediaType::GameCard,
            region: TitleRegion::Japan,
            firm_mode: FirmwareMode::TwlDs,
        };
        let plan_nds = shell.prepare_launch(&nds_cart);
        assert_eq!(plan_nds.firm_mode, FirmwareMode::TwlDs);
        assert!(!plan_nds.hook_chinese_swkbd);
    }

    #[test]
    fn bmp_screenshot_uprights_rotated_3ds_vram_and_n3ds_overclock_ipc() {
        // 1. 測試 3DS 旋轉 BGR8 轉正為標準 24-bit .bmp 圖檔
        const B_LEN: usize = ScreenKind::Bottom.framebuffer_bytes();
        let mut vram = [0u8; B_LEN];
        // 在左下角 (x=0, y=239) 畫一個純紅像素 RGB=(255, 0, 0) -> BMP Bottom-Up 的第一個像素 (offset 54) 應為 BGR=(0, 0, 255)
        put_pixel_bgr8(&mut vram, ScreenKind::Bottom, 0, 239, (255, 0, 0));

        let mut bmp = [0u8; 54 + B_LEN];
        let written =
            overlay::encode_rotated_3ds_bgr8_to_bmp(&vram, ScreenKind::Bottom, &mut bmp).unwrap();
        assert_eq!(written, 54 + B_LEN);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(&bmp[54..57], &[0, 0, 255]); // BGR for pure red at bottom-left!

        // 2. 測試 New 3DS 804MHz + L2 Cache 超頻 IPC (PTMSYSM 0x0818 -> mask 0x03)
        struct MockPtm {
            cpu_bits: u32,
        }
        impl IpcTransport for MockPtm {
            fn connect_to_port(&mut self, _: &str) -> Result<Handle, ResultCode> {
                Ok(1)
            }
            fn send_sync_request(&mut self, _: Handle, cmd: &mut [u32; 16]) -> ResultCode {
                if (cmd[0] >> 16) == 0x0818 {
                    self.cpu_bits = cmd[1];
                }
                cmd[1] = 0;
                cmd[3] = 2;
                0
            }
            fn close_handle(&mut self, _: Handle) -> ResultCode {
                0
            }
        }
        let mut ptm = MockPtm { cpu_bits: 0 };
        overlay::apply_new3ds_cpu_clock_ipc(&mut ptm, overlay::New3dsCpuConfig::TURBO_804MHZ_L2)
            .unwrap();
        assert_eq!(ptm.cpu_bits, 0b11);
    }
}
