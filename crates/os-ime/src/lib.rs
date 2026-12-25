#![no_std]

//! `os-ime`: 3DS 全系統與原版遊戲通用中文輸入引擎 (`no_std`)
//!
//! 支援：
//! - **注音輸入法 (Zhuyin / Bopomofo)**：標準大千式 41 鍵觸控排列與四槽位組字
//! - **拼音輸入法 (Pinyin)**：支援無聲調快速模糊匹配與繁簡字體切換
//! - **外部萬字二進位詞庫 (`dict_bin::BinaryDict`)**：免記憶體配置直接掛載 `SD:/rust3ds/dict/cjk_full.bin`
//! - **3DS 下螢幕 320x240 觸控鍵盤 UI (`touch_ui`)** 與 **Horizon `swkbd` UTF-16LE 回傳編碼**

pub mod dict_bin;
pub mod touch_ui;

use dict_bin::BinaryDict;

/// 輸入法模式（注音 / 拼音 / 英數）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    Zhuyin,
    Pinyin,
    Ascii,
}

/// 輸出字集偏好（繁體中文預設 / 簡體中文切換）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharsetPreference {
    Traditional,
    Simplified,
}

/// 3DS 各區原廠 Software Keyboard (`swkbd`) Library Applet Title ID 清單
pub mod swkbd_titles {
    pub const SWKBD_JPN: u64 = 0x0004_0030_0000_C002;
    pub const SWKBD_USA: u64 = 0x0004_0030_0000_C802;
    pub const SWKBD_EUR: u64 = 0x0004_0030_0000_D002;
    pub const SWKBD_CHN: u64 = 0x0004_0030_0000_D802;
    pub const SWKBD_KOR: u64 = 0x0004_0030_0000_DE02;
    pub const SWKBD_TWN: u64 = 0x0004_0030_0000_E002;

    pub const fn is_swkbd_applet(title_id: u64) -> bool {
        matches!(
            title_id,
            SWKBD_JPN | SWKBD_USA | SWKBD_EUR | SWKBD_CHN | SWKBD_KOR | SWKBD_TWN
        )
    }
}

/// 注音四槽位組字狀態機（聲母 Initial、介音 Medial、韻母 Final、聲調 Tone）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZhuyinSyllable {
    pub initial: Option<char>,
    pub medial: Option<char>,
    pub rime: Option<char>,
    pub tone: Option<char>,
}

impl ZhuyinSyllable {
    pub const fn new() -> Self {
        Self {
            initial: None,
            medial: None,
            rime: None,
            tone: None,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.initial.is_none()
            && self.medial.is_none()
            && self.rime.is_none()
            && self.tone.is_none()
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    pub fn push_symbol(&mut self, sym: char) -> bool {
        if is_zhuyin_initial(sym) {
            self.initial = Some(sym);
            true
        } else if is_zhuyin_medial(sym) {
            self.medial = Some(sym);
            true
        } else if is_zhuyin_rime(sym) {
            self.rime = Some(sym);
            true
        } else if is_zhuyin_tone(sym) {
            self.tone = Some(sym);
            true
        } else {
            false
        }
    }

    pub fn backspace(&mut self) -> bool {
        if self.tone.take().is_some() {
            return true;
        }
        if self.rime.take().is_some() {
            return true;
        }
        if self.medial.take().is_some() {
            return true;
        }
        self.initial.take().is_some()
    }

    pub fn format_into<'a>(&self, buf: &'a mut [u8; 20]) -> &'a str {
        let mut pos = 0;
        for slot in [self.initial, self.medial, self.rime, self.tone]
            .into_iter()
            .flatten()
        {
            pos += slot.encode_utf8(&mut buf[pos..]).len();
        }
        core::str::from_utf8(&buf[..pos]).unwrap_or("")
    }
}

const fn is_zhuyin_initial(c: char) -> bool {
    matches!(
        c,
        'ㄅ' | 'ㄆ' | 'ㄇ' | 'ㄈ'
            | 'ㄉ' | 'ㄊ' | 'ㄋ' | 'ㄌ'
            | 'ㄍ' | 'ㄎ' | 'ㄏ'
            | 'ㄐ' | 'ㄑ' | 'ㄒ'
            | 'ㄓ' | 'ㄔ' | 'ㄕ' | 'ㄖ'
            | 'ㄗ' | 'ㄘ' | 'ㄙ'
    )
}

const fn is_zhuyin_medial(c: char) -> bool {
    matches!(c, 'ㄧ' | 'ㄨ' | 'ㄩ')
}

const fn is_zhuyin_rime(c: char) -> bool {
    matches!(
        c,
        'ㄚ' | 'ㄛ' | 'ㄜ' | 'ㄝ'
            | 'ㄞ' | 'ㄟ' | 'ㄠ' | 'ㄡ'
            | 'ㄢ' | 'ㄣ' | 'ㄤ' | 'ㄥ'
            | 'ㄦ'
    )
}

const fn is_zhuyin_tone(c: char) -> bool {
    matches!(c, 'ˉ' | 'ˊ' | 'ˇ' | 'ˋ' | '˙')
}

/// 內建 ROM 保底詞庫（未插 SD 卡或二進位詞庫尚未載入時依然能正常打中文）
pub struct DictEntry {
    pub zhuyin: &'static str,
    pub pinyin: &'static str,
    pub trad: &'static [&'static str],
    pub simp: &'static [&'static str],
}

static BUILTIN_DICT: &[DictEntry] = &[
    DictEntry {
        zhuyin: "ㄋㄧˇ",
        pinyin: "ni",
        trad: &["你", "妳", "擬"],
        simp: &["你", "妳", "拟"],
    },
    DictEntry {
        zhuyin: "ㄏㄠˇ",
        pinyin: "hao",
        trad: &["好", "號", "毫"],
        simp: &["好", "号", "毫"],
    },
    DictEntry {
        zhuyin: "ㄓㄨㄥ",
        pinyin: "zhong",
        trad: &["中", "終", "鐘", "忠"],
        simp: &["中", "终", "鐘", "忠"],
    },
    DictEntry {
        zhuyin: "ㄨㄣˊ",
        pinyin: "wen",
        trad: &["文", "聞", "紋"],
        simp: &["文", "闻", "纹"],
    },
    DictEntry {
        zhuyin: "ㄙ",
        pinyin: "si",
        trad: &["私", "司", "思", "斯"],
        simp: &["私", "司", "思", "斯"],
    },
    DictEntry {
        zhuyin: "ㄈㄨˊ",
        pinyin: "fu",
        trad: &["服", "福", "符", "浮"],
        simp: &["服", "福", "符", "浮"],
    },
    DictEntry {
        zhuyin: "ㄌㄧㄢˊ",
        pinyin: "lian",
        trad: &["連", "聯", "憐", "蓮"],
        simp: &["连", "联", "怜", "莲"],
    },
    DictEntry {
        zhuyin: "ㄒㄧㄢˋ",
        pinyin: "xian",
        trad: &["線", "現", "限", "獻"],
        simp: &["线", "现", "限", "献"],
    },
    DictEntry {
        zhuyin: "ㄅㄠˇ",
        pinyin: "bao",
        trad: &["寶", "保", "飽"],
        simp: &["宝", "保", "饱"],
    },
    DictEntry {
        zhuyin: "ㄎㄜˇ",
        pinyin: "ke",
        trad: &["可", "渴", "克"],
        simp: &["可", "渴", "克"],
    },
    DictEntry {
        zhuyin: "ㄇㄥˋ",
        pinyin: "meng",
        trad: &["夢", "孟", "猛"],
        simp: &["梦", "孟", "猛"],
    },
    DictEntry {
        zhuyin: "ㄇㄚˇ",
        pinyin: "ma",
        trad: &["瑪", "馬", "碼"],
        simp: &["玛", "马", "码"],
    },
    DictEntry {
        zhuyin: "ㄌㄧˋ",
        pinyin: "li",
        trad: &["利", "力", "歷", "立"],
        simp: &["利", "力", "历", "立"],
    },
    DictEntry {
        zhuyin: "ㄡ",
        pinyin: "ou",
        trad: &["歐", "鷗", "區"],
        simp: &["欧", "鸥", "区"],
    },
];

pub const MAX_CANDIDATES: usize = 8;
pub const MAX_COMMITTED_BYTES: usize = 256;

/// `no_std` 雙模式中文輸入法核心狀態機（支援掛載零拷貝外部 `R3DC` 萬字詞庫）
pub struct ChineseIme<'dict> {
    pub mode: InputMode,
    pub charset: CharsetPreference,
    zhuyin_buf: ZhuyinSyllable,
    pinyin_buf: [u8; 16],
    pinyin_len: usize,
    committed_utf8: [u8; MAX_COMMITTED_BYTES],
    committed_len: usize,
    external_dict: Option<BinaryDict<'dict>>,
}

impl Default for ChineseIme<'static> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'dict> ChineseIme<'dict> {
    pub const fn new() -> Self {
        Self {
            mode: InputMode::Zhuyin,
            charset: CharsetPreference::Traditional,
            zhuyin_buf: ZhuyinSyllable::new(),
            pinyin_buf: [0; 16],
            pinyin_len: 0,
            committed_utf8: [0; MAX_COMMITTED_BYTES],
            committed_len: 0,
            external_dict: None,
        }
    }

    /// 掛載從 `SD:/rust3ds/dict/cjk_full.bin` 讀入的 `R3DC` 二進位擴充詞庫
    pub fn attach_external_dict(&mut self, raw_r3dc: &'dict [u8]) -> Result<usize, &'static str> {
        let dict = BinaryDict::from_bytes(raw_r3dc)?;
        let n = dict.len();
        self.external_dict = Some(dict);
        Ok(n)
    }

    pub fn cycle_mode(&mut self) -> InputMode {
        self.clear_preedit();
        self.mode = match self.mode {
            InputMode::Zhuyin => InputMode::Pinyin,
            InputMode::Pinyin => InputMode::Ascii,
            InputMode::Ascii => InputMode::Zhuyin,
        };
        self.mode
    }

    pub fn toggle_charset(&mut self) -> CharsetPreference {
        self.charset = match self.charset {
            CharsetPreference::Traditional => CharsetPreference::Simplified,
            CharsetPreference::Simplified => CharsetPreference::Traditional,
        };
        self.charset
    }

    pub const fn has_preedit(&self) -> bool {
        match self.mode {
            InputMode::Zhuyin => !self.zhuyin_buf.is_empty(),
            InputMode::Pinyin => self.pinyin_len > 0,
            InputMode::Ascii => false,
        }
    }

    pub fn preedit_str<'b>(&self, buf: &'b mut [u8; 20]) -> &'b str {
        match self.mode {
            InputMode::Zhuyin => self.zhuyin_buf.format_into(buf),
            InputMode::Pinyin => {
                let n = self.pinyin_len.min(buf.len());
                buf[..n].copy_from_slice(&self.pinyin_buf[..n]);
                core::str::from_utf8(&buf[..n]).unwrap_or("")
            }
            InputMode::Ascii => "",
        }
    }

    pub fn clear_preedit(&mut self) {
        self.zhuyin_buf.clear();
        self.pinyin_len = 0;
    }

    /// 退格鍵：若組字區有內容先刪組字區，否則刪除已上字的最後一個 UTF-8 字元
    pub fn backspace(&mut self) -> bool {
        match self.mode {
            InputMode::Zhuyin if !self.zhuyin_buf.is_empty() => return self.zhuyin_buf.backspace(),
            InputMode::Pinyin if self.pinyin_len > 0 => {
                self.pinyin_len -= 1;
                return true;
            }
            _ => {}
        }
        if self.committed_len == 0 {
            return false;
        }
        // 退回上一個 UTF-8 char boundary
        let mut idx = self.committed_len - 1;
        while idx > 0 && (self.committed_utf8[idx] & 0b1100_0000) == 0b1000_0000 {
            idx -= 1;
        }
        self.committed_len = idx;
        true
    }

    pub fn feed_char(&mut self, ch: char) -> bool {
        match self.mode {
            InputMode::Zhuyin => self.zhuyin_buf.push_symbol(ch),
            InputMode::Pinyin => {
                if ch.is_ascii_alphabetic() && self.pinyin_len < self.pinyin_buf.len() {
                    self.pinyin_buf[self.pinyin_len] = ch.to_ascii_lowercase() as u8;
                    self.pinyin_len += 1;
                    true
                } else {
                    false
                }
            }
            InputMode::Ascii => self.commit_str_char(ch),
        }
    }

    /// 查詢候選字：優先檢索外部 `R3DC` 萬字詞庫，再補齊內建 ROM 保底詞庫
    pub fn candidates<'a>(&'a self, out: &mut [&'a str; MAX_CANDIDATES]) -> usize
    where
        'dict: 'a,
    {
        let mut count = 0;
        let mut push_unique = |word: &'a str| {
            if !word.is_empty() && count < MAX_CANDIDATES && !out[..count].contains(&word) {
                out[count] = word;
                count += 1;
            }
        };

        match self.mode {
            InputMode::Zhuyin => {
                if self.zhuyin_buf.is_empty() {
                    return 0;
                }
                let mut zbuf = [0u8; 20];
                let key = self.zhuyin_buf.format_into(&mut zbuf);
                let has_tone = self.zhuyin_buf.tone.is_some();

                if let Some(ext) = &self.external_dict {
                    for i in 0..ext.len() {
                        if let Some(rec) = ext.get(i) {
                            let matched = if has_tone {
                                rec.zhuyin == key
                            } else {
                                rec.zhuyin.starts_with(key)
                            };
                            if matched {
                                let pipe = match self.charset {
                                    CharsetPreference::Traditional => rec.trad_pipe_list,
                                    CharsetPreference::Simplified => rec.simp_pipe_list,
                                };
                                for w in pipe.split('|') {
                                    push_unique(w);
                                }
                            }
                        }
                    }
                }

                for entry in BUILTIN_DICT {
                    let matched = if has_tone {
                        entry.zhuyin == key
                    } else {
                        entry.zhuyin.starts_with(key)
                    };
                    if matched {
                        let list = match self.charset {
                            CharsetPreference::Traditional => entry.trad,
                            CharsetPreference::Simplified => entry.simp,
                        };
                        for &w in list {
                            push_unique(w);
                        }
                    }
                }
            }
            InputMode::Pinyin => {
                if self.pinyin_len == 0 {
                    return 0;
                }
                let key = core::str::from_utf8(&self.pinyin_buf[..self.pinyin_len]).unwrap_or("");
                for exact_pass in [true, false] {
                    if let Some(ext) = &self.external_dict {
                        for i in 0..ext.len() {
                            if let Some(rec) = ext.get(i) {
                                let matched = if exact_pass {
                                    rec.pinyin == key
                                } else {
                                    rec.pinyin.starts_with(key) && rec.pinyin != key
                                };
                                if matched {
                                    let pipe = match self.charset {
                                        CharsetPreference::Traditional => rec.trad_pipe_list,
                                        CharsetPreference::Simplified => rec.simp_pipe_list,
                                    };
                                    for w in pipe.split('|') {
                                        push_unique(w);
                                    }
                                }
                            }
                        }
                    }

                    for entry in BUILTIN_DICT {
                        let matched = if exact_pass {
                            entry.pinyin == key
                        } else {
                            entry.pinyin.starts_with(key) && entry.pinyin != key
                        };
                        if matched {
                            let list = match self.charset {
                                CharsetPreference::Traditional => entry.trad,
                                CharsetPreference::Simplified => entry.simp,
                            };
                            for &w in list {
                                push_unique(w);
                            }
                        }
                    }
                }
            }
            InputMode::Ascii => {}
        }
        count
    }

    pub fn select_candidate(&mut self, index: usize) -> bool {
        let chosen_copy = {
            let mut cands = [""; MAX_CANDIDATES];
            let total = self.candidates(&mut cands);
            if index >= total {
                return false;
            }
            let bytes = cands[index].as_bytes();
            let mut tmp = [0u8; 32];
            let n = bytes.len().min(tmp.len());
            tmp[..n].copy_from_slice(&bytes[..n]);
            (tmp, n)
        };
        if let Ok(s) = core::str::from_utf8(&chosen_copy.0[..chosen_copy.1]) {
            if self.commit_str(s) {
                self.clear_preedit();
                return true;
            }
        }
        false
    }

    pub fn commit_str(&mut self, s: &str) -> bool {
        let bytes = s.as_bytes();
        if self.committed_len + bytes.len() > MAX_COMMITTED_BYTES {
            return false;
        }
        self.committed_utf8[self.committed_len..self.committed_len + bytes.len()]
            .copy_from_slice(bytes);
        self.committed_len += bytes.len();
        true
    }

    fn commit_str_char(&mut self, ch: char) -> bool {
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        self.commit_str(s)
    }

    pub fn committed_text(&self) -> &str {
        core::str::from_utf8(&self.committed_utf8[..self.committed_len]).unwrap_or("")
    }

    pub fn clear_committed(&mut self) {
        self.committed_len = 0;
        self.clear_preedit();
    }

    pub fn encode_swkbd_utf16le(&self, out_utf16: &mut [u16]) -> usize {
        if out_utf16.is_empty() {
            return 0;
        }
        let max_units = out_utf16.len() - 1;
        let mut idx = 0;
        for unit in self.committed_text().encode_utf16() {
            if idx >= max_units {
                break;
            }
            out_utf16[idx] = unit.to_le();
            idx += 1;
        }
        out_utf16[idx] = 0;
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touch_ui::{hit_test_touch, process_touch_tap, TouchAction};

    #[test]
    fn zhuyin_typing_and_slot_replacement() {
        let mut ime = ChineseIme::new();
        ime.feed_char('ㄆ');
        ime.feed_char('ㄅ');
        ime.feed_char('ㄠ');
        ime.feed_char('ˇ');
        assert!(ime.select_candidate(0));

        ime.feed_char('ㄎ');
        ime.feed_char('ㄜ');
        ime.feed_char('ˇ');
        assert!(ime.select_candidate(0));

        ime.feed_char('ㄇ');
        ime.feed_char('ㄥ');
        ime.feed_char('ˋ');
        assert!(ime.select_candidate(0));

        assert_eq!(ime.committed_text(), "寶可夢");
    }

    #[test]
    fn touch_screen_320x240_daqian_and_candidate_tap() {
        let mut ime = ChineseIme::new();
        // 點擊左上第一顆注音鍵 (x=12, y=70) -> 'ㄅ'
        assert_eq!(
            hit_test_touch(InputMode::Zhuyin, 12, 70),
            Some(TouchAction::KeyChar('ㄅ'))
        );
        process_touch_tap(&mut ime, 12, 70); // 'ㄅ'
        // 點擊第 3 列第 9 欄 ('ㄠ': row 2, col 8 -> x = 6 + 8*28 + 5 = 235, y = 60 + 2*35 + 10 = 140)
        process_touch_tap(&mut ime, 235, 140); // 'ㄠ'
        // 點擊頂部候選字第 0 格 (x=15, y=40) -> 上字「寶」
        assert_eq!(
            process_touch_tap(&mut ime, 15, 40),
            Some(TouchAction::PickCandidate(0))
        );
        assert_eq!(ime.committed_text(), "寶");
    }

    #[test]
    fn swkbd_utf16le_game_return_encoding() {
        let mut ime = ChineseIme::new();
        ime.commit_str("你好");
        let mut shared_mem = [0xFFFFu16; 8];
        let len = ime.encode_swkbd_utf16le(&mut shared_mem);
        assert_eq!(len, 2);
        assert_eq!(shared_mem[0], '你' as u16);
        assert_eq!(shared_mem[1], '好' as u16);
        assert_eq!(shared_mem[2], 0x0000);
    }
}
