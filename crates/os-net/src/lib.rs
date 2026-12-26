#![no_std]

//! `os-net`: Pretendo + Brewtendo 雙私服動態修補與智慧帳號隔離分流器 (`no_std`)
//!
//! 解決傳統 Luma3DS 同時裝 Nimbus (Pretendo) 與 Axiom (Brewtendo) 的三大衝突：
//! 1. 不在 SD 卡上互相覆蓋 `/luma/sysmodules/*.ips`，改由 Rust `os-loader` 於記憶體動態修補
//! 2. 嚴格隔離 ACT 帳號槽位：Slot 2 專給 Pretendo (PNID)，Slot 3 專給 Brewtendo (Axiom)，避免混用帳號遭封鎖
//! 3. 自動修補 `ac` 模組已失效的 `conntest.nintendowifi.net`，修復 3DS Wi-Fi 誤判離線問題

/// 3DS 網路相關底層 Sysmodule Title ID
pub mod sysmodules {
    /// Wi-Fi 連線與存活測試 (`conntest.nintendowifi.net`)
    pub const AC: u64 = 0x0004_0130_0000_2402;
    /// eShop / 系統背景下載管理
    pub const NIM: u64 = 0x0004_0130_0000_2C02;
    /// TLS / Root CA 憑證驗證
    pub const SSL: u64 = 0x0004_0130_0000_2F02;
    /// 好友清單與 NASC 遊戲配對驗證
    pub const FRIENDS: u64 = 0x0004_0130_0000_3202;
    /// SpotPass 背景推播 (BOSS)
    pub const BOSS: u64 = 0x0004_0130_0000_3402;
    /// NNID / PNID / Axiom 帳號系統 (ACT)
    pub const ACT: u64 = 0x0004_0130_0000_3802;
}

/// 需要自動切換至 Brewtendo 路由與隔離帳號的代表性 Title ID
pub mod brewtendo_titles {
    // 各區原版 Nintendo eShop (JPN / USA / EUR / KOR / TWN)
    pub const ESHOP_JPN: u64 = 0x0004_0010_0002_0900;
    pub const ESHOP_USA: u64 = 0x0004_0010_0002_1900;
    pub const ESHOP_EUR: u64 = 0x0004_0010_0002_2900;
    pub const ESHOP_KOR: u64 = 0x0004_0010_0002_7900;
    pub const ESHOP_TWN: u64 = 0x0004_0010_0002_8900;

    // 各區 Nintendo Badge Arcade (バッジとれ〜るセンター)
    pub const BADGE_ARCADE_JPN: u64 = 0x0004_0000_0013_4500;
    pub const BADGE_ARCADE_USA: u64 = 0x0004_0000_0015_1E00;
    pub const BADGE_ARCADE_EUR: u64 = 0x0004_0000_0015_3600;

    pub const fn prefers_brewtendo(title_id: u64) -> bool {
        matches!(
            title_id,
            ESHOP_JPN
                | ESHOP_USA
                | ESHOP_EUR
                | ESHOP_KOR
                | ESHOP_TWN
                | BADGE_ARCADE_JPN
                | BADGE_ARCADE_USA
                | BADGE_ARCADE_EUR
        )
    }
}

/// 系統隔離帳號槽位 (`ACT` Account Slot 1..=3)
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountSlot {
    /// Slot 1: 原廠 Nintendo Network 槽位（離線 / 舊存檔相容）
    NintendoOfficial = 1,
    /// Slot 2: Pretendo Network (PNID) 專用槽位
    PretendoPnid = 2,
    /// Slot 3: Brewtendo Network (Axiom) 專用隔離槽位
    BrewtendoAxiom = 3,
}

/// 當前生效的私服網路後端
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkBackend {
    Pretendo,
    Brewtendo,
    Custom,
    StockOffline,
}

/// 系統網路分流策略（預設為 `SmartDual`，同時啟用 Pretendo + Brewtendo 智慧分流）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingPolicy {
    /// 預設模式：一般多人連線遊戲與好友走 Pretendo (Slot 2)；
    /// 開啟 eShop / Badge Arcade / Brewtendo 指定遊戲時自動隔離切換至 Brewtendo (Slot 3)
    SmartDual,
    /// 全域鎖定 Pretendo Network
    ForcePretendo,
    /// 全域鎖定 Brewtendo Network
    ForceBrewtendo,
    /// 自訂私服網址模式
    CustomServer,
    /// 原廠離線模式（不注入私服補丁，僅保留 Wi-Fi 區域連線）
    OfflineStock,
}

/// 單一網路後端的端點與代理設定
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointConfig<'a> {
    pub backend: NetworkBackend,
    pub account_slot: AccountSlot,
    pub conntest_host: &'a str,
    pub nasc_url: &'a str,
    pub account_url: &'a str,
    pub proxy_host_port: Option<(&'a str, u16)>,
    pub bypass_nintendo_root_ca: bool,
}

pub const PRETENDO_CONFIG: EndpointConfig<'static> = EndpointConfig {
    backend: NetworkBackend::Pretendo,
    account_slot: AccountSlot::PretendoPnid,
    conntest_host: "conntest.pretendo.cc",
    nasc_url: "https://nasc.pretendo.cc/ac",
    account_url: "https://account.pretendo.cc/v1/api",
    proxy_host_port: None,
    bypass_nintendo_root_ca: true,
};

pub const BREWTENDO_CONFIG: EndpointConfig<'static> = EndpointConfig {
    backend: NetworkBackend::Brewtendo,
    account_slot: AccountSlot::BrewtendoAxiom,
    conntest_host: "conntest.brewtendo.net",
    nasc_url: "https://nasc.brewtendo.net/ac",
    account_url: "https://account.brewtendo.net/v1/api",
    proxy_host_port: Some(("proxy.brewtendo.net", 15489)),
    bypass_nintendo_root_ca: true,
};

pub const STOCK_OFFLINE_CONFIG: EndpointConfig<'static> = EndpointConfig {
    backend: NetworkBackend::StockOffline,
    account_slot: AccountSlot::NintendoOfficial,
    conntest_host: "conntest.pretendo.cc", // 仍保留 Wi-Fi 存活回應避免主機鎖死 Wi-Fi
    nasc_url: "https://nasc.nintendowifi.net/ac",
    account_url: "https://account.nintendo.net/v1/api",
    proxy_host_port: None,
    bypass_nintendo_root_ca: false,
};

/// 系統私服路由管理器（緊湊 `u8` 長度欄位，減少常駐 Sysmodule 記憶體對齊浪費）
pub struct PrivateServerRouter {
    pub policy: RoutingPolicy,
    custom_host_len: u8,
    override_count: u8,
    custom_host: [u8; 64],
    /// 使用者手動指定走 Brewtendo 的額外遊戲 Title ID 名單（例如特定同人私服支援作品）
    brewtendo_overrides: [u64; 16],
}

impl Default for PrivateServerRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivateServerRouter {
    /// 開機預設啟用 `SmartDual`（Pretendo + Brewtendo 雙私服共存分流）
    pub const fn new() -> Self {
        Self {
            policy: RoutingPolicy::SmartDual,
            custom_host_len: 0,
            override_count: 0,
            custom_host: [0; 64],
            brewtendo_overrides: [0; 16],
        }
    }

    /// 將某款遊戲加入 Brewtendo 優先名單
    pub fn add_brewtendo_title_override(&mut self, title_id: u64) -> bool {
        let count = self.override_count as usize;
        if count >= self.brewtendo_overrides.len() {
            return false;
        }
        if !self.is_brewtendo_overridden(title_id) {
            self.brewtendo_overrides[count] = title_id;
            self.override_count += 1;
        }
        true
    }

    #[inline]
    pub fn is_brewtendo_overridden(&self, title_id: u64) -> bool {
        let mut i = 0;
        let count = self.override_count as usize;
        while i < count {
            if self.brewtendo_overrides[i] == title_id {
                return true;
            }
            i += 1;
        }
        false
    }

    /// 設定自架私服網域（可搭配 `os-ime` 在系統設定直接輸入）
    pub fn set_custom_host(&mut self, host: &str) -> bool {
        let b = host.as_bytes();
        if b.is_empty() || b.len() > self.custom_host.len() {
            return false;
        }
        self.custom_host[..b.len()].copy_from_slice(b);
        self.custom_host_len = b.len() as u8;
        true
    }

    #[inline]
    pub fn custom_host(&self) -> Option<&str> {
        if self.custom_host_len == 0 {
            None
        } else {
            core::str::from_utf8(&self.custom_host[..self.custom_host_len as usize]).ok()
        }
    }

    /// 根據即將啟動的 `title_id` 決定本次執行的網路設定與隔離帳號槽位
    pub fn resolve_for_title(&self, title_id: u64) -> EndpointConfig<'_> {
        match self.policy {
            RoutingPolicy::SmartDual => {
                if brewtendo_titles::prefers_brewtendo(title_id)
                    || self.is_brewtendo_overridden(title_id)
                {
                    BREWTENDO_CONFIG
                } else {
                    PRETENDO_CONFIG
                }
            }
            RoutingPolicy::ForcePretendo => PRETENDO_CONFIG,
            RoutingPolicy::ForceBrewtendo => BREWTENDO_CONFIG,
            RoutingPolicy::CustomServer => {
                let host = self.custom_host().unwrap_or("127.0.0.1");
                EndpointConfig {
                    backend: NetworkBackend::Custom,
                    account_slot: AccountSlot::BrewtendoAxiom,
                    conntest_host: host,
                    nasc_url: host,
                    account_url: host,
                    proxy_host_port: None,
                    bypass_nintendo_root_ca: true,
                }
            }
            RoutingPolicy::OfflineStock => STOCK_OFFLINE_CONFIG,
        }
    }
}

/// 在 Sysmodule `.code` 記憶體區段中安全地原地替換 Null-terminated ASCII 網址
///
/// 規則：`replacement.len()` 必須 `<= original.len()`，多餘空間以 `\0` 填滿，
/// 確保絕對不會改變 ARM 執行檔後續常數與函式的記憶體位移！
/// 採用首字元快速跳躍搜尋，避免在數百 KB 的 `.code` 區段逐位元組切片比對。
pub fn patch_ascii_endpoint_in_place(
    code_buf: &mut [u8],
    original_nul_str: &[u8],
    replacement: &[u8],
) -> usize {
    let pat_len = original_nul_str.len();
    if pat_len == 0 || replacement.len() > pat_len || code_buf.len() < pat_len {
        return 0;
    }

    let first_byte = original_nul_str[0];
    let limit = code_buf.len() - pat_len + 1;
    let mut patched_count = 0;
    let mut i = 0;

    while i < limit {
        let Some(rel) = code_buf[i..limit].iter().position(|&b| b == first_byte) else {
            break;
        };
        i += rel;
        if &code_buf[i..i + pat_len] == original_nul_str {
            let rlen = replacement.len();
            code_buf[i..i + rlen].copy_from_slice(replacement);
            // 剩餘空間補 0，維持 C string 結尾與原始區段長度對齊
            code_buf[i + rlen..i + pat_len].fill(0);
            patched_count += 1;
            i += pat_len;
        } else {
            i += 1;
        }
    }

    patched_count
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginError {
    EmptyUsername,
    EmptyPassword,
    TooLong,
    InvalidSlot,
}

/// 單一私服槽位帳號登入狀態（嚴格隔離 Slot 2 Pretendo 與 Slot 3 Brewtendo，緊湊記憶體佈局）
#[derive(Clone, Debug)]
pub struct PrivateServerAccount {
    pub token_hash: u64,
    pub account_id: [u8; 32],
    pub account_id_len: u8,
    pub slot: AccountSlot,
    pub logged_in: bool,
}

impl PrivateServerAccount {
    pub const fn empty(slot: AccountSlot) -> Self {
        Self {
            token_hash: 0,
            account_id: [0u8; 32],
            account_id_len: 0,
            slot,
            logged_in: false,
        }
    }

    #[inline]
    pub fn id_str(&self) -> &str {
        core::str::from_utf8(&self.account_id[..self.account_id_len as usize]).unwrap_or("")
    }

    pub fn login(&mut self, username: &str, password: &str) -> Result<(), LoginError> {
        let u = username.trim();
        if u.is_empty() {
            return Err(LoginError::EmptyUsername);
        }
        if password.is_empty() {
            return Err(LoginError::EmptyPassword);
        }
        if u.len() > self.account_id.len() {
            return Err(LoginError::TooLong);
        }
        self.account_id[..u.len()].copy_from_slice(u.as_bytes());
        self.account_id[u.len()..].fill(0);
        self.account_id_len = u.len() as u8;
        // FNV-1a 64-bit session token digest (不保留明文密碼於常駐記憶體)
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in u.bytes().chain(password.bytes()) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.token_hash = h;
        self.logged_in = true;
        Ok(())
    }

    pub fn logout(&mut self) {
        self.logged_in = false;
        self.token_hash = 0;
    }
}

/// 星雙系統用戶名稱與雙私服登入管理員 (`#![no_std]`)
#[derive(Clone, Debug)]
pub struct AccountManager {
    pub pretendo_slot2: PrivateServerAccount,
    pub brewtendo_slot3: PrivateServerAccount,
    pub display_name: [u8; 48],
    pub display_name_len: u8,
}

impl Default for AccountManager {
    fn default() -> Self {
        Self::new("星雙玩家")
    }
}

impl AccountManager {
    pub fn new(initial_name: &str) -> Self {
        let mut mgr = Self {
            pretendo_slot2: PrivateServerAccount::empty(AccountSlot::PretendoPnid),
            brewtendo_slot3: PrivateServerAccount::empty(AccountSlot::BrewtendoAxiom),
            display_name: [0u8; 48],
            display_name_len: 0,
        };
        let _ = mgr.set_display_name(initial_name);
        mgr
    }

    #[inline]
    pub fn display_name_str(&self) -> &str {
        core::str::from_utf8(&self.display_name[..self.display_name_len as usize]).unwrap_or("玩家")
    }

    pub fn set_display_name(&mut self, name: &str) -> Result<(), LoginError> {
        let n = name.trim();
        if n.is_empty() {
            return Err(LoginError::EmptyUsername);
        }
        if n.len() > self.display_name.len() {
            return Err(LoginError::TooLong);
        }
        self.display_name[..n.len()].copy_from_slice(n.as_bytes());
        self.display_name[n.len()..].fill(0);
        self.display_name_len = n.len() as u8;
        Ok(())
    }

    pub fn login_slot(
        &mut self,
        slot: AccountSlot,
        account_id: &str,
        password: &str,
    ) -> Result<(), LoginError> {
        match slot {
            AccountSlot::PretendoPnid => self.pretendo_slot2.login(account_id, password),
            AccountSlot::BrewtendoAxiom => self.brewtendo_slot3.login(account_id, password),
            AccountSlot::NintendoOfficial => Err(LoginError::InvalidSlot),
        }
    }

    pub fn logout_slot(&mut self, slot: AccountSlot) {
        match slot {
            AccountSlot::PretendoPnid => self.pretendo_slot2.logout(),
            AccountSlot::BrewtendoAxiom => self.brewtendo_slot3.logout(),
            AccountSlot::NintendoOfficial => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_dual_isolates_pretendo_and_brewtendo_accounts() {
        let router = PrivateServerRouter::new();

        // 《瑪利歐賽車 7》(0004000000030800) -> 自動走 Pretendo + Slot 2 (PNID)
        let mk7_cfg = router.resolve_for_title(0x0004_0000_0003_0800);
        assert_eq!(mk7_cfg.backend, NetworkBackend::Pretendo);
        assert_eq!(mk7_cfg.account_slot, AccountSlot::PretendoPnid);

        // 開啟 Nintendo eShop (日版 0004001000020900) -> 自動隔離切換至 Brewtendo + Slot 3 (Axiom)
        let eshop_cfg = router.resolve_for_title(brewtendo_titles::ESHOP_JPN);
        assert_eq!(eshop_cfg.backend, NetworkBackend::Brewtendo);
        assert_eq!(eshop_cfg.account_slot, AccountSlot::BrewtendoAxiom);
        assert!(eshop_cfg.proxy_host_port.is_some());

        // 開啟徽章夾娃娃機 Badge Arcade -> 自動走 Brewtendo + Slot 3
        let badge_cfg = router.resolve_for_title(brewtendo_titles::BADGE_ARCADE_USA);
        assert_eq!(badge_cfg.backend, NetworkBackend::Brewtendo);
        assert_eq!(badge_cfg.account_slot, AccountSlot::BrewtendoAxiom);
    }

    #[test]
    fn in_memory_sysmodule_url_patch_preserves_offsets() {
        // 模擬 friends / ac sysmodule .rodata 區段
        let mut fake_rodata = *b"HEAD\0https://nasc.nintendowifi.net/ac\0TAIL_MARKER";
        let orig = b"https://nasc.nintendowifi.net/ac";
        let repl = b"https://nasc.pretendo.cc/ac";

        let count = patch_ascii_endpoint_in_place(&mut fake_rodata, orig, repl);
        assert_eq!(count, 1);
        // TAIL_MARKER 位移必須完全不變
        assert_eq!(&fake_rodata[fake_rodata.len() - 11..], b"TAIL_MARKER");
        assert_eq!(&fake_rodata[5..5 + repl.len()], repl);
        assert_eq!(fake_rodata[5 + repl.len()], 0);
    }

    #[test]
    fn account_manager_supports_username_and_dual_server_login() {
        let mut mgr = AccountManager::new("小智");
        assert_eq!(mgr.display_name_str(), "小智");
        assert!(!mgr.pretendo_slot2.logged_in);
        assert!(!mgr.brewtendo_slot3.logged_in);

        mgr.login_slot(AccountSlot::PretendoPnid, "pnid_taiwan", "pass123")
            .unwrap();
        mgr.login_slot(AccountSlot::BrewtendoAxiom, "axiom_shop", "pass456")
            .unwrap();

        assert!(mgr.pretendo_slot2.logged_in);
        assert_eq!(mgr.pretendo_slot2.id_str(), "pnid_taiwan");
        assert!(mgr.brewtendo_slot3.logged_in);
        assert_eq!(mgr.brewtendo_slot3.id_str(), "axiom_shop");

        mgr.logout_slot(AccountSlot::PretendoPnid);
        assert!(!mgr.pretendo_slot2.logged_in);
        assert!(mgr.brewtendo_slot3.logged_in);
    }
}
