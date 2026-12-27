//! `desktop_ui`: 星雙系統 Astra3DS 裸眼立體 3D 雙螢幕圖形桌面渲染器 (`no_std`)
//!
//! 實作真機等級的視覺介面：
//! - **上螢幕裸眼 3D 雙緩衝區視差渲染 (`render_stereoscopic_top_desktop`)**：
//!   同時繪製左眼 (`0x18300000`) 與右眼 (`0x1838CA00`) `400x240 BGR8` 緩衝區，依據 3DS 右側實體 3D 滑桿 (`0..=255`)
//!   對「星空背景層、3D 懸浮遊戲橫幅層、前景頂部狀態列 HUD」施加不同水平視差位移 (`parallax_px`)！
//! - **頂部狀態列 HUD**：顯示 Wi-Fi 訊號格、當前私服標籤 (`PRETENDO` / `BREWTENDO`)、New 3DS CPU 時脈、電量格與時鐘。
//! - **下螢幕圖形化桌面 (`render_bottom_graphical_home`)**：頂部 4 顆系統快捷小程式列（設定、好友、QR 掃碼、Universal-DB 商店）+ 3x2 遊戲圖示磚與新安裝禮物盒標記。

use crate::TitleEntry;
use os_firm::font::{draw_text_bgr8, fill_bevel_card_bgr8, fill_rect_bgr8};
use os_firm::ScreenKind;
use os_net::NetworkBackend;

/// 系統佈景主題配色方案（支援在桌面即時切換）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopTheme {
    pub name: &'static str,
    pub bg_dark: (u8, u8, u8),
    pub top_bar: (u8, u8, u8),
    pub card_fill: (u8, u8, u8),
    pub card_border: (u8, u8, u8),
    pub accent_primary: (u8, u8, u8),
    pub accent_gold: (u8, u8, u8),
    pub text_main: (u8, u8, u8),
}

pub const THEME_ASTRA_TEAL: DesktopTheme = DesktopTheme {
    name: "PS2 經典星雲",
    bg_dark: (4, 9, 24),
    top_bar: (10, 20, 46),
    card_fill: (11, 24, 54),
    card_border: (36, 66, 122),
    accent_primary: (122, 184, 255),
    accent_gold: (212, 230, 255),
    text_main: (242, 246, 255),
};

pub const THEME_SAKURA_PINK: DesktopTheme = DesktopTheme {
    name: "櫻花和風",
    bg_dark: (252, 246, 248),
    top_bar: (255, 255, 255),
    card_fill: (255, 255, 255),
    card_border: (238, 214, 224),
    accent_primary: (217, 107, 148),
    accent_gold: (136, 68, 96),
    text_main: (61, 36, 47),
};

pub const THEME_CLASSIC_WHITE: DesktopTheme = DesktopTheme {
    name: "極簡純白",
    bg_dark: (241, 245, 249),
    top_bar: (255, 255, 255),
    card_fill: (255, 255, 255),
    card_border: (203, 213, 225),
    accent_primary: (37, 99, 235),
    accent_gold: (15, 23, 42),
    text_main: (30, 41, 59),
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
    fill_rect_bgr8(fb, ScreenKind::Top, 0, 23, 400, 1, theme.card_border);
    let net_label = match hud.active_backend {
        NetworkBackend::Pretendo => "PRETENDO [S2]",
        NetworkBackend::Brewtendo => "BREWTENDO [S3]",
        NetworkBackend::Custom => "CUSTOM SERVER",
        NetworkBackend::StockOffline => "OFFLINE [S1]",
    };
    draw_text_bgr8(fb, ScreenKind::Top, 10, 6, net_label, theme.accent_primary);

    let clk_badge = if hud.n3ds_804mhz_enabled {
        "804MHZ+L2"
    } else {
        "268MHZ"
    };
    draw_text_bgr8(fb, ScreenKind::Top, 168, 6, clk_badge, theme.accent_gold);
    draw_text_bgr8(fb, ScreenKind::Top, 264, 6, hud.clock_hhmm, theme.text_main);

    // 電量膠囊框 (x: 348..386)
    fill_bevel_card_bgr8(
        fb,
        ScreenKind::Top,
        348,
        6,
        38,
        12,
        theme.card_fill,
        theme.card_border,
    );
    let fill_w = ((hud.battery_percent.min(100) as usize) * 32) / 100;
    let bat_rgb = if hud.battery_percent > 25 {
        theme.accent_primary
    } else {
        (235, 92, 92)
    };
    fill_rect_bgr8(fb, ScreenKind::Top, 351, 9, fill_w, 6, bat_rgb);

    // 2. 遠景 PS2 星點水晶（微視差）
    let star_shift = -(eye_dx / 2);
    for &(sx, sy) in &[(42isize, 46usize), (118, 62), (298, 52), (356, 88), (64, 198), (338, 202)] {
        let px = (sx + star_shift).clamp(2, 394) as usize;
        fill_rect_bgr8(fb, ScreenKind::Top, px, sy, 3, 3, theme.card_border);
        fill_rect_bgr8(fb, ScreenKind::Top, px + 1, sy + 1, 1, 1, theme.accent_primary);
    }

    // 3. 中央懸浮 3D 圓角切角遊戲橫幅卡片
    let card_x = (44isize + eye_dx).clamp(8, 80) as usize;
    fill_bevel_card_bgr8(
        fb,
        ScreenKind::Top,
        card_x,
        52,
        312,
        140,
        theme.card_fill,
        theme.card_border,
    );
    fill_rect_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 12,
        68,
        3,
        108,
        theme.accent_primary,
    );

    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 26,
        70,
        focused.display_name_zh,
        theme.text_main,
    );
    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 26,
        100,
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
        card_x + 26,
        128,
        mode_tag,
        theme.accent_gold,
    );
    draw_text_bgr8(
        fb,
        ScreenKind::Top,
        card_x + 26,
        158,
        "[A] 開機啟動   [L+DOWN+SEL] 選單",
        theme.text_main,
    );
}

/// 繪製下螢幕 (`320x240 BGR8`) 圖形化快捷系統工具列 + 3x2 圓角切角軟體圖示網格
pub fn render_bottom_graphical_home(
    bot_fb: &mut [u8],
    theme: &DesktopTheme,
    titles: &[TitleEntry<'_>],
    selected_idx: usize,
) {
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, theme.bg_dark);

    // 頂部 4 顆快捷 Applet 圖示列
    let dock_labels = ["THEME", "FRIENDS", "QR CAM", "STORE"];
    for (i, label) in dock_labels.iter().enumerate() {
        let dx = 8 + i * 78;
        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            dx,
            6,
            70,
            24,
            theme.top_bar,
            theme.card_border,
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, dx + 10, 12, label, theme.text_main);
    }

    // 3x2 圓角切角遊戲圖示網格 (y: 44..204)
    for (idx, item) in titles.iter().take(6).enumerate() {
        let col = idx % 3;
        let row = idx / 3;
        let ix = 10 + col * 102;
        let iy = 42 + row * 80;
        let is_sel = idx == selected_idx;

        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            ix,
            iy,
            96,
            70,
            if is_sel { theme.top_bar } else { theme.card_fill },
            if is_sel { theme.accent_primary } else { theme.card_border },
        );

        let badge_c = match item.media {
            crate::MediaType::GameCard => theme.accent_primary,
            crate::MediaType::Nand => (217, 107, 148),
            crate::MediaType::SdCard => theme.card_border,
        };
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, ix + 8, iy + 8, 80, 14, badge_c);
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            ix + 12,
            iy + 10,
            item.product_code,
            (255, 255, 255),
        );
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            ix + 10,
            iy + 36,
            item.display_name_zh,
            theme.text_main,
        );
    }

    // 底部操作列
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 212, 320, 28, theme.top_bar);
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 212, 320, 1, theme.card_border);
    draw_text_bgr8(
        bot_fb,
        ScreenKind::Bottom,
        24,
        220,
        "TAP ICON OR PRESS [A] TO START",
        theme.text_main,
    );
}
