#!/usr/bin/env python3
"""
pack_firm.py — 3DS 原生 .firm 韌體映像打包器
將編譯好的 ARM9 裸機核心 binary 與 ARM11 待命/協同核心 binary 包裝為可由
boot9strap / Luma3DS Chainloader (`/luma/payloads/*.firm`) 直接開機的 512-byte Header `.firm` 檔。
"""

import argparse
import hashlib
import struct
from pathlib import Path

FIRM_MAGIC = b"FIRM"
HEADER_SIZE = 0x200
ALIGN = 0x200

# 預設 ARM11 MPCore WFI 待命機器碼 (ARMv6K little-endian):
#   cpsid aif        (0xF10C01C0)
#   wfi              (0xE320F003)
#   b -8             (0xEAFFFFFD)
DEFAULT_ARM11_STUB = struct.pack("<III", 0xF10C01C0, 0xE320F003, 0xEAFFFFFD)


def align_up(val: int, align: int = ALIGN) -> int:
    return (val + align - 1) & ~(align - 1)


def pack_firm(
    arm9_bin: bytes,
    arm11_bin: bytes = DEFAULT_ARM11_STUB,
    arm9_addr: int = 0x08006000,
    arm11_addr: int = 0x1FF80000,
) -> bytes:
    if not arm9_bin:
        raise ValueError("ARM9 payload cannot be empty")

    # 區段對齊至 0x200 bytes
    sec0_raw = arm9_bin.ljust(align_up(len(arm9_bin)), b"\x00")
    sec1_raw = arm11_bin.ljust(align_up(len(arm11_bin)), b"\x00")

    sec0_offset = HEADER_SIZE
    sec1_offset = sec0_offset + len(sec0_raw)

    sections = [
        # (offset, load_addr, size, copy_method: 0=NDMA, 1=XDMA, 2=CPU memcpy, data)
        (sec0_offset, arm9_addr, len(sec0_raw), 0, sec0_raw),
        (sec1_offset, arm11_addr, len(sec1_raw), 1, sec1_raw),
    ]

    header = bytearray(HEADER_SIZE)
    header[0x00:0x04] = FIRM_MAGIC
    struct.pack_into("<I", header, 0x04, 0)           # boot priority
    struct.pack_into("<I", header, 0x08, arm11_addr)  # ARM11 entry
    struct.pack_into("<I", header, 0x0C, arm9_addr)   # ARM9 entry

    for idx, (offset, addr, size, copy_method, raw) in enumerate(sections):
        base = 0x40 + idx * 0x30
        digest = hashlib.sha256(raw).digest()
        struct.pack_into("<IIII", header, base, offset, addr, size, copy_method)
        header[base + 0x10 : base + 0x30] = digest

    # 0x100..0x200 為 RSA-2048 簽章區（Luma Chainloader / B9S 外部 payload 不驗原廠私鑰，填 0 即可）
    return bytes(header) + sec0_raw + sec1_raw


def main() -> None:
    parser = argparse.ArgumentParser(description="Pack ARM9/ARM11 binaries into a bootable 3DS .firm image")
    parser.add_argument("--arm9", type=Path, help="Path to raw ARM9 binary (or --demo to generate minimal test payload)")
    parser.add_argument("--arm11", type=Path, help="Optional path to raw ARM11 binary (defaults to safe WFI stub)")
    parser.add_argument("--arm9-addr", type=lambda x: int(x, 0), default=0x08006000)
    parser.add_argument("--arm11-addr", type=lambda x: int(x, 0), default=0x1FF80000)
    parser.add_argument("--demo", action="store_true", help="Emit a minimal self-test ARM9 stub for header verification")
    parser.add_argument("-o", "--output", type=Path, required=True, help="Output .firm file path")
    args = parser.parse_args()

    if args.demo:
        # Minimal ARM9 infinite WFI loop for image layout testing
        arm9_bytes = struct.pack("<III", 0xE3A00000, 0xEE070F90, 0xEAFFFFFD)
    elif args.arm9:
        arm9_bytes = args.arm9.read_bytes()
    else:
        parser.error("Provide --arm9 <bin> or --demo")

    arm11_bytes = args.arm11.read_bytes() if args.arm11 else DEFAULT_ARM11_STUB
    firm_image = pack_firm(arm9_bytes, arm11_bytes, args.arm9_addr, args.arm11_addr)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(firm_image)
    print(f"[pack_firm] Wrote {len(firm_image)} bytes -> {args.output}")
    print(f"  ARM9  entry: 0x{args.arm9_addr:08X} ({len(arm9_bytes)} bytes raw)")
    print(f"  ARM11 entry: 0x{args.arm11_addr:08X} ({len(arm11_bytes)} bytes raw)")


if __name__ == "__main__":
    main()
