#![cfg_attr(target_arch = "arm", no_std)]
#![cfg_attr(target_arch = "arm", no_main)]

//! 3DS ARM946E-S 裸機 `.firm` 實機開機執行檔進入點 (`0x08006000`)
//! - 整合雙螢幕開機選單 + 裸眼 3D 桌面 + SPI3 觸控驅動 + SDMMC/FAT32 `.firm` 鏈式載入器

#[cfg(target_arch = "arm")]
core::arch::global_asm!(include_str!("../arch_arm.s"));

#[cfg(target_arch = "arm")]
#[no_mangle]
pub unsafe extern "C" fn kmain_arm9(argc: usize, argv: *const *const u8) -> ! {
    use os_firm::chainload::{execute_loaded_firm, load_firm_from_sd, load_firm_from_volume};
    use os_firm::fatfs::Fat32Volume;
    use os_firm::font::{draw_text_bgr8, fill_rect_bgr8};
    use os_firm::sdmmc::Arm9Sdmmc;
    use os_firm::{mmio, run_arm9_boot_menu_loop, B9sFramebuffers, PadKeys, ScreenKind};

    let (top_left, top_right, bot_ptr) = if argc >= 2 && !argv.is_null() {
        let fb_struct_ptr = *argv.add(1) as *const B9sFramebuffers;
        if !fb_struct_ptr.is_null() {
            let fbs = &*fb_struct_ptr;
            (fbs.top_left, fbs.top_right, fbs.bottom)
        } else {
            (
                mmio::TOP_FB_DEFAULT as *mut u8,
                core::ptr::null_mut(),
                mmio::BOTTOM_FB_DEFAULT as *mut u8,
            )
        }
    } else {
        (
            mmio::TOP_FB_DEFAULT as *mut u8,
            core::ptr::null_mut(),
            mmio::BOTTOM_FB_DEFAULT as *mut u8,
        )
    };

    let mut sd = Arm9Sdmmc::new();
    let mut cfg_probe = [0u8; 16];
    let mounted_vol = Fat32Volume::mount(&mut sd).ok();
    let has_oobe_cfg = mounted_vol
        .as_ref()
        .and_then(|vol| vol.read_file(&mut sd, "/rust3ds/oobe_done.cfg", &mut cfg_probe).ok())
        .is_some();
    let force_oobe = PadKeys::from_raw_reg(core::ptr::read_volatile(mmio::HID_PAD_REG as *const u16))
        .is_pressed(PadKeys::SELECT);

    let chosen_mode = run_arm9_boot_menu_loop(top_left, top_right, bot_ptr, !has_oobe_cfg || force_oobe);

    // 使用 FCRAM 暫存區 (0x2100_0000, 4 MB) 從已掛載的 FAT32 分區直接批次讀取 /luma/native.firm 或 /boot.firm
    let firm_scratch = core::slice::from_raw_parts_mut(0x2100_0000 as *mut u8, 4 * 1024 * 1024);
    let paths = ["/luma/native.firm", "/astra/native.firm", "/boot.firm"];

    let load_res = match &mounted_vol {
        Some(vol) => load_firm_from_volume(vol, &mut sd, &paths, firm_scratch),
        None => load_firm_from_sd(&mut sd, &paths, firm_scratch),
    };
    match load_res {
        Ok((len, _, _, _)) => {
            execute_loaded_firm(&firm_scratch[..len], chosen_mode, true);
        }
        Err(_) => {
            let bot_fb =
                core::slice::from_raw_parts_mut(bot_ptr, ScreenKind::Bottom.framebuffer_bytes());
            fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 10, 196, 300, 36, (90, 18, 24));
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                16,
                204,
                "SD ERR: NO /boot.firm FOUND",
                (255, 210, 190),
            );
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                16,
                218,
                "PLEASE PUT LUMA boot.firm ON SD",
                (255, 235, 220),
            );
        }
    }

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
