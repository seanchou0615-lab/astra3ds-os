#![cfg_attr(target_arch = "arm", no_std)]
#![cfg_attr(target_arch = "arm", no_main)]

//! `os-3dsx`: 星雙系統 Astra3DS OS v2.0 Homebrew Launcher (`.3dsx`) 版
//!
//! 透過 `3dsxtool` 封裝為標準 `.3dsx` 與 `.smdh` 資訊檔，放入 `SD:/3ds/Astra3DS-OS/`
//! 即可直接從原廠系統的 Homebrew Launcher 開啟執行。

#[cfg(target_arch = "arm")]
core::arch::global_asm!(
    ".section .init, \"ax\"",
    ".global _start",
    "_start:",
    "  bl kmain_3dsx",
    "  svc 0x09", // svcExitProcess
    "1: b 1b",
);

#[cfg(target_arch = "arm")]
#[no_mangle]
#[allow(static_mut_refs)]
pub unsafe extern "C" fn kmain_3dsx() {
    use os_firm::audio::render_bgm_pcm16;
    use os_firm::desktop::{BareMetalDesktop, DesktopAction};
    use os_firm::{PadKeys, ScreenKind};

    // 在 3DSX Userland 中透過靜態雙螢幕緩衝區預覽與 BGM 音訊合成測試
    // （實機 Gsp/Hid/Csnd 服務可透過 os-loader IPC 呼叫）
    static mut TOP_L: [u8; ScreenKind::Top.framebuffer_bytes()] =
        [0u8; ScreenKind::Top.framebuffer_bytes()];
    static mut TOP_R: [u8; ScreenKind::Top.framebuffer_bytes()] =
        [0u8; ScreenKind::Top.framebuffer_bytes()];
    static mut BOT: [u8; ScreenKind::Bottom.framebuffer_bytes()] =
        [0u8; ScreenKind::Bottom.framebuffer_bytes()];
    static mut AUDIO_BUF: [i16; 512] = [0i16; 512];

    let mut desk = BareMetalDesktop::new();
    desk.render_top_stereo(&mut TOP_L, Some(&mut TOP_R));
    desk.render_bottom(&mut BOT);
    render_bgm_pcm16(22050, 0, &mut AUDIO_BUF, 80);

    let _ = desk.handle_keys(PadKeys(PadKeys::START));
    let _ = DesktopAction::None;
}

#[cfg(target_arch = "arm")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe {
            core::arch::asm!("svc 0x09"); // svcExitProcess
        }
    }
}

#[cfg(not(target_arch = "arm"))]
fn main() {
    println!("Astra3DS OS v2.0 .3dsx target (compile with armv6k-nintendo-3ds + 3dsxtool)");
}
