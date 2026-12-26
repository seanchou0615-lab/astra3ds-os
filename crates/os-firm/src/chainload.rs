//! `chainload`: 真機 `.firm` 鏈式載入器與開機信箱 (`#![no_std]`)
//!
//! 從 SD 卡透過 [`crate::sdmmc::BlockDevice`] + [`crate::fatfs::Fat32Volume`] 讀取目標 `.firm`
//! （例如 `/boot.firm` 或 `/luma/native.firm`），驗證 512-byte [`FirmHeader`] 後：
//! 1. 將 `BootSelection`（雙私服政策與中文輸入設定）寫入 AXI WRAM 開機信箱 (`0x1FFF_FE00`)
//! 2. 將 `.firm` 各區段複製至目標記憶體位址 (`load_address`)
//! 3. 寫入 ARM11 進入點至 `0x1FFF_FFFC` 並清理快取後跳轉執行 `arm9_entry`

use crate::boot_menu::{validate_chainload_firm, BootSelection};
use crate::fatfs::{Fat32Volume, FsError};
use crate::sdmmc::BlockDevice;
#[cfg(target_arch = "arm")]
use crate::FirmHeader;

/// AXI WRAM 中的 Astra3DS 開機設定信箱位址
pub const ASTRA_MAILBOX_ADDR: u32 = 0x1FFF_FE00;
/// 3DS ARM11 喚醒進入點信箱位址 (B9S / Luma 標準)
pub const ARM11_ENTRY_MAILBOX: u32 = 0x1FFF_FFFC;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AstraBootMailbox {
    pub magic: [u8; 4], // b"AST2"
    pub selection: u8,
    pub chinese_ime_enabled: u8,
    pub region_free: u8,
    pub n3ds_overclock: u8,
}

impl AstraBootMailbox {
    pub const fn new(selection: BootSelection, n3ds_overclock: bool) -> Self {
        let sel_code = match selection {
            BootSelection::BootSmartDual => 0,
            BootSelection::BootForcePretendo => 1,
            BootSelection::BootForceBrewtendo => 2,
            BootSelection::BootOfflineStock => 3,
            BootSelection::EnterDesktop3d => 4,
            BootSelection::RebootConsole => 5,
            BootSelection::PowerOffConsole => 6,
        };
        Self {
            magic: *b"AST2",
            selection: sel_code,
            chinese_ime_enabled: 1,
            region_free: 1,
            n3ds_overclock: if n3ds_overclock { 1 } else { 0 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainloadError {
    Fs(FsError),
    InvalidFirm(&'static str),
}

impl From<FsError> for ChainloadError {
    fn from(e: FsError) -> Self {
        Self::Fs(e)
    }
}

/// 從已掛載的 [`Fat32Volume`] 解析並驗證 `.firm` 映像（免除重複掛載 MBR/VBR 的磁區讀取）
pub fn load_firm_from_volume<D: BlockDevice>(
    vol: &Fat32Volume,
    dev: &mut D,
    candidate_paths: &[&str],
    firm_buf: &mut [u8],
) -> Result<(usize, u32, u32, usize), ChainloadError> {
    let mut loaded_len = 0usize;
    let mut last_err = FsError::NotFound;

    for &path in candidate_paths {
        match vol.read_file(dev, path, firm_buf) {
            Ok(n) => {
                loaded_len = n;
                break;
            }
            Err(e) => last_err = e,
        }
    }
    if loaded_len == 0 {
        return Err(ChainloadError::Fs(last_err));
    }

    let (arm9_entry, arm11_entry, sections) =
        validate_chainload_firm(&firm_buf[..loaded_len]).map_err(ChainloadError::InvalidFirm)?;
    Ok((loaded_len, arm9_entry, arm11_entry, sections))
}

/// 解析並驗證 `.firm` 映像資訊，回傳 `(loaded_len, arm9_entry, arm11_entry, active_sections)`
pub fn load_firm_from_sd<D: BlockDevice>(
    dev: &mut D,
    candidate_paths: &[&str],
    firm_buf: &mut [u8],
) -> Result<(usize, u32, u32, usize), ChainloadError> {
    let vol = Fat32Volume::mount(dev)?;
    load_firm_from_volume(&vol, dev, candidate_paths, firm_buf)
}

/// 將已驗證的 `.firm` 區段寫入目標實體記憶體並跳轉進入原廠 Horizon / Luma 核心
///
/// # Safety
/// 僅限於 ARM9 實機環境呼叫，會覆寫目標位址記憶體並永不返回。
#[cfg(target_arch = "arm")]
pub unsafe fn execute_loaded_firm(
    firm_bytes: &[u8],
    selection: BootSelection,
    n3ds_overclock: bool,
) -> ! {
    let hdr = &*(firm_bytes.as_ptr() as *const FirmHeader);

    // 1. 寫入 Astra3DS 開機設定信箱
    let mailbox = AstraBootMailbox::new(selection, n3ds_overclock);
    core::ptr::write_volatile(ASTRA_MAILBOX_ADDR as *mut AstraBootMailbox, mailbox);

    // 2. 複製所有有效 .firm 區段到目標 load_address
    for sec in &hdr.sections {
        if sec.byte_size == 0 {
            continue;
        }
        let src = firm_bytes
            .as_ptr()
            .add(sec.byte_offset as usize);
        let dst = sec.load_address as *mut u8;
        core::ptr::copy_nonoverlapping(src, dst, sec.byte_size as usize);
    }

    // 3. 寫入 ARM11 進入點
    if hdr.arm11_entry != 0 {
        core::ptr::write_volatile(ARM11_ENTRY_MAILBOX as *mut u32, hdr.arm11_entry);
    }

    // 4. 清理 ARM946E-S D-Cache / I-Cache 並跳轉 arm9_entry(0, NULL)
    let entry: extern "C" fn(usize, *const *const u8) -> ! = core::mem::transmute(hdr.arm9_entry as usize);
    core::arch::asm!(
        "mcr p15, 0, {z}, c7, c10, 4", // Drain write buffer
        "mcr p15, 0, {z}, c7, c5, 0",  // Invalidate I-cache
        z = in(reg) 0u32
    );
    entry(0, core::ptr::null());
}
