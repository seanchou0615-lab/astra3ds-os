#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SYSROOT="$(rustc --print sysroot)"
RUST_LLD="$(find "$SYSROOT" -name rust-lld | head -n 1)"
LLVM_OBJCOPY="$(find "$SYSROOT" -name llvm-objcopy | head -n 1)"
DKP_TOOLS="/opt/devkitpro/tools/bin"

if [[ ! -f assets/unihan_big5_13k.tsv ]]; then
    echo "[0/6] 從 Unicode 官方 Unihan 匯入台灣 Big5 13,000+ 繁簡注音/拼音詞表..."
    python3 tools/import_unihan_big5.py
fi

echo "[1/6] 編譯 R3DC v2 零拷貝萬字詞庫 -> sdcard/rust3ds/dict/cjk_full.bin"
python3 tools/build_cjk_dict.py --tsv assets/unihan_big5_13k.tsv -o sdcard/rust3ds/dict/cjk_full.bin

echo "[2/6] 交叉編譯 Astra3DS 星雙系統 ARM946E-S (armv5te-none-eabi) 裸機核心..."
RUSTC_BOOTSTRAP=1 \
CARGO_TARGET_ARMV5TE_NONE_EABI_LINKER="$RUST_LLD" \
CARGO_TARGET_ARMV5TE_NONE_EABI_RUSTFLAGS="-C link-arg=-Tcrates/os-firm/arm9.ld -C panic=abort" \
cargo build -Z build-std=core --release --target armv5te-none-eabi -p os-firm --bin arm9_firm

ARM9_ELF="target/armv5te-none-eabi/release/arm9_firm"
ARM9_BIN="target/armv5te-none-eabi/release/arm9_firm.bin"
"$LLVM_OBJCOPY" -O binary "$ARM9_ELF" "$ARM9_BIN"

echo "[3/6] 封裝 3DS 實機可開機 .firm -> sdcard/luma/payloads/astra3ds_os.firm"
rm -f sdcard/luma/payloads/rust3ds_os.firm
python3 tools/pack_firm.py --arm9 "$ARM9_BIN" -o sdcard/luma/payloads/astra3ds_os.firm

echo "[4/6] 交叉編譯 Homebrew (.3dsx) 與 FBI 安裝檔 (.cia)..."
RUSTC_BOOTSTRAP=1 \
CARGO_TARGET_ARMV6K_NINTENDO_3DS_LINKER="$RUST_LLD" \
CARGO_TARGET_ARMV6K_NINTENDO_3DS_RUSTFLAGS="-C link-arg=-Tcrates/os-3dsx/3dsx.ld -C link-arg=--emit-relocs -C panic=abort" \
cargo build -Z build-std=core --release --target armv6k-nintendo-3ds -p os-3dsx --bin astra3ds_os

mkdir -p sdcard/3ds/Astra3DS-OS sdcard/cias
"$DKP_TOOLS/smdhtool" --create "Astra3DS OS v2.0" "Chinese IME + Dual Private Servers" "Astra3DS Team" crates/os-3dsx/icon.png sdcard/3ds/Astra3DS-OS/Astra3DS-OS.smdh
"$DKP_TOOLS/3dsxtool" target/armv6k-nintendo-3ds/release/astra3ds_os.elf sdcard/3ds/Astra3DS-OS/Astra3DS-OS.3dsx --smdh=sdcard/3ds/Astra3DS-OS/Astra3DS-OS.smdh
"$DKP_TOOLS/makerom" -f cia -o sdcard/cias/Astra3DS-OS.cia -elf target/armv6k-nintendo-3ds/release/astra3ds_os.elf -rsf crates/os-3dsx/astra3ds.rsf -icon sdcard/3ds/Astra3DS-OS/Astra3DS-OS.smdh -DAPP_ENCRYPTED=false

echo "[5/6] 封裝實機 SD 卡發行壓縮包 -> release/astra3ds-os-v2.0-sdcard.zip & Astra3DS-OS.cia"
mkdir -p release
rm -f release/astra3ds-os-v2.0-sdcard.zip release/Astra3DS-OS.cia
cp sdcard/cias/Astra3DS-OS.cia release/Astra3DS-OS.cia
(cd sdcard && zip -qr ../release/astra3ds-os-v2.0-sdcard.zip .)

echo "[6/6] 執行全模組單元測試與萬字詞庫/雙私服/QR 模擬驗證..."
cargo test --quiet
cargo run --quiet -p os-shell
