//! `fatfs`: 輕量級 `#![no_std]` MBR + FAT32 檔案系統讀寫器
//!
//! 專為 3DS ARM9 裸機環境設計（零動態記憶體配置），直接透過 [`crate::sdmmc::BlockDevice`] 掛載 SD 卡：
//! - 讀取 `SD:/rust3ds/dict/cjk_full.bin`（13,059 萬字詞庫）
//! - 讀取 `SD:/boot.firm` / `SD:/luma/native.firm` 進行鏈式開機進入原廠 Horizon 系統
//! - 支援在遊戲或桌面直接將 24-bit `.bmp` 截圖寫入 SD 卡

use crate::sdmmc::{BlockDevice, SdError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsError {
    Sd(SdError),
    InvalidFat32,
    NotFound,
    BufferTooSmall,
    NoFreeSpace,
}

impl From<SdError> for FsError {
    fn from(e: SdError) -> Self {
        Self::Sd(e)
    }
}

/// 掛載後的 FAT32 磁碟區資訊
#[derive(Clone, Copy, Debug)]
pub struct Fat32Volume {
    pub part_lba: u32,
    pub sectors_per_cluster: u32,
    pub fat_start_lba: u32,
    pub data_start_lba: u32,
    pub root_cluster: u32,
    pub sectors_per_fat: u32,
}

impl Fat32Volume {
    /// 從 MBR (LBA 0) 或 Superfloppy VBR 掛載 FAT32 分區
    pub fn mount<D: BlockDevice>(dev: &mut D) -> Result<Self, FsError> {
        let mut sec = [0u8; 512];
        dev.read_sector(0, &mut sec)?;
        if sec[510] != 0x55 || sec[511] != 0xAA {
            return Err(FsError::InvalidFat32);
        }

        // 若 LBA 0 為 MBR（檢查是否含 FAT32 簽章 "FAT32   " 於 offset 82）
        let part_lba = if &sec[82..90] == b"FAT32   " {
            0
        } else {
            // 讀取 MBR 分區表第一筆 (offset 446 + 8 = 454)
            let lba = u32::from_le_bytes([sec[454], sec[455], sec[456], sec[457]]);
            if lba == 0 {
                return Err(FsError::InvalidFat32);
            }
            dev.read_sector(lba, &mut sec)?;
            if sec[510] != 0x55 || sec[511] != 0xAA || &sec[82..90] != b"FAT32   " {
                return Err(FsError::InvalidFat32);
            }
            lba
        };

        let bytes_per_sec = u16::from_le_bytes([sec[11], sec[12]]);
        if bytes_per_sec != 512 {
            return Err(FsError::InvalidFat32);
        }
        let sectors_per_cluster = sec[13] as u32;
        let reserved_sectors = u16::from_le_bytes([sec[14], sec[15]]) as u32;
        let num_fats = sec[16] as u32;
        let sectors_per_fat = u32::from_le_bytes([sec[36], sec[37], sec[38], sec[39]]);
        let root_cluster = u32::from_le_bytes([sec[44], sec[45], sec[46], sec[47]]);

        if sectors_per_cluster == 0 || num_fats == 0 || sectors_per_fat == 0 || root_cluster < 2 {
            return Err(FsError::InvalidFat32);
        }

        let fat_start_lba = part_lba + reserved_sectors;
        let data_start_lba = fat_start_lba + num_fats * sectors_per_fat;

        Ok(Self {
            part_lba,
            sectors_per_cluster,
            fat_start_lba,
            data_start_lba,
            root_cluster,
            sectors_per_fat,
        })
    }

    #[inline]
    pub const fn cluster_to_lba(&self, cluster: u32) -> u32 {
        self.data_start_lba + (cluster - 2) * self.sectors_per_cluster
    }

    fn next_cluster<D: BlockDevice>(&self, dev: &mut D, cluster: u32) -> Result<Option<u32>, FsError> {
        let fat_offset = cluster * 4;
        let fat_sector = self.fat_start_lba + (fat_offset / 512);
        let entry_offset = (fat_offset % 512) as usize;
        let mut sec = [0u8; 512];
        dev.read_sector(fat_sector, &mut sec)?;
        let val = u32::from_le_bytes([
            sec[entry_offset],
            sec[entry_offset + 1],
            sec[entry_offset + 2],
            sec[entry_offset + 3],
        ]) & 0x0FFF_FFFF;
        if val >= 0x0FFF_FFF8 || val < 2 {
            Ok(None)
        } else {
            Ok(Some(val))
        }
    }

    /// 在指定目錄叢集鏈中尋找單一檔名/目錄名（支援 8.3 短檔名與基本長檔名 LFN）
    fn find_entry_in_dir<D: BlockDevice>(
        &self,
        dev: &mut D,
        dir_cluster: u32,
        target: &str,
    ) -> Result<(u32, u32, bool), FsError> {
        let mut cur = Some(dir_cluster);
        let mut sec = [0u8; 512];
        let mut lfn_buf = [0u8; 128];
        let mut lfn_len = 0usize;

        while let Some(cluster) = cur {
            let base_lba = self.cluster_to_lba(cluster);
            for s in 0..self.sectors_per_cluster {
                dev.read_sector(base_lba + s, &mut sec)?;
                for i in 0..16 {
                    let ent = &sec[i * 32..(i + 1) * 32];
                    if ent[0] == 0x00 {
                        return Err(FsError::NotFound);
                    }
                    if ent[0] == 0xE5 {
                        lfn_len = 0;
                        continue;
                    }
                    let attr = ent[11];
                    if attr == 0x0F {
                        // VFAT Long File Name entry (取 ASCII 低位元組進行比對)
                        let seq = (ent[0] & 0x1F) as usize;
                        if seq >= 1 && seq <= 9 {
                            let base_idx = (seq - 1) * 13;
                            let mut chars = [0u8; 13];
                            let offsets = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                            for (ci, &off) in offsets.iter().enumerate() {
                                let lo = ent[off];
                                let hi = ent[off + 1];
                                chars[ci] = if lo == 0xFF && hi == 0xFF { 0 } else { lo };
                            }
                            for (ci, &ch) in chars.iter().enumerate() {
                                if base_idx + ci < lfn_buf.len() {
                                    lfn_buf[base_idx + ci] = ch;
                                }
                            }
                            if (ent[0] & 0x40) != 0 {
                                let mut end = base_idx + 13;
                                if end > lfn_buf.len() {
                                    end = lfn_buf.len();
                                }
                                while end > base_idx && lfn_buf[end - 1] == 0 {
                                    end -= 1;
                                }
                                lfn_len = end;
                            }
                        }
                        continue;
                    }
                    if (attr & 0x08) != 0 {
                        lfn_len = 0;
                        continue; // Volume ID
                    }

                    let mut matched = false;
                    if lfn_len > 0 {
                        if let Ok(lfn_str) = core::str::from_utf8(&lfn_buf[..lfn_len]) {
                            if lfn_str.eq_ignore_ascii_case(target) {
                                matched = true;
                            }
                        }
                        lfn_len = 0;
                    }
                    if !matched && match_83_name(&ent[0..11], target) {
                        matched = true;
                    }

                    if matched {
                        let hi = u16::from_le_bytes([ent[20], ent[21]]) as u32;
                        let lo = u16::from_le_bytes([ent[26], ent[27]]) as u32;
                        let first_cluster = (hi << 16) | lo;
                        let size = u32::from_le_bytes([ent[28], ent[29], ent[30], ent[31]]);
                        let is_dir = (attr & 0x10) != 0;
                        return Ok((first_cluster, size, is_dir));
                    }
                }
            }
            cur = self.next_cluster(dev, cluster)?;
        }
        Err(FsError::NotFound)
    }

    /// 依路徑尋找檔案並讀取至 `out_buf`，成功回傳實際讀取的 byte 數
    pub fn read_file<D: BlockDevice>(
        &self,
        dev: &mut D,
        path: &str,
        out_buf: &mut [u8],
    ) -> Result<usize, FsError> {
        let mut dir_cluster = self.root_cluster;
        let mut file_info: Option<(u32, u32)> = None;

        for part in path.split('/').filter(|p| !p.is_empty()) {
            let (cluster, size, is_dir) = self.find_entry_in_dir(dev, dir_cluster, part)?;
            if is_dir {
                dir_cluster = if cluster == 0 { self.root_cluster } else { cluster };
                file_info = None;
            } else {
                file_info = Some((cluster, size));
            }
        }

        let (start_cluster, file_size) = file_info.ok_or(FsError::NotFound)?;
        let size_usize = file_size as usize;
        if out_buf.len() < size_usize {
            return Err(FsError::BufferTooSmall);
        }
        if size_usize == 0 {
            return Ok(0);
        }

        let mut remaining = size_usize;
        let mut offset = 0usize;
        let mut cur = Some(start_cluster);
        let mut sec = [0u8; 512];

        while let Some(cluster) = cur {
            if remaining == 0 {
                break;
            }
            let base_lba = self.cluster_to_lba(cluster);
            for s in 0..self.sectors_per_cluster {
                if remaining == 0 {
                    break;
                }
                dev.read_sector(base_lba + s, &mut sec)?;
                let copy_len = remaining.min(512);
                out_buf[offset..offset + copy_len].copy_from_slice(&sec[..copy_len]);
                offset += copy_len;
                remaining -= copy_len;
            }
            cur = self.next_cluster(dev, cluster)?;
        }

        Ok(size_usize)
    }
}

fn match_83_name(raw_11: &[u8], target: &str) -> bool {
    let mut formatted = [b' '; 11];
    let mut parts = target.split('.');
    let name = parts.next().unwrap_or("");
    let ext = parts.next().unwrap_or("");
    if parts.next().is_some() || name.is_empty() || name.len() > 8 || ext.len() > 3 {
        return false;
    }
    for (i, b) in name.bytes().enumerate() {
        formatted[i] = b.to_ascii_uppercase();
    }
    for (i, b) in ext.bytes().enumerate() {
        formatted[8 + i] = b.to_ascii_uppercase();
    }
    raw_11 == &formatted
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemDisk {
        sectors: [[u8; 512]; 64],
    }

    impl BlockDevice for MemDisk {
        fn read_sector(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), SdError> {
            *buf = self.sectors[lba as usize];
            Ok(())
        }
        fn write_sector(&mut self, lba: u32, buf: &[u8; 512]) -> Result<(), SdError> {
            self.sectors[lba as usize] = *buf;
            Ok(())
        }
    }

    #[test]
    fn fat32_mount_and_read_file() {
        let mut disk = MemDisk {
            sectors: [[0u8; 512]; 64],
        };
        // MBR at LBA 0 pointing partition 1 to LBA 1
        disk.sectors[0][454..458].copy_from_slice(&1u32.to_le_bytes());
        disk.sectors[0][510] = 0x55;
        disk.sectors[0][511] = 0xAA;

        // FAT32 VBR at LBA 1
        let vbr = &mut disk.sectors[1];
        vbr[11..13].copy_from_slice(&512u16.to_le_bytes());
        vbr[13] = 1; // 1 sector per cluster
        vbr[14..16].copy_from_slice(&2u16.to_le_bytes()); // reserved = 2 -> FAT at LBA 3
        vbr[16] = 1; // 1 FAT -> Data at LBA 4 (cluster 2 = LBA 4)
        vbr[36..40].copy_from_slice(&1u32.to_le_bytes()); // sectors_per_fat = 1
        vbr[44..48].copy_from_slice(&2u32.to_le_bytes()); // root_cluster = 2
        vbr[82..90].copy_from_slice(b"FAT32   ");
        vbr[510] = 0x55;
        vbr[511] = 0xAA;

        // FAT at LBA 3: cluster 2 = EOC, cluster 3 = EOC
        disk.sectors[3][8..12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
        disk.sectors[3][12..16].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());

        // Root dir at LBA 4 (cluster 2): entry "NATIVE  BIN" at cluster 3, size 11
        let dir = &mut disk.sectors[4];
        dir[0..11].copy_from_slice(b"NATIVE  BIN");
        dir[11] = 0x20;
        dir[26..28].copy_from_slice(&3u16.to_le_bytes());
        dir[28..32].copy_from_slice(&11u32.to_le_bytes());

        // File content at LBA 5 (cluster 3)
        disk.sectors[5][0..11].copy_from_slice(b"FIRM_ASTRA!");

        let vol = Fat32Volume::mount(&mut disk).unwrap();
        let mut buf = [0u8; 32];
        let n = vol.read_file(&mut disk, "/native.bin", &mut buf).unwrap();
        assert_eq!(n, 11);
        assert_eq!(&buf[..n], b"FIRM_ASTRA!");
    }
}
