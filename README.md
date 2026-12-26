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

## v2.0 新功能

5. **立體 3D 雙緩衝桌面 (`os-shell::desktop_ui`)**：上螢幕依 3D 滑桿產生左右眼視差，內建 3 套主題，下螢幕為觸控圖示格。
6. **Astra 系統覆蓋選單 (`os-shell::overlay`)**：遊戲中按 `L + ↓ + Select` 叫出；支援 New 3DS 804 MHz + L2 快取超頻（PTMSYSM `0x0818`）、24-bit BMP 截圖（自動轉正）、夜間濾鏡、私服策略切換與強制結束。
7. **互動模擬器**：`astra3ds_console_studio.html` 可在瀏覽器中完整體驗 New 3DS XL 外觀、注音/拼音輸入、商店與覆蓋選單。

## 模組一覽

| Crate | 說明 |
| :--- | :--- |
| `crates/os-firm` | `.firm` 512-byte 檔頭、ARM9 組語入口、「星夜青金」雙星像素 Logo 開機選單與 I2C 電源驅動 |
| `crates/os-ime` | 大千注音 + 拼音雙輸入引擎、`R3DC` v2 零拷貝萬字詞庫載入器、320×240 觸控鍵盤與 `UTF-16LE` 輸出 |
| `crates/os-loader` | Horizon ARM11 `svc` 與 CP15 TLS IPC 協定、`srv:` / `am:u` / `ns:s` / `act:a` 客戶端與動態攔截器 |
| `crates/os-nds` | NDS/DSi 卡帶標頭 `CRC-16` 校驗與 SD 卡 `.nds` (`nds-bootstrap.ini`) 產生啟動器 |
| `crates/os-net` | Pretendo + Brewtendo 雙私服帳號槽隔離路由器與 `.rodata` 原地安全網址修補器 |
| `crates/os-pkg` | `cam:u` QR 掃碼 `1:1:3:1:1` 定位、`http:C` 串流下載器與開源 `UniStore` 解析器 |
| `crates/os-shell` | 系統主桌面、全區遊戲 IPC 啟動器與全系統整合模擬測試程式 |

## 一鍵建置與測試

```bash
./tools/build_sdcard.sh
```

編譯完成後可直接將 `sdcard/` 內的 `luma/payloads/astra3ds_os.firm` 與 `rust3ds/dict/cjk_full.bin` 複製至 3DS SD 卡根目錄使用。
