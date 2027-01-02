# 星雙系統 Astra3DS OS v2.0

以 **Rust (`#![no_std]`)** 打造的 Nintendo 3DS 自製微核心擴充系統，結合**雙核心（ARM9 + ARM11）**、**雙螢幕星夜青金介面**、**注音 + 拼音雙中文輸入（內建台灣 Big5 13,059 萬字詞庫）** 與 **Pretendo + Brewtendo 雙私服智慧分流**。

## 核心特色

1. **100% 原版 3DS / GBA 相容與完整 NDS 雙軌支援 (`os-loader` + `os-nds`)**：
   - 保留 `NATIVE_FIRM` / `TWL_FIRM` / `AGB_FIRM` 全硬體相容與全域跨區解鎖（Region-Free）。
   - 支援實體 Slot-1 NDS/DSi 卡帶標頭 `CRC-16` 驗證直開，以及透過開源 `nds-bootstrap` 直接啟動 SD 卡上的 `.nds` 檔案（支援 TWL 133MHz 加速）。
2. **全系統與原版遊戲內預設萬字中文輸入 (`os-ime`)**：
   - 內建台灣標準**大千式 41 鍵注音**與 **QWERTY 拼音** 3DS 下螢幕（320×240）觸控鍵盤。
   - 附帶由官方 Unicode Unihan 編譯的 **`R3DC` v2 零拷貝台灣 Big5 全字集詞庫 (`sdcard/rust3ds/dict/cjk_full.bin`)**，涵蓋 **13,059 個繁體字（含簡體對照）與 1,329 組音節**，並依常用字優先排序。
   - 自動攔截各區原廠 `swkbd` 系統鍵盤呼叫並回傳 `UTF-16LE` 共享記憶體字串給商業遊戲。
3. **原生整合 Pretendo + Brewtendo 雙私服智慧分流 (`os-net`)**：
   - 開機動態修補 `ac` 模組已失效的 `conntest.nintendowifi.net`，徹底解決 3DS Wi-Fi 誤判離線問題。
   - **ACT 帳號槽嚴格隔離**：一般連線對戰遊戲自動走 **Pretendo Network (`Slot 2` PNID)**；開啟 **Nintendo eShop** 或 **徽章夾娃娃機（Badge Arcade）** 時自動切換至 **Brewtendo Network (`Slot 3` Axiom + Proxy)**。
4. **外鏡頭 QR Code 掃碼下載與開源軟體商店 (`os-pkg`)**：
   - 透過 `cam:u` 啟動外鏡頭掃描 QR Code，並由 `http:C` 安全下載合法無 DRM 開源套件（`.3dsx`、`.nds`、`.unistore`、`.r3dc`、`.firm`），預設相容 **Universal-Updater (`Universal-DB`)**。

## v2.0 新功能與極致資源優化

5. **PS2 星雲與極簡風立體 3D 桌面 (`os-firm::desktop` / `os-shell::desktop_ui`)**：上螢幕依 3D 滑桿產生無除法移位左右眼視差，內建 PS2 星雲、極簡純白、極簡霧灰主題，下螢幕為觸控圖示格。
6. **首次開機引導 (OOBE) 與用戶名稱 / 雙私服登入 (`os-firm::oobe` / `os-net::AccountManager`)**：首次啟動自動偵測 Old 3DS / New 3DS 機型並引導設定 O3DS 96MB 擴展記憶體、中文輸入、雙私服策略與主題；內建玩家暱稱與 Pretendo (Slot 2) / Brewtendo (Slot 3) 獨立登入雜湊憑證管理。
7. **Astra 系統覆蓋選單 (`os-shell::overlay`)**：按 `L + ↓ + Select` 叫出；支援 Old 3DS Mode 3 (96 MB) 記憶體解鎖（APT:U `0x004F`）、New 3DS 804 MHz + L2 超頻（PTMSYSM `0x0818`）、24-bit BMP 截圖、夜間護眼濾鏡與私服切換。
8. **全平台資源與體積深度優化**：
   - Workspace LTO + `opt-level = "z"` 極致編譯瘦身與 `.3dsx` `.bss` 靜態緩衝區削減 288 KB。
   - 3DS 旋轉 90° `BGR8` 直行連續記憶體填色、開機選單與覆蓋選單局部髒矩形重繪（省 >90% VRAM 頻寬）。
   - ARM9 無硬體除法之 32-bit 相位累加器 BGM 合成、I-Cache 待機退避與 SPI3 觸控切頁快取/節流。
   - FAT32 單磁區 FAT 表快取、連續叢集合併零拷貝直讀與 SDMMC `CMD18` 多區塊傳輸。
   - `R3DC` v2 字串池去重壓縮與 `O(log N)` 注音二分搜尋（免除萬字線性掃描）。
9. **系統內建裸眼 3D 可玩遊戲《星雙戰機 3D》與 `APT:U` 實機卡帶啟動 (`os-firm::game` / `os-loader::AptClient`)**：
   - 韌體（`.firm` / `.3dsx` / `.cia`）內建零堆積配置 `#![no_std]` 雙螢幕 60 FPS 立體視差射擊遊戲《星雙戰機 3D》，支援十字鍵、L/R、A 雷射、X 超新星必殺與下螢幕戰術觸控雷達直控。
   - Userland 載入器新增標準 `apt:U` `PrepareToDoApplicationJump` (`0x0031`) + `DoApplicationJump` (`0x0032`)，可從 FBI 安裝之 `.cia` / `.3dsx` 桌面直接跳轉啟動 Slot-1 實體卡帶與 SD/NAND 已安裝 3DS 遊戲。

## 模組一覽

| Crate | 說明 |
| :--- | :--- |
| `crates/os-firm` | `.firm` 512-byte 檔頭、ARM9 組語入口、OOBE 引導、開機選單、3D 桌面、內建《星雙戰機 3D》遊戲引擎、SDMMC/FAT32 與 I2C/SPI3 驅動 |
| `crates/os-3dsx` | Homebrew Launcher (`.3dsx`) 與 FBI 可直接安裝之 `.cia` 實機封裝入口 |
| `crates/os-ime` | 大千注音 + 拼音雙輸入引擎、`R3DC` v2 零拷貝 `O(log N)` 二分搜尋萬字詞庫、320×240 觸控鍵盤與 `UTF-16LE` 輸出 |
| `crates/os-loader` | Horizon ARM11 `svc` 與 CP15 TLS IPC 協定、`srv:` / `am:u` / `ns:s` / `apt:U` / `act:a` 實機卡帶跳轉啟動客戶端與動態攔截器 |
| `crates/os-nds` | NDS/DSi 卡帶標頭 `CRC-16` 校驗與 SD 卡 `.nds` (`nds-bootstrap.ini`) 產生啟動器 |
| `crates/os-net` | Pretendo + Brewtendo 雙私服帳號槽隔離路由器、帳號登入管理員與 `.rodata` 首字元跳躍網址修補器 |
| `crates/os-pkg` | `cam:u` QR 掃碼 `1:1:3:1:1` 定位、`http:C` 串流下載器與開源 `UniStore` 解析器 |
| `crates/os-shell` | 系統主桌面、O3DS 96MB / N3DS 804MHz 覆蓋選單與全系統整合模擬驗證程式 |

## 一鍵建置與實機安裝

```bash
./tools/build_sdcard.sh
```

編譯完成後會自動產出：
- **FBI 安裝檔**：`release/Astra3DS-OS.cia`（或 `sdcard/cias/Astra3DS-OS.cia`，用 FBI 選 `Install CIA` 即可安裝至桌面）
- **Homebrew Launcher 執行檔**：`sdcard/3ds/Astra3DS-OS/Astra3DS-OS.3dsx`
- **Luma Chainloader 裸機核心**：`sdcard/luma/payloads/astra3ds_os.firm`（開機按住 `START` 啟動）
- **萬字中文詞庫**：`sdcard/rust3ds/dict/cjk_full.bin`
