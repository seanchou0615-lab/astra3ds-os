#![no_std]

//! `os-loader`: 3DS Horizon OS 真實 ARM11 SVC 系統呼叫、TLS IPC 通訊協定與服務接管層 (`no_std`)
//!
//! 實作：
//! 1. **ARM11 Thread-Local Storage (`cp15, c13, c0, 3`, `TLS + 0x80`) IPC Command Buffer 協定**
//!    與原生 `IPC_MakeHeader(cmd_id, normal_params, translate_params)` 編碼。
//! 2. **ARMv6K `svc` 系統呼叫封裝**：`svcConnectToPort` (`0x2D`)、`svcSendSyncRequest` (`0x32`)、
//!    `svcCloseHandle` (`0x23`)，並抽象出 `IpcTransport` trait 讓實機 ARM11 與電腦端模擬器共用同一套協定邏輯！
//! 3. **四大核心服務客戶端**：
//!    - `SrvClient` (`srv:`): 解析系統服務 Handle (`am:u`, `ns:s`, `act:a`, `frd:a`)
//!    - `AmClient` (`am:u`): `GetTitleCount` (`0x0001`)、`GetTitleList` (`0x0002`) 掃描實機 SD 卡、NAND 與卡帶遊戲
//!    - `NsClient` (`ns:s`): `LaunchTitle` (`0x0002`) 啟動任何原版 3DS 遊戲、`RebootSystemClean` 切換 `TWL_FIRM` / `AGB_FIRM`
//!    - `ActClient` (`act:a`): 切換隔離帳號槽（Slot 1 原廠 / Slot 2 Pretendo PNID / Slot 3 Brewtendo Axiom）
//! 4. **載入階段動態修補器 (`apply_loader_hooks`)**：
//!    在載入 Sysmodule 與商業遊戲 `.code` 區段時，自動注入 `ac` Wi-Fi 存活修補、`friends`/`act` 雙私服網址與中文 `swkbd` 重導向！

use os_ime::swkbd_titles;
use os_net::{patch_ascii_endpoint_in_place, sysmodules, AccountSlot, PrivateServerRouter};

/// Horizon OS Kernel Handle 型別 (`u32`)
pub type Handle = u32;
/// Horizon OS Result 錯誤碼 (`0` 代表成功)
pub type ResultCode = u32;

/// 產生 Horizon OS 標準 IPC Command Header:
/// `bits 16..31 = command_id`, `bits 6..11 = normal_params`, `bits 0..5 = translate_params`
#[inline]
pub const fn ipc_make_header(command_id: u16, normal_params: u32, translate_params: u32) -> u32 {
    ((command_id as u32) << 16) | ((normal_params & 0x3F) << 6) | (translate_params & 0x3F)
}

/// IPC Static Buffer / Mapped Buffer 轉換描述子 (`IPC_Desc_Buffer`)
#[inline]
pub const fn ipc_desc_buffer(size: usize, permissions: u32) -> u32 {
    ((size as u32) << 4) | (permissions & 0x0F)
}

pub const IPC_BUFFER_R: u32 = 0x02;
pub const IPC_BUFFER_W: u32 = 0x04;
pub const IPC_BUFFER_RW: u32 = 0x06;

/// IPC 傳輸介面：在 3DS ARM11 上直接讀寫 `TLS + 0x80` 並執行 `svc 0x32`；在電腦端可注入模擬 Kernel 驗證封包
pub trait IpcTransport {
    fn connect_to_port(&mut self, port_name: &str) -> Result<Handle, ResultCode>;
    fn send_sync_request(&mut self, session: Handle, cmd_buf: &mut [u32; 16]) -> ResultCode;
    fn close_handle(&mut self, handle: Handle) -> ResultCode;
}

/// 3DS ARM11 MPCore 真實硬體 SVC + CP15 TLS (`+0x80`) IPC 傳輸實作
pub struct HorizonArm11Ipc;

impl HorizonArm11Ipc {
    /// 透過 ARM11 CP15 Thread ID 暫存器 (`c13, c0, 3`) 取得當前執行緒的 IPC Command Buffer (`TLS + 0x80`)
    #[cfg(target_arch = "arm")]
    #[inline]
    unsafe fn tls_cmd_buf() -> *mut u32 {
        let tls_base: usize;
        core::arch::asm!(
            "mrc p15, 0, {out}, c13, c0, 3",
            out = out(reg) tls_base,
            options(nomem, nostack, preserves_flags)
        );
        (tls_base + 0x80) as *mut u32
    }
}

impl IpcTransport for HorizonArm11Ipc {
    fn connect_to_port(&mut self, port_name: &str) -> Result<Handle, ResultCode> {
        #[cfg(target_arch = "arm")]
        unsafe {
            let mut nul_name = [0u8; 12];
            let n = port_name.len().min(11);
            nul_name[..n].copy_from_slice(&port_name.as_bytes()[..n]);

            let mut out_handle: u32 = 0;
            let rc: u32;
            // Horizon OS svcConnectToPort = SVC 0x2D
            core::arch::asm!(
                "svc 0x2D",
                in("r0") &mut out_handle as *mut u32,
                in("r1") nul_name.as_ptr(),
                lateout("r0") rc,
                lateout("r1") out_handle,
            );
            if rc == 0 {
                Ok(out_handle)
            } else {
                Err(rc)
            }
        }
        #[cfg(not(target_arch = "arm"))]
        {
            let _ = port_name;
            Err(0xFFFF_FFFF)
        }
    }

    fn send_sync_request(&mut self, session: Handle, cmd_buf: &mut [u32; 16]) -> ResultCode {
        #[cfg(target_arch = "arm")]
        unsafe {
            let tls_cmd = Self::tls_cmd_buf();
            core::ptr::copy_nonoverlapping(cmd_buf.as_ptr(), tls_cmd, 16);
            let rc: u32;
            // Horizon OS svcSendSyncRequest = SVC 0x32
            core::arch::asm!(
                "svc 0x32",
                in("r0") session,
                lateout("r0") rc,
            );
            core::ptr::copy_nonoverlapping(tls_cmd, cmd_buf.as_mut_ptr(), 16);
            rc
        }
        #[cfg(not(target_arch = "arm"))]
        {
            let _ = (session, cmd_buf);
            0xFFFF_FFFF
        }
    }

    fn close_handle(&mut self, handle: Handle) -> ResultCode {
        #[cfg(target_arch = "arm")]
        unsafe {
            let rc: u32;
            // Horizon OS svcCloseHandle = SVC 0x23
            core::arch::asm!(
                "svc 0x23",
                in("r0") handle,
                lateout("r0") rc,
            );
            rc
        }
        #[cfg(not(target_arch = "arm"))]
        {
            let _ = handle;
            0xFFFF_FFFF
        }
    }
}

/// `srv:` 服務管理客戶端：連接 `"srv:"` Port 並透過 `GetServiceHandle` (`0x0005`) 取得各系統服務 Session
pub struct SrvClient {
    pub session: Handle,
}

impl SrvClient {
    pub fn connect<T: IpcTransport>(ipc: &mut T) -> Result<Self, ResultCode> {
        let session = ipc.connect_to_port("srv:")?;
        // RegisterClient = cmd 0x0001 (header 0x00010002, PID translate header 0x20)
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0001, 0, 2);
        cmd[1] = 0x20;
        let rc = ipc.send_sync_request(session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        Ok(Self { session })
    }

    /// 呼叫 `srv:GetServiceHandle` (`0x0005`) 查詢最長 8 字元的服務名稱（如 `"am:u"`, `"ns:s"`, `"act:a"`）
    pub fn get_service_handle<T: IpcTransport>(
        &self,
        ipc: &mut T,
        name: &str,
    ) -> Result<Handle, ResultCode> {
        let bytes = name.as_bytes();
        let len = bytes.len().min(8);
        let mut packed = [0u8; 8];
        packed[..len].copy_from_slice(&bytes[..len]);

        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0005, 4, 0);
        cmd[1] = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]);
        cmd[2] = u32::from_le_bytes([packed[4], packed[5], packed[6], packed[7]]);
        cmd[3] = len as u32;
        cmd[4] = 0; // blocking flag

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        // cmd[3] 為 Kernel 回傳的 Service Session Handle
        Ok(cmd[3])
    }
}

/// `am:u` 應用程式管理服務客戶端：掃描主機 NAND (`0`)、SD 卡 (`1`) 與實體卡帶槽 (`2`) 內所有原版遊戲 Title ID
pub struct AmClient {
    pub session: Handle,
}

impl AmClient {
    /// `AM:GetTitleCount` (`0x0001`, header `0x00010040`)
    pub fn get_title_count<T: IpcTransport>(
        &self,
        ipc: &mut T,
        media_type: u8,
    ) -> Result<u32, ResultCode> {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0001, 1, 0);
        cmd[1] = media_type as u32;
        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        Ok(cmd[2])
    }

    /// `AM:GetTitleList` (`0x0002`, header `0x00020082`)：將實機已安裝的遊戲 Title ID 填入 `out_ids`
    pub fn get_title_list<T: IpcTransport>(
        &self,
        ipc: &mut T,
        media_type: u8,
        out_ids: &mut [u64],
    ) -> Result<usize, ResultCode> {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0002, 2, 2);
        cmd[1] = out_ids.len() as u32;
        cmd[2] = media_type as u32;
        cmd[3] = ipc_desc_buffer(out_ids.len() * core::mem::size_of::<u64>(), IPC_BUFFER_W);
        cmd[4] = out_ids.as_mut_ptr() as usize as u32;

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        Ok((cmd[2] as usize).min(out_ids.len()))
    }
}

/// `ns:s` 系統啟動服務客戶端：直接啟動任何原版 3DS 卡帶/數位遊戲，或重開切入 `TWL_FIRM` (NDS) / `AGB_FIRM` (GBA)
pub struct NsClient {
    pub session: Handle,
}

impl NsClient {
    /// `NS:LaunchTitle` (`0x0002`, header `0x000200C0`)
    /// `media_type == 2` 時 `title_id = 0` 代表直接啟動當前插入的實體卡帶！
    pub fn launch_title<T: IpcTransport>(
        &self,
        ipc: &mut T,
        title_id: u64,
        launch_flags: u32,
    ) -> Result<u32, ResultCode> {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0002, 3, 0);
        cmd[1] = (title_id & 0xFFFF_FFFF) as u32;
        cmd[2] = (title_id >> 32) as u32;
        cmd[3] = launch_flags;

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        // 回傳新啟動的遊戲 Process ID
        Ok(cmd[2])
    }

    /// `NS:RebootSystem` (`0x0010`, header `0x00100180`)：用於無縫切換至 `TWL_FIRM` (NDS 卡帶) 或 `AGB_FIRM` (GBA VC)
    pub fn reboot_to_compat_firm<T: IpcTransport>(
        &self,
        ipc: &mut T,
        title_id: u64,
        media_type: u8,
    ) -> Result<(), ResultCode> {
        let mut cmd = [0u32; 16];
        cmd[0] = ipc_make_header(0x0010, 6, 0);
        cmd[1] = 1; // launch flag
        cmd[2] = (title_id & 0xFFFF_FFFF) as u32;
        cmd[3] = (title_id >> 32) as u32;
        cmd[4] = media_type as u32;
        cmd[5] = 0;
        cmd[6] = 0;

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        Ok(())
    }
}

/// `act:a` 帳號管理服務客戶端：負責在啟動遊戲前自動切換隔離帳號槽
/// - `Slot 1`: Nintendo 原廠
/// - `Slot 2`: Pretendo Network (PNID)
/// - `Slot 3`: Brewtendo Network (Axiom eShop / Badge Arcade)
pub struct ActClient {
    pub session: Handle,
}

impl ActClient {
    /// `ACT:Initialize` (`0x0001`) + 切換指定 `AccountSlot` (`ACTA:LoadConsoleAccount` `0x0403` / 設定預設槽位)
    pub fn switch_isolated_account_slot<T: IpcTransport>(
        &self,
        ipc: &mut T,
        slot: AccountSlot,
    ) -> Result<(), ResultCode> {
        let mut cmd = [0u32; 16];
        // ACTA:LoadConsoleAccount (0x0403, 4 normal params: slot_id, cache_mode, 0, 0)
        cmd[0] = ipc_make_header(0x0403, 4, 0);
        cmd[1] = slot as u8 as u32;
        cmd[2] = 0;
        cmd[3] = 0;
        cmd[4] = 0;

        let rc = ipc.send_sync_request(self.session, &mut cmd);
        if rc != 0 {
            return Err(rc);
        }
        if cmd[1] != 0 {
            return Err(cmd[1]);
        }
        Ok(())
    }
}

/// `apt:U` 應用程式跳轉服務客戶端：供 FBI 安裝的 `.cia` 或 `.3dsx` 在一般 Userland 權限下直接啟動實體卡帶與數位版遊戲
pub struct AptClient {
    pub session: Handle,
}

impl AptClient {
    /// 媒體類型常數：`0` = NAND, `1` = SD 卡數位版遊戲, `2` = Slot-1 實體遊戲卡帶
    pub const MEDIA_NAND: u8 = 0;
    pub const MEDIA_SDMC: u8 = 1;
    pub const MEDIA_GAMECARD: u8 = 2;

    /// 呼叫 `APT:PrepareToDoApplicationJump` (`0x0031`, 4 normal params) + `APT:DoApplicationJump` (`0x0032`)
    /// 直接從 Astra3DS `.cia` 桌面無縫跳轉執行指定 `title_id`（若 `media_type == 2` 且 `title_id == 0` 則啟動當前插入卡帶）
    pub fn jump_to_application<T: IpcTransport>(
        &self,
        ipc: &mut T,
        title_id: u64,
        media_type: u8,
    ) -> Result<(), ResultCode> {
        // Step 1: APT:PrepareToDoApplicationJump (0x00310100)
        let mut prep = [0u32; 16];
        prep[0] = ipc_make_header(0x0031, 4, 0);
        prep[1] = 0; // flags = 0 (clean launch)
        prep[2] = (title_id & 0xFFFF_FFFF) as u32;
        prep[3] = (title_id >> 32) as u32;
        prep[4] = media_type as u32;

        let rc = ipc.send_sync_request(self.session, &mut prep);
        if rc != 0 {
            return Err(rc);
        }
        if prep[1] != 0 {
            return Err(prep[1]);
        }

        // Step 2: APT:DoApplicationJump (0x00320084) with empty param/hmac static buffers
        let param_blk = [0u8; 0x300];
        let hmac_blk = [0u8; 0x20];
        let mut jump = [0u32; 16];
        jump[0] = ipc_make_header(0x0032, 2, 4);
        jump[1] = param_blk.len() as u32;
        jump[2] = hmac_blk.len() as u32;
        jump[3] = ((param_blk.len() as u32) << 14) | 2; // Static buffer 0 descriptor
        jump[4] = param_blk.as_ptr() as usize as u32;
        jump[5] = ((hmac_blk.len() as u32) << 14) | (2 << 10) | 2; // Static buffer 2 descriptor
        jump[6] = hmac_blk.as_ptr() as usize as u32;

        let rc2 = ipc.send_sync_request(self.session, &mut jump);
        if rc2 != 0 {
            return Err(rc2);
        }
        if jump[1] != 0 {
            return Err(jump[1]);
        }
        Ok(())
    }
}

/// 自製中文鍵盤 Applet 的自訂系統 Title ID（當任何原版遊戲呼叫各區 `swkbd` 時，由 `os-loader` 重導向至此）
pub const RUST3DS_CHINESE_SWKBD_TITLE_ID: u64 = 0x0004_0030_0FF0_C802;

/// 載入器攔截報告
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoaderHookReport {
    pub effective_title_id: u64,
    pub redirected_to_chinese_swkbd: bool,
    pub patched_endpoints: usize,
    pub active_slot: AccountSlot,
}

/// `os-loader` 核心攔截點：在任何 Title（系統服務、Applet 或商業遊戲）載入記憶體時執行：
/// 1. 若原版遊戲請求啟動任一分區的原廠鍵盤 (`SWKBD_JPN/USA/EUR/TWN...`)，自動重導向至我們的 **Rust 注音+拼音中文鍵盤 Applet**！
/// 2. 若載入的是 `ac`、`friends`、`act` 等網路 Sysmodule，根據當前啟動目標動態修補記憶體中的伺服器網址（支援 Pretendo + Brewtendo 雙棲分流與 `conntest` 修復）！
pub fn apply_loader_hooks(
    requested_title_id: u64,
    foreground_game_id: u64,
    code_image: &mut [u8],
    router: &PrivateServerRouter,
    enable_chinese_swkbd: bool,
) -> LoaderHookReport {
    let net_cfg = router.resolve_for_title(foreground_game_id);

    // 1. 攔截各區原廠 swkbd 系統鍵盤呼叫 -> 重導向至自製中文輸入法 Applet
    if enable_chinese_swkbd && swkbd_titles::is_swkbd_applet(requested_title_id) {
        return LoaderHookReport {
            effective_title_id: RUST3DS_CHINESE_SWKBD_TITLE_ID,
            redirected_to_chinese_swkbd: true,
            patched_endpoints: 0,
            active_slot: net_cfg.account_slot,
        };
    }

    // 2. 對網路相關 Sysmodule 進行安全的原地網址修補
    let mut patched = 0;
    match requested_title_id {
        sysmodules::AC => {
            // 修復 2026 年任天堂 conntest 關閉導致 3DS Wi-Fi 永遠顯示離線的問題
            patched += patch_ascii_endpoint_in_place(
                code_image,
                b"conntest.nintendowifi.net",
                net_cfg.conntest_host.as_bytes(),
            );
        }
        sysmodules::FRIENDS => {
            if net_cfg.bypass_nintendo_root_ca {
                patched += patch_ascii_endpoint_in_place(
                    code_image,
                    b"https://nasc.nintendowifi.net/ac",
                    net_cfg.nasc_url.as_bytes(),
                );
            }
        }
        sysmodules::ACT => {
            if net_cfg.bypass_nintendo_root_ca {
                patched += patch_ascii_endpoint_in_place(
                    code_image,
                    b"https://account.nintendo.net/v1/api",
                    net_cfg.account_url.as_bytes(),
                );
            }
        }
        _ => {}
    }

    LoaderHookReport {
        effective_title_id: requested_title_id,
        redirected_to_chinese_swkbd: false,
        patched_endpoints: patched,
        active_slot: net_cfg.account_slot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use os_net::brewtendo_titles;

    struct MockHorizonKernel {
        last_cmd0: u32,
        last_slot_switched: u32,
        launched_tid: u64,
    }

    impl IpcTransport for MockHorizonKernel {
        fn connect_to_port(&mut self, port_name: &str) -> Result<Handle, ResultCode> {
            assert_eq!(port_name, "srv:");
            Ok(0x1001)
        }

        fn send_sync_request(&mut self, _session: Handle, cmd_buf: &mut [u32; 16]) -> ResultCode {
            self.last_cmd0 = cmd_buf[0];
            let cmd_id = (cmd_buf[0] >> 16) as u16;
            match cmd_id {
                // srv:RegisterClient
                0x0001 if cmd_buf[1] == 0x20 => {
                    cmd_buf[1] = 0;
                }
                // srv:GetServiceHandle
                0x0005 => {
                    cmd_buf[1] = 0;
                    cmd_buf[3] = 0x2002;
                }
                // ACTA:LoadConsoleAccount (0x0403)
                0x0403 => {
                    self.last_slot_switched = cmd_buf[1];
                    cmd_buf[1] = 0;
                }
                // NS:LaunchTitle (0x0002)
                0x0002 => {
                    self.launched_tid = (cmd_buf[1] as u64) | ((cmd_buf[2] as u64) << 32);
                    cmd_buf[1] = 0;
                    cmd_buf[2] = 777; // new process ID
                }
                _ => {
                    cmd_buf[1] = 0;
                }
            }
            0
        }

        fn close_handle(&mut self, _handle: Handle) -> ResultCode {
            0
        }
    }

    #[test]
    fn horizon_ipc_srv_act_and_ns_launch_flow() {
        let mut kernel = MockHorizonKernel {
            last_cmd0: 0,
            last_slot_switched: 0,
            launched_tid: 0,
        };

        let srv = SrvClient::connect(&mut kernel).unwrap();
        let act = ActClient {
            session: srv.get_service_handle(&mut kernel, "act:a").unwrap(),
        };
        let ns = NsClient {
            session: srv.get_service_handle(&mut kernel, "ns:s").unwrap(),
        };

        // 啟動復活版 eShop 前先透過 ACT IPC 切換至隔離帳號槽 Slot 3 (Brewtendo Axiom)
        act.switch_isolated_account_slot(&mut kernel, AccountSlot::BrewtendoAxiom)
            .unwrap();
        assert_eq!(kernel.last_slot_switched, 3);

        // 呼叫 NS:LaunchTitle 啟動日版 eShop
        let pid = ns
            .launch_title(&mut kernel, brewtendo_titles::ESHOP_JPN, 0)
            .unwrap();
        assert_eq!(pid, 777);
        assert_eq!(kernel.launched_tid, brewtendo_titles::ESHOP_JPN);

        // 驗證 Userland .cia/.3dsx 透過 APT:U Application Jump 直接啟動 Slot-1 實體卡帶
        let apt = AptClient {
            session: srv.get_service_handle(&mut kernel, "apt:U").unwrap(),
        };
        apt.jump_to_application(&mut kernel, 0, AptClient::MEDIA_GAMECARD)
            .unwrap();
        assert_eq!((kernel.last_cmd0 >> 16) as u16, 0x0032);
    }

    #[test]
    fn loader_redirects_swkbd_and_patches_ac_friends_sysmodules() {
        let router = PrivateServerRouter::new();
        let mk7_tid = 0x0004_0000_0003_0800;

        // 1. 遊戲中呼叫日版系統鍵盤 (SWKBD_JPN) -> 自動重導向至我們的中文注音/拼音鍵盤 Applet
        let mut dummy = [];
        let rep_kbd = apply_loader_hooks(
            swkbd_titles::SWKBD_JPN,
            mk7_tid,
            &mut dummy,
            &router,
            true,
        );
        assert!(rep_kbd.redirected_to_chinese_swkbd);
        assert_eq!(rep_kbd.effective_title_id, RUST3DS_CHINESE_SWKBD_TITLE_ID);

        // 2. 載入 ac 網路模組 -> 自動修補死掉的 conntest.nintendowifi.net
        let mut ac_code = *b"xx\0conntest.nintendowifi.net\0zz";
        let rep_ac = apply_loader_hooks(sysmodules::AC, mk7_tid, &mut ac_code, &router, true);
        assert_eq!(rep_ac.patched_endpoints, 1);
        assert_eq!(&ac_code[3..23], b"conntest.pretendo.cc");
    }
}
