#![cfg_attr(target_arch = "arm", no_std)]
#![cfg_attr(target_arch = "arm", no_main)]

//! 3DS ARM946E-S 裸機 `.firm` 實機開機執行檔進入點 (`0x08006000`)
//! - 當交叉編譯至 `armv5te-none-eabi` 時，內嵌 `arch_arm.s` 的 `_start_arm9` 組語並編出純裸機核心。
//! - 在 x86_64 主機執行 `cargo test` 時提供空殼 `main` 保持全工作區相容。

#[cfg(target_arch = "arm")]
core::arch::global_asm!(include_str!("../arch_arm.s"));

#[cfg(target_arch = "arm")]
#[no_mangle]
pub unsafe extern "C" fn kmain_arm9(argc: usize, argv: *const *const u8) -> ! {
    use os_firm::{mmio, run_arm9_boot_menu_loop, B9sFramebuffers};

    // 若 boot9strap / Luma Chainloader 傳入 `argc >= 2`，優先使用 argv[1] 的 Framebuffer 結構
    let (top_ptr, bot_ptr) = if argc >= 2 && !argv.is_null() {
        let fb_struct_ptr = *argv.add(1) as *const B9sFramebuffers;
        if !fb_struct_ptr.is_null() {
            let fbs = &*fb_struct_ptr;
            (fbs.top_left, fbs.bottom)
        } else {
            (
                mmio::TOP_FB_DEFAULT as *mut u8,
                mmio::BOTTOM_FB_DEFAULT as *mut u8,
            )
        }
    } else {
        (
            mmio::TOP_FB_DEFAULT as *mut u8,
            mmio::BOTTOM_FB_DEFAULT as *mut u8,
        )
    };

    let _chosen_mode = run_arm9_boot_menu_loop(top_ptr, bot_ptr);

    // 選定啟動模式後進入待命（後續由 SDMMC 載入修補後之 NATIVE_FIRM 並寫入開機旗標跳轉）
    loop {
        core::arch::asm!("mcr p15, 0, {z}, c7, c0, 4", z = in(reg) 0u32);
    }
}

#[cfg(target_arch = "arm")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe {
            core::arch::asm!("mcr p15, 0, {z}, c7, c0, 4", z = in(reg) 0u32);
        }
    }
}

#[cfg(not(target_arch = "arm"))]
fn main() {
    println!("arm9_firm target stub (cross-compile with --target armv5te-none-eabi for 3DS ARM9)");
}
