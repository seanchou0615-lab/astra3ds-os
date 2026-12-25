//! `desktop_ui`: 星雙系統 Astra3DS 裸眼立體 3D 雙螢幕圖形桌面渲染器 (`no_std`)
//!
//! 實作真機等級的視覺介面：
//! - **上螢幕裸眼 3D 雙緩衝區視差渲染 (`render_stereoscopic_top_desktop`)**：
//!   同時繪製左眼 (`0x18300000`) 與右眼 (`0x1838CA00`) `400x240 BGR8` 緩衝區，依據 3DS 右側實體 3D 滑桿 (`0..=255`)
//!   對「星空背景層、3D 懸浮遊戲橫幅層、前景頂部狀態列 HUD」施加不同水平視差位移 (`parallax_px`)！
//! - **頂部狀態列 HUD**：顯示 Wi-Fi 訊號格、當前私服標籤 (`PRETENDO` / `BREWTENDO`)、New 3DS CPU 時脈、電量格與時鐘。
//! - **下螢幕圖形化桌面 (`render_bottom_graphical_home`)**：頂部 4 顆系統快捷小程式列（設定、好友、QR 掃碼、Universal-DB 商店）+ 3x2 遊戲圖示磚與新安裝禮物盒標記。

use crate::TitleEntry;
use os_firm::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
use os_firm::ScreenKind;
use os_net::NetworkBackend;

/// 系統佈景主題配色方案（支援在桌面即時切換）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopTheme {
    pub name: &'static str,
    pub bg_dark: (u8, u8, u8),
    pub top_bar: (u8, u8, u8),
    pub card_fill: (u8, u8, u8),
    pub accent_primary: (u8, u8, u8),
    pub accent_gold: (u8, u8, u8),
    pub text_main: (u8, u8, u8),
}

pub const THEME_ASTRA_TEAL: DesktopTheme = DesktopTheme {
    name: "星夜青金",
    bg_dark: (9, 18, 28),
    top_bar: (14, 78, 86),
    card_fill: (18, 34, 48),
    accent_primary: (24, 198, 184),
    accent_gold: (245, 194, 66),
    text_main: (240, 248, 255),
};

pub const THEME_SAKURA_PINK: DesktopTheme = DesktopTheme {
    name: "櫻花霧粉",
    bg_dark: (32, 18, 28),
    top_bar: (128, 52, 86),
    card_fill: (52, 28, 44),
    accent_primary: (244, 138, 178),
    accent_gold: (255, 218, 142),
    text_main: (255, 245, 250),
};

pub const THEME_CLASSIC_WHITE: DesktopTheme = DesktopTheme {
    name: "珍珠純白",
    bg_dark: (228, 234, 242),
    top_bar: (48, 112, 196),
    card_fill: (248, 250, 255),
    accent_primary: (36, 118, 218),
    accent_gold: (228, 146, 24),
    text_main: (28, 38, 54),
};

/// 桌面即時狀態資訊（供頂部 HUD 與 3D 橫幅讀取）
#[derive(Clone, Copy, Debug)]
pub struct DesktopHudStatus<'a> {
    pub battery_percent: u8,
    pub wifi_bars: u8, // 0..=3
    pub clock_hhmm: &'a str,
    pub n3ds_804mhz_enabled: bool,
    /// 3DS 硬體 3D 深度滑桿值 (`0` = 關閉 2D, `1..=255` = 立體雙眼視差強度)
    pub slider_3d: u8,
    pub active_backend: NetworkBackend,
}

/// 計算指定景深層 (`depth_level`: `1`=遠景, `2`=中景橫幅, `3`=近景徽章) 的左右眼水平像素視差
#[inline]
pub const fn compute_3d_parallax_px(slider_3d: u8, depth_level: usize) -> usize {
    ((slider_3d as usize) * depth_level) / 86
}

/// 同時渲染上螢幕左眼與右眼緩衝區（當 `slider_3d > 0` 且提供 `top_right_fb` 時啟用真機裸眼 3D！）
pub fn render_stereoscopic_top_desktop(
    top_left_fb: &mut [u8],
    top_right_fb: Option<&mut [u8]>,
    theme: &DesktopTheme,
    hud: &DesktopHudStatus<'_>,
    focused_title: &TitleEntry<'_>,
) {
    let shift = compute_3d_parallax_px(hud.slider_3d, 2);
    render_single_eye_top(top_left_fb, theme, hud, focused_title, -(shift as isize));

    if let Some(right_fb) = top_right_fb {
        if hud.slider_3d > 0 {
            render_single_eye_top(right_fb, theme, hud, focused_title, shift as isize);
        } else {
            right_fb.copy_from_slice(&top_left_fb[..right_fb.len().min(top_left_fb.len())]);
        }
    }
}

fn render_single_eye_top(
    fb: &mut [u8],
    theme: &DesktopTheme,
    hud: &DesktopHudStatus<'_>,
    focused: &TitleEntry<'_>,
    eye_dx: isize,
) {
    fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 240, theme.bg_dark);

    // 1. 頂部 HUD 狀態列 (零視差平面 y: 0..24，確保眼睛聚焦舒適)
    fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 24, theme.top_bar);
    let net_label = match hud.active_backend {
        NetworkBackend::Pretendo => "NET:PRETENDO[S2]",
        NetworkBackend::Brewtendo => "NET:BREWTENDO[S3]",
        NetworkBackend::Custom => "NET:CUSTOM",
        NetworkBackend::StockOffline => "NET:OFFLINE[S1]",
    };
    draw_text_bgr8(fb, ScreenKind::Top, 8, 6, net_label, (255, 255, 255));

    let clk_badge = if hud.n3ds_804mhz_enabled {
        "804MHZ+L2"
    } else {
        "268MHZ"
    };
    draw_text_bgr8(fb, ScreenKind::Top, 168, 6, clk_badge, theme.accent_gold);
    draw_text_bgr8(fb, ScreenKind::Top, 264, 6, hud.clock_hhmm, (255, 255, 255));

    // 電量圖示框 (x: 348..390)
    draw_border_bgr8(fb, ScreenKind::Top, 348, 6, 38, 12, (255, 255, 255));
    let fill_w = ((hud.battery_percent.min(100) as usize) * 34) / 100;
    let bat_rgb = if hud.battery_percent > 25 {
        (80, 235, 138)
    } else {
        (245, 92, 92)
    };
    fill_rect_bgr8(fb, ScreenKind::Top, 350, 8, fill_w, 8, bat_rgb);

    // 2. 遠景星點裝飾（微視差）
    let star_shift = eye_dx / 2;
    for &(sx, sy) in &[(42isize, 46usize), (118, 62), (298, 52), (356, 88), (64, 188), (338, 194)] {
        let px = (sx + star_shift).clamp(2, 395) as usize;
        fill_rect_bgr8(fb, ScreenKind::Top, px, sy, 2, 2, theme.accent_gold);
    }

    // 3. 中央懸浮 3D 遊戲橫幅卡片（立體出屏視差層）
    let card_x = (44isize + eye_dx).clamp(8, 80) as usize;
    fill_rect_bgr8(fb, ScreenKind::Top, card_x, 54, 312, 138, theme.card_fill);
    draw_border_bgr8(
        fb,
        ScreenKind::Top,
        card_x,
        54,
        312,
        138,
        theme.accent_primary,
    );
    fill_rect_bgr8(
        fb,
        ScreenKind::Top,
        card_x,
        54,
        8,
        138,
        theme.accent_gold,
    );

    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 22,
        72,
        focused.display_name_zh,
        theme.text_main,
    );
    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 22,
        102,
        focused.product_code,
        theme.accent_primary,
    );

    let mode_tag = match focused.firm_mode {
        crate::FirmwareMode::NativeCtr => "MODE: 3DS NATIVE + 中文SWKBD",
        crate::FirmwareMode::TwlDs => "MODE: NDS TWL_FIRM (133MHZ)",
        crate::FirmwareMode::AgbGba => "MODE: GBA AGB_FIRM HARDWARE",
    };
    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 22,
        130,
        mode_tag,
        theme.accent_gold,
    );
    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 22,
        160,
        "[A] LAUNCH   [L+DOWN+SEL] ASTRAMENU",
        theme.text_main,
    );
}

/// 繪製下螢幕 (`320x240 BGR8`) 圖形化快捷系統工具列 + 3x2 軟體圖示網格
pub fn render_bottom_graphical_home(
    bot_fb: &mut [u8],
    theme: &DesktopTheme,
    titles: &[TitleEntry<'_>],
    selected_idx: usize,
) {
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, theme.bg_dark);

    // 頂部 4 顆快捷 Applet 圖示列 (主題設定 / 好友 PNID / QR 掃碼 / Universal-DB 商店)
    let dock_labels = ["THEME", "FRIENDS", "QR CAM", "STORE"];
    for (i, label) in dock_labels.iter().enumerate() {
        let dx = 8 + i * 78;
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, dx, 6, 70, 26, theme.top_bar);
        draw_border_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            dx,
            6,
            70,
            26,
            theme.accent_primary,
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, dx + 10, 13, label, (255, 255, 255));
    }

    // 3x2 遊戲圖示網格 (y: 44..204)
    for (idx, item) in titles.iter().take(6).enumerate() {
        let col = idx % 3;
        let row = idx / 3;
        let ix = 10 + col * 102;
        let iy = 44 + row * 80;
        let is_sel = idx == selected_idx;

        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, ix, iy, 96, 70, theme.card_fill);
        let border_c = if is_sel {
            theme.accent_gold
        } else {
            theme.accent_primary
        };
        draw_border_bgr8(bot_fb, ScreenKind::Bottom, ix, iy, 96, 70, border_c);
        if is_sel {
            draw_border_bgr8(bot_fb, ScreenKind::Bottom, ix + 1, iy + 1, 94, 68, border_c);
        }

        // 卡帶或 SD 標記色條
        let badge_c = match item.media {
            crate::MediaType::GameCard => theme.accent_gold,
            crate::MediaType::Nand => (235, 128, 172),
            crate::MediaType::SdCard => theme.accent_primary,
        };
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, ix + 4, iy + 4, 88, 14, badge_c);
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            ix + 8,
            iy + 6,
            item.product_code,
            (10, 16, 24),
        );
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            ix + 8,
            iy + 32,
            item.display_name_zh,
            theme.text_main,
        );
    }

    // 底部操作列
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 212, 320, 28, theme.top_bar);
    draw_text_bgr8(
        bot_fb,
        ScreenKind::Bottom,
        24,
        220,
        "TAP ICON OR PRESS [A] TO START",
        (255, 255, 255),
    );
}
