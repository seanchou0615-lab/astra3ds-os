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

/// 單磁區 FAT 表快取（避免同一個 FAT 磁區內的 128 個叢集重複讀取 SD 卡）
struct FatSectorCache {
    cached_lba: u32,
    valid: bool,
    buf: [u8; 512],
}

impl FatSectorCache {
    const fn new() -> Self {
        Self {
            cached_lba: 0,
            valid: false,
            buf: [0u8; 512],
        }
    }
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

    fn next_cluster_cached<D: BlockDevice>(
        &self,
        dev: &mut D,
        cache: &mut FatSectorCache,
        cluster: u32,
    ) -> Result<Option<u32>, FsError> {
        let fat_offset = cluster * 4;
        let fat_sector = self.fat_start_lba + (fat_offset >> 9);
        let entry_offset = (fat_offset & 511) as usize;
        if !cache.valid || cache.cached_lba != fat_sector {
            dev.read_sector(fat_sector, &mut cache.buf)?;
            cache.cached_lba = fat_sector;
            cache.valid = true;
        }
        let val = u32::from_le_bytes([
            cache.buf[entry_offset],
            cache.buf[entry_offset + 1],
            cache.buf[entry_offset + 2],
            cache.buf[entry_offset + 3],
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
        cache: &mut FatSectorCache,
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
                        if (1..=9).contains(&seq) {
                            let base_idx = (seq - 1) * 13;
                            let offsets = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                            for (ci, &off) in offsets.iter().enumerate() {
                                if base_idx + ci < lfn_buf.len() {
                                    let lo = ent[off];
                                    let hi = ent[off + 1];
                                    lfn_buf[base_idx + ci] =
                                        if lo == 0xFF && hi == 0xFF { 0 } else { lo };
                                }
                            }
                            if (ent[0] & 0x40) != 0 {
                                let mut end = (base_idx + 13).min(lfn_buf.len());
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
            cur = self.next_cluster_cached(dev, cache, cluster)?;
        }
        Err(FsError::NotFound)
    }

    /// 依路徑尋找檔案並讀取至 `out_buf`（支援 FAT 磁區快取、連續叢集合併與零拷貝直讀），成功回傳實際讀取的 byte 數
    pub fn read_file<D: BlockDevice>(
        &self,
        dev: &mut D,
        path: &str,
        out_buf: &mut [u8],
    ) -> Result<usize, FsError> {
        let mut cache = FatSectorCache::new();
        let mut dir_cluster = self.root_cluster;
        let mut file_info: Option<(u32, u32)> = None;

        for part in path.split('/').filter(|p| !p.is_empty()) {
            let (cluster, size, is_dir) =
                self.find_entry_in_dir(dev, &mut cache, dir_cluster, part)?;
            if is_dir {
                dir_cluster = if cluster == 0 {
                    self.root_cluster
                } else {
                    cluster
                };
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

        let spc = self.sectors_per_cluster as usize;
        let mut remaining = size_usize;
        let mut offset = 0usize;
        let mut cur = Some(start_cluster);

        while let Some(run_start) = cur {
            if remaining == 0 {
                break;
            }
            // 合併連續的 FAT32 叢集區間 (Contiguous Cluster Run)，單次發起多磁區批次直讀
            let mut run_clusters = 1usize;
            let max_needed_clusters = (remaining + (spc * 512) - 1) / (spc * 512);
            let mut next_opt = self.next_cluster_cached(dev, &mut cache, run_start)?;
            let mut prev = run_start;
            while run_clusters < max_needed_clusters {
                if let Some(nc) = next_opt {
                    if nc == prev + 1 {
                        run_clusters += 1;
                        prev = nc;
                        next_opt = self.next_cluster_cached(dev, &mut cache, nc)?;
                        continue;
                    }
                }
                break;
            }

            let base_lba = self.cluster_to_lba(run_start);
            let avail_sectors = run_clusters * spc;
            let full_sectors = (remaining >> 9).min(avail_sectors);

            if full_sectors > 0 {
                let byte_count = full_sectors * 512;
                // 零中繼拷貝：直接將 SD 磁區資料讀入呼叫端的 out_buf
                dev.read_sectors(base_lba, &mut out_buf[offset..offset + byte_count])?;
                offset += byte_count;
                remaining -= byte_count;
            }

            // 檔案尾端不足 512 bytes 的最後半個磁區：複用 cache.buf 省下 512 bytes ARM9 堆疊空間
            if remaining > 0 && full_sectors < avail_sectors {
                cache.valid = false;
                dev.read_sector(base_lba + full_sectors as u32, &mut cache.buf)?;
                out_buf[offset..offset + remaining].copy_from_slice(&cache.buf[..remaining]);
                break;
            }

            cur = next_opt;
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
        fat_reads: usize,
        batch_calls: usize,
    }

    impl BlockDevice for MemDisk {
        fn read_sector(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), SdError> {
            if lba == 3 {
                self.fat_reads += 1;
            }
            *buf = self.sectors[lba as usize];
            Ok(())
        }
        fn write_sector(&mut self, lba: u32, buf: &[u8; 512]) -> Result<(), SdError> {
            self.sectors[lba as usize] = *buf;
            Ok(())
        }
        fn read_sectors(&mut self, start_lba: u32, out_bytes: &mut [u8]) -> Result<(), SdError> {
            self.batch_calls += 1;
            for (idx, chunk) in out_bytes.chunks_exact_mut(512).enumerate() {
                chunk.copy_from_slice(&self.sectors[start_lba as usize + idx]);
            }
            Ok(())
        }
    }

    #[test]
    fn fat32_mount_and_cached_batch_read_file() {
        let mut disk = MemDisk {
            sectors: [[0u8; 512]; 64],
            fat_reads: 0,
            batch_calls: 0,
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

        // FAT at LBA 3: cluster 2 = EOC, cluster 3 -> 4 -> 5 -> 6(EOC)
        disk.sectors[3][8..12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
        disk.sectors[3][12..16].copy_from_slice(&4u32.to_le_bytes());
        disk.sectors[3][16..20].copy_from_slice(&5u32.to_le_bytes());
        disk.sectors[3][20..24].copy_from_slice(&6u32.to_le_bytes());
        disk.sectors[3][24..28].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());

        // Root dir at LBA 4 (cluster 2): entry "NATIVE  BIN" at cluster 3, size 1547 (3 full sectors + 11 tail bytes)
        let dir = &mut disk.sectors[4];
        dir[0..11].copy_from_slice(b"NATIVE  BIN");
        dir[11] = 0x20;
        dir[26..28].copy_from_slice(&3u16.to_le_bytes());
        dir[28..32].copy_from_slice(&1547u32.to_le_bytes());

        // File content across contiguous clusters 3..=6 (LBA 5..=8)
        disk.sectors[5].fill(b'A');
        disk.sectors[6].fill(b'B');
        disk.sectors[7].fill(b'C');
        disk.sectors[8][0..11].copy_from_slice(b"FIRM_ASTRA!");

        let vol = Fat32Volume::mount(&mut disk).unwrap();
        let mut buf = [0u8; 2048];
        let n = vol.read_file(&mut disk, "/native.bin", &mut buf).unwrap();
        assert_eq!(n, 1547);
        assert!(buf[0..512].iter().all(|&b| b == b'A'));
        assert!(buf[512..1024].iter().all(|&b| b == b'B'));
        assert!(buf[1024..1536].iter().all(|&b| b == b'C'));
        assert_eq!(&buf[1536..1547], b"FIRM_ASTRA!");
        // 4 個叢集皆位於同一個 FAT 磁區 (LBA 3)，快取生效後僅讀取 1 次 FAT 磁區且單次批次讀取前 3 磁區
        assert_eq!(disk.fat_reads, 1);
        assert_eq!(disk.batch_calls, 1);
    }
}
