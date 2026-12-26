//! `no_std` 零拷貝 (Zero-Copy) 二進位中文字詞庫載入器 (`R3DC` 格式)
//!
//! 讓 3DS `swkbd` Library Applet 直接將 `SD:/rust3ds/dict/cjk_full.bin` 讀入固定緩衝區，
//! 不需 `alloc` / `Vec` / `HashMap` 即可查詢上萬筆繁簡漢字與常用詞彙。
//!
//! 二進位格式 (`R3DC` v1, Little-Endian):
//! - `0x00..0x04`: Magic `b"R3DC"`
//! - `0x04..0x08`: Version `1` (`u32`)
//! - `0x08..0x0C`: `entry_count` (`u32`)
//! - `0x0C..0x10`: `string_pool_offset` (`u32`)
//! - `0x10..string_pool_offset`: `entry_count` 筆固定 20-byte 索引紀錄：
//!   - `zhuyin_off: u32`
//!   - `pinyin_off: u32`
//!   - `trad_off: u32`
//!   - `simp_off: u32`
//!   - `zhuyin_len: u16`, `pinyin_len: u16`, `trad_len: u16`, `simp_len: u16`
//! - `string_pool_offset..EOF`: 緊湊 UTF-8 字串池（候選字以 `|` 分隔，例如 `"寶|保|飽|堡"`）

pub const DICT_MAGIC: [u8; 4] = *b"R3DC";
pub const DICT_HEADER_SIZE: usize = 16;
pub const DICT_RECORD_SIZE: usize = 24;

#[derive(Clone, Copy, Debug)]
pub struct BinaryDict<'a> {
    raw: &'a [u8],
    entry_count: usize,
    pool_offset: usize,
    zhuyin_sorted: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct BinDictRecord<'a> {
    pub zhuyin: &'a str,
    pub pinyin: &'a str,
    pub trad_pipe_list: &'a str,
    pub simp_pipe_list: &'a str,
}

impl<'a> BinaryDict<'a> {
    /// 驗證並掛載二進位詞庫（零記憶體配置，自動偵測是否已按注音字典序排序以啟用 `O(log N)` 二分搜尋）
    pub fn from_bytes(raw: &'a [u8]) -> Result<Self, &'static str> {
        if raw.len() < DICT_HEADER_SIZE {
            return Err("Dict buffer too small");
        }
        if raw[0..4] != DICT_MAGIC {
            return Err("Invalid R3DC magic");
        }
        let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        if version != 2 {
            return Err("Unsupported R3DC version");
        }
        let entry_count = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let pool_offset = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;

        let expected_pool = DICT_HEADER_SIZE
            .checked_add(
                entry_count
                    .checked_mul(DICT_RECORD_SIZE)
                    .ok_or("Record count overflow")?,
            )
            .ok_or("Header offset overflow")?;

        if pool_offset != expected_pool || pool_offset > raw.len() {
            return Err("Corrupted R3DC index table bounds");
        }

        let mut dict = Self {
            raw,
            entry_count,
            pool_offset,
            zhuyin_sorted: true,
        };

        // 單次線性檢查索引表是否已依注音 UTF-8 字典序排列（若是則查詢全程走 O(log N) 二分搜尋）
        if entry_count > 1 {
            let mut prev = dict.zhuyin_bytes_at(0).unwrap_or(&[]);
            for i in 1..entry_count {
                let cur = dict.zhuyin_bytes_at(i).unwrap_or(&[]);
                if cur < prev {
                    dict.zhuyin_sorted = false;
                    break;
                }
                prev = cur;
            }
        }

        Ok(dict)
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.entry_count
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.entry_count == 0
    }

    #[inline]
    pub const fn is_zhuyin_sorted(&self) -> bool {
        self.zhuyin_sorted
    }

    /// 僅擷取第 `index` 筆詞條的注音原始 UTF-8 bytes（免除解碼其餘 3 個欄位的開銷）
    #[inline]
    pub fn zhuyin_bytes_at(&self, index: usize) -> Option<&'a [u8]> {
        if index >= self.entry_count {
            return None;
        }
        let base = DICT_HEADER_SIZE + index * DICT_RECORD_SIZE;
        let r = &self.raw[base..base + DICT_RECORD_SIZE];
        let z_off = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
        let z_len = u16::from_le_bytes([r[16], r[17]]) as usize;
        slice_bytes(&self.raw[self.pool_offset..], z_off, z_len)
    }

    /// 僅擷取第 `index` 筆詞條的拼音原始 UTF-8 bytes（快速比對不符即跳過 UTF-8 驗證）
    #[inline]
    pub fn pinyin_bytes_at(&self, index: usize) -> Option<&'a [u8]> {
        if index >= self.entry_count {
            return None;
        }
        let base = DICT_HEADER_SIZE + index * DICT_RECORD_SIZE;
        let r = &self.raw[base..base + DICT_RECORD_SIZE];
        let p_off = u32::from_le_bytes([r[4], r[5], r[6], r[7]]) as usize;
        let p_len = u16::from_le_bytes([r[18], r[19]]) as usize;
        slice_bytes(&self.raw[self.pool_offset..], p_off, p_len)
    }

    /// 以 `O(log N)` 二分搜尋找出第一筆 `zhuyin >= key` 的索引位置
    pub fn lower_bound_zhuyin(&self, key: &[u8]) -> usize {
        let mut lo = 0usize;
        let mut hi = self.entry_count;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let z = self.zhuyin_bytes_at(mid).unwrap_or(&[]);
            if z < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn get(&self, index: usize) -> Option<BinDictRecord<'a>> {
        if index >= self.entry_count {
            return None;
        }
        let base = DICT_HEADER_SIZE + index * DICT_RECORD_SIZE;
        let r = &self.raw[base..base + DICT_RECORD_SIZE];

        let z_off = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
        let p_off = u32::from_le_bytes([r[4], r[5], r[6], r[7]]) as usize;
        let t_off = u32::from_le_bytes([r[8], r[9], r[10], r[11]]) as usize;
        let s_off = u32::from_le_bytes([r[12], r[13], r[14], r[15]]) as usize;

        let z_len = u16::from_le_bytes([r[16], r[17]]) as usize;
        let p_len = u16::from_le_bytes([r[18], r[19]]) as usize;
        let t_len = u16::from_le_bytes([r[20], r[21]]) as usize;
        let s_len = u16::from_le_bytes([r[22], r[23]]) as usize;

        let pool = &self.raw[self.pool_offset..];
        let zhuyin = slice_utf8(pool, z_off, z_len)?;
        let pinyin = slice_utf8(pool, p_off, p_len)?;
        let trad_pipe_list = slice_utf8(pool, t_off, t_len)?;
        let simp_pipe_list = slice_utf8(pool, s_off, s_len)?;

        Some(BinDictRecord {
            zhuyin,
            pinyin,
            trad_pipe_list,
            simp_pipe_list,
        })
    }
}

#[inline]
fn slice_bytes(pool: &[u8], off: usize, len: usize) -> Option<&[u8]> {
    let end = off.checked_add(len)?;
    if end > pool.len() {
        return None;
    }
    Some(&pool[off..end])
}

#[inline]
fn slice_utf8(pool: &[u8], off: usize, len: usize) -> Option<&str> {
    core::str::from_utf8(slice_bytes(pool, off, len)?).ok()
}
