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
    use os_firm::game::StarfighterGame;
    use os_firm::{PadKeys, ScreenKind};

    // 針對 Old 3DS 64MB 緊湊記憶體優化：單一上螢幕緩衝區複用，直接省下 288 KB (.bss 減少 35%)
    static mut TOP_FB: [u8; ScreenKind::Top.framebuffer_bytes()] =
        [0u8; ScreenKind::Top.framebuffer_bytes()];
    static mut BOT: [u8; ScreenKind::Bottom.framebuffer_bytes()] =
        [0u8; ScreenKind::Bottom.framebuffer_bytes()];
    static mut AUDIO_BUF: [i16; 512] = [0i16; 512];

    let mut desk = BareMetalDesktop::new();
    let mut game = StarfighterGame::new();
    desk.render_top_stereo(&mut TOP_FB, None);
    desk.render_bottom(&mut BOT);
    let _ = game.tick(PadKeys(PadKeys::A), None);
    game.render_top_stereo(&mut TOP_FB, None, desk.slider_3d);
    game.render_bottom(&mut BOT);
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
