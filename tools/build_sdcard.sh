#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SYSROOT="$(rustc --print sysroot)"
RUST_LLD="$(find "$SYSROOT" -name rust-lld | head -n 1)"
LLVM_OBJCOPY="$(find "$SYSROOT" -name llvm-objcopy | head -n 1)"

if [[ ! -f assets/unihan_big5_13k.tsv ]]; then
    echo "[0/5] 從 Unicode 官方 Unihan 匯入台灣 Big5 13,000+ 繁簡注音/拼音詞表..."
    python3 tools/import_unihan_big5.py
fi

echo "[1/5] 編譯 R3DC v2 零拷貝萬字詞庫 -> sdcard/rust3ds/dict/cjk_full.bin"
python3 tools/build_cjk_dict.py --tsv assets/unihan_big5_13k.tsv -o sdcard/rust3ds/dict/cjk_full.bin

echo "[2/5] 交叉編譯 Astra3DS 星雙系統 ARM946E-S (armv5te-none-eabi) 裸機核心..."
RUSTC_BOOTSTRAP=1 \
CARGO_TARGET_ARMV5TE_NONE_EABI_LINKER="$RUST_LLD" \
CARGO_TARGET_ARMV5TE_NONE_EABI_RUSTFLAGS="-C link-arg=-Tcrates/os-firm/arm9.ld -C panic=abort" \
cargo build -Z build-std=core --release --target armv5te-none-eabi -p os-firm --bin arm9_firm

ARM9_ELF="target/armv5te-none-eabi/release/arm9_firm"
ARM9_BIN="target/armv5te-none-eabi/release/arm9_firm.bin"
"$LLVM_OBJCOPY" -O binary "$ARM9_ELF" "$ARM9_BIN"

echo "[3/5] 封裝 3DS 實機可開機 .firm -> sdcard/luma/payloads/astra3ds_os.firm"
rm -f sdcard/luma/payloads/rust3ds_os.firm
python3 tools/pack_firm.py --arm9 "$ARM9_BIN" -o sdcard/luma/payloads/astra3ds_os.firm

echo "[4/5] 封裝實機 SD 卡發行壓縮包 -> release/astra3ds-os-v1.0-sdcard.zip"
mkdir -p release
rm -f release/astra3ds-os-v1.0-sdcard.zip
(cd sdcard && zip -qr ../release/astra3ds-os-v1.0-sdcard.zip .)

echo "[5/5] 執行全模組單元測試與萬字詞庫/雙私服/QR 模擬驗證..."
cargo test --quiet
cargo run --quiet -p os-shell
