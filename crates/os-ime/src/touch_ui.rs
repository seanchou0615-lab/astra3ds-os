//! 3DS 下螢幕 (320x240 電阻觸控面板) 中文觸控鍵盤 UI 與點擊判定器 (`no_std`)
//!
//! 完整實作：
//! - **台灣標準大千式 41 鍵注音觸控排列**（全部 37 個注音符號 + 4 個聲調鍵）
//! - **標準 QWERTY 拼音 / 英數觸控排列**
//! - **頂部 8 格觸控候選字列**（點擊直接上字）
//! - **底部 5 顆功能鍵**：`[注/拼/ABC]`、`[繁/簡]`、`[空白/一聲]`、`[退格]`、`[確定送回遊戲]`
//! - 直接繪製於 3DS 逆時針旋轉 90 度 `BGR8` 下螢幕緩衝區 (`320x240x3` bytes)

use crate::{CharsetPreference, ChineseIme, InputMode, MAX_CANDIDATES};
use os_firm::font::{draw_border_bgr8, draw_text_bgr8, fill_rect_bgr8};
use os_firm::ScreenKind;

/// 台灣標準大千式注音鍵盤 4 列 x 11 欄 (共 41 個有效鍵)
pub const DAQIAN_ZHUYIN_ROWS: [&[char]; 4] = [
    &['ㄅ', 'ㄉ', 'ˇ', 'ˋ', 'ㄓ', 'ˊ', '˙', 'ㄚ', 'ㄞ', 'ㄢ', 'ㄦ'],
    &['ㄆ', 'ㄊ', 'ㄍ', 'ㄐ', 'ㄔ', 'ㄗ', 'ㄧ', 'ㄛ', 'ㄟ', 'ㄣ'],
    &['ㄇ', 'ㄋ', 'ㄎ', 'ㄑ', 'ㄕ', 'ㄘ', 'ㄨ', 'ㄜ', 'ㄠ', 'ㄤ'],
    &['ㄈ', 'ㄌ', 'ㄏ', 'ㄒ', 'ㄖ', 'ㄙ', 'ㄩ', 'ㄝ', 'ㄡ', 'ㄥ'],
];

/// 標準 QWERTY 拼音 / 英數觸控鍵盤 3 列
pub const QWERTY_ROWS: [&[char]; 3] = [
    &['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'],
    &['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', '.'],
    &['z', 'x', 'c', 'v', 'b', 'n', 'm', '-', ':', '/'],
];

/// 觸控點擊觸發的鍵盤動作
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAction {
    /// 點擊注音符號或英文字母鍵
    KeyChar(char),
    /// 點擊頂部第 `0..8` 個候選字直接上字
    PickCandidate(usize),
    /// 切換 `注音 -> 拼音 -> 英數`
    CycleMode,
    /// 切換 `繁體 <-> 簡體`
    ToggleCharset,
    /// 空白鍵（注音組字中代表第一聲並選第一候選字，其餘插入空白）
    SpaceOrFirstTone,
    /// 退格刪除（優先刪除組字區，若組字區為空則刪除最後一個已輸入字元）
    Backspace,
    /// 完成輸入，將 `UTF-16LE` 結果寫回原版遊戲 `swkbd` 共享記憶體！
    ConfirmReturnToGame,
}

/// 根據 3DS 下螢幕觸控座標 `(tx, ty)` (`0..320`, `0..240`) 判定命中哪顆按鍵
pub fn hit_test_touch(mode: InputMode, tx: u16, ty: u16) -> Option<TouchAction> {
    let x = tx as usize;
    let y = ty as usize;
    if x >= 320 || y >= 240 {
        return None;
    }

    // 1. 候選字列 (y: 28..56, 8 格 x 40px)
    if (28..56).contains(&y) {
        let slot = x / 40;
        if slot < MAX_CANDIDATES {
            return Some(TouchAction::PickCandidate(slot));
        }
    }

    // 2. 主鍵盤區 (y: 60..200)
    if (60..200).contains(&y) {
        let row = (y - 60) / 35;
        match mode {
            InputMode::Zhuyin => {
                if row < DAQIAN_ZHUYIN_ROWS.len() && x >= 6 {
                    let col = (x - 6) / 28;
                    let keys = DAQIAN_ZHUYIN_ROWS[row];
                    if col < keys.len() {
                        return Some(TouchAction::KeyChar(keys[col]));
                    }
                }
            }
            InputMode::Pinyin | InputMode::Ascii => {
                if row < QWERTY_ROWS.len() && x >= 10 {
                    let col = (x - 10) / 30;
                    let keys = QWERTY_ROWS[row];
                    if col < keys.len() {
                        return Some(TouchAction::KeyChar(keys[col]));
                    }
                }
            }
        }
    }

    // 3. 底部功能鍵列 (y: 206..238)
    if (206..238).contains(&y) {
        if (4..68).contains(&x) {
            return Some(TouchAction::CycleMode);
        } else if (72..124).contains(&x) {
            return Some(TouchAction::ToggleCharset);
        } else if (128..196).contains(&x) {
            return Some(TouchAction::SpaceOrFirstTone);
        } else if (200..256).contains(&x) {
            return Some(TouchAction::Backspace);
        } else if (260..316).contains(&x) {
            return Some(TouchAction::ConfirmReturnToGame);
        }
    }

    None
}

/// 處理一次下螢幕觸控點擊並更新 `ChineseIme` 狀態；若使用者按下 `[確定 OK]` 則回傳 `true`
pub fn process_touch_tap<'a>(ime: &mut ChineseIme<'a>, tx: u16, ty: u16) -> Option<TouchAction> {
    let action = hit_test_touch(ime.mode, tx, ty)?;
    match action {
        TouchAction::KeyChar(ch) => {
            ime.feed_char(ch);
        }
        TouchAction::PickCandidate(idx) => {
            ime.select_candidate(idx);
        }
        TouchAction::CycleMode => {
            ime.cycle_mode();
        }
        TouchAction::ToggleCharset => {
            ime.toggle_charset();
        }
        TouchAction::SpaceOrFirstTone => {
            if ime.has_preedit() {
                let _ = ime.select_candidate(0);
            } else {
                let _ = ime.commit_str(" ");
            }
        }
        TouchAction::Backspace => {
            ime.backspace();
        }
        TouchAction::ConfirmReturnToGame => {}
    }
    Some(action)
}

/// 將完整中文觸控鍵盤繪製到 3DS 下螢幕 (`320x240 BGR8`)
pub fn render_touch_keyboard_bgr8(ime: &ChineseIme<'_>, bot_fb: &mut [u8]) {
    // 背景深灰藍
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, (20, 24, 34));

    // 1. 頂部文字輸入預覽區 (y: 2..26)
    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 4, 2, 312, 24, (12, 15, 22));
    draw_border_bgr8(bot_fb, ScreenKind::Bottom, 4, 2, 312, 24, (75, 130, 210));
    draw_text_bgr8(
        bot_fb,
        ScreenKind::Bottom,
        10,
        8,
        ime.committed_text(),
        (255, 255, 255),
    );
    let mut pre_buf = [0u8; 20];
    let pre = ime.preedit_str(&mut pre_buf);
    if !pre.is_empty() {
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 220, 8, pre, (255, 220, 110));
    }

    // 2. 8 格候選字觸控列 (y: 28..56)
    let mut cands = [""; MAX_CANDIDATES];
    let cand_count = ime.candidates(&mut cands);
    for slot in 0..MAX_CANDIDATES {
        let sx = slot * 40;
        fill_rect_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            sx + 1,
            28,
            38,
            26,
            (32, 42, 62),
        );
        draw_border_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            sx + 1,
            28,
            38,
            26,
            (62, 82, 118),
        );
        if slot < cand_count {
            draw_text_bgr8(
                bot_fb,
                ScreenKind::Bottom,
                sx + 12,
                35,
                cands[slot],
                (255, 245, 190),
            );
        }
    }

    // 3. 主觸控按鍵區 (y: 60..200)
    match ime.mode {
        InputMode::Zhuyin => {
            for (r_idx, row_keys) in DAQIAN_ZHUYIN_ROWS.iter().enumerate() {
                let ky = 60 + r_idx * 35;
                for (c_idx, &sym) in row_keys.iter().enumerate() {
                    let kx = 6 + c_idx * 28;
                    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, kx, ky, 26, 32, (40, 52, 76));
                    draw_border_bgr8(bot_fb, ScreenKind::Bottom, kx, ky, 26, 32, (88, 114, 158));
                    let mut tmp = [0u8; 4];
                    let label = sym.encode_utf8(&mut tmp);
                    draw_text_bgr8(
                        bot_fb,
                        ScreenKind::Bottom,
                        kx + 7,
                        ky + 10,
                        label,
                        (230, 240, 255),
                    );
                }
            }
        }
        InputMode::Pinyin | InputMode::Ascii => {
            for (r_idx, row_keys) in QWERTY_ROWS.iter().enumerate() {
                let ky = 66 + r_idx * 42;
                for (c_idx, &sym) in row_keys.iter().enumerate() {
                    let kx = 10 + c_idx * 30;
                    fill_rect_bgr8(bot_fb, ScreenKind::Bottom, kx, ky, 28, 36, (40, 52, 76));
                    draw_border_bgr8(bot_fb, ScreenKind::Bottom, kx, ky, 28, 36, (88, 114, 158));
                    let mut tmp = [0u8; 4];
                    let label = sym.encode_utf8(&mut tmp);
                    draw_text_bgr8(
                        bot_fb,
                        ScreenKind::Bottom,
                        kx + 10,
                        ky + 12,
                        label,
                        (230, 240, 255),
                    );
                }
            }
        }
    }

    // 4. 底部控制列 (y: 206..238)
    let mode_tag = match ime.mode {
        InputMode::Zhuyin => "注音",
        InputMode::Pinyin => "拼音",
        InputMode::Ascii => "ABC",
    };
    let cs_tag = match ime.charset {
        CharsetPreference::Traditional => "CHT",
        CharsetPreference::Simplified => "CHS",
    };

    let buttons: [(usize, usize, &str, (u8, u8, u8)); 5] = [
        (4, 64, mode_tag, (55, 110, 195)),
        (72, 52, cs_tag, (65, 85, 130)),
        (128, 68, "SPACE", (48, 62, 88)),
        (200, 56, "DEL", (140, 62, 72)),
        (260, 56, "OK!", (38, 148, 92)),
    ];
    for (bx, bw, label, bg) in buttons {
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, bx, 206, bw, 28, bg);
        draw_border_bgr8(bot_fb, ScreenKind::Bottom, bx, 206, bw, 28, (180, 215, 255));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            bx + 10,
            214,
            label,
            (255, 255, 255),
        );
    }
}
