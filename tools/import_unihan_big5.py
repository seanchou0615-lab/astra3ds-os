#!/usr/bin/env python3
"""
import_unihan_big5.py — 從 Unicode 官方 Unihan 資料庫自動匯入台灣 Big5 全字集 (13,000+ 繁體字 + 簡體對照)
並自動轉換為台灣教育部標準注音符號 (Bopomofo) 與無調號拼音，產出 TSV 供 build_cjk_dict.py 編譯。

特色：
- 依 Big5 第一字面（常用字 5,401 字，A440..C67E）優先排序，其次為第二字面（次常用字 7,652 字，C940..F9D5），
  確保在 3DS 上打字時最常用的正體字永遠排在候選字第一頁！
"""

import re
import urllib.request
import zipfile
from collections import defaultdict
from pathlib import Path

UNIHAN_URL = "https://www.unicode.org/Public/UCD/latest/ucd/Unihan.zip"
CACHE_ZIP = Path("/tmp/Unihan.zip")

# 帶調母音對照表 -> (無調母音, 聲調 1..5)
TONE_VOWELS = {
    "ā": ("a", 1), "á": ("a", 2), "ǎ": ("a", 3), "à": ("a", 4),
    "ē": ("e", 1), "é": ("e", 2), "ě": ("e", 3), "è": ("e", 4),
    "ī": ("i", 1), "í": ("i", 2), "ǐ": ("i", 3), "ì": ("i", 4),
    "ō": ("o", 1), "ó": ("o", 2), "ǒ": ("o", 3), "ò": ("o", 4),
    "ū": ("u", 1), "ú": ("u", 2), "ǔ": ("u", 3), "ù": ("u", 4),
    "ǖ": ("v", 1), "ǘ": ("v", 2), "ǚ": ("v", 3), "ǜ": ("v", 4), "ü": ("v", 5),
    "ń": ("n", 2), "ň": ("n", 3), "ǹ": ("n", 4),
    "ḿ": ("m", 2),
}

TONE_MARKS = {1: "", 2: "ˊ", 3: "ˇ", 4: "ˋ", 5: "˙"}

# 整體音節特例（空韻與獨立音節）
WHOLE_SYLLABLES = {
    "zhi": "ㄓ", "chi": "ㄔ", "shi": "ㄕ", "ri": "ㄖ",
    "zi": "ㄗ", "ci": "ㄘ", "si": "ㄙ",
    "yi": "ㄧ", "wu": "ㄨ", "yu": "ㄩ",
    "ye": "ㄧㄝ", "yue": "ㄩㄝ", "yuan": "ㄩㄢ", "yin": "ㄧㄣ", "yun": "ㄩㄣ", "ying": "ㄧㄥ",
    "ya": "ㄧㄚ", "yo": "ㄧㄛ", "yao": "ㄧㄠ", "you": "ㄧㄡ", "yan": "ㄧㄢ", "yang": "ㄧㄤ",
    "wa": "ㄨㄚ", "wo": "ㄨㄛ", "wai": "ㄨㄞ", "wei": "ㄨㄟ", "wan": "ㄨㄢ", "wen": "ㄨㄣ", "wang": "ㄨㄤ", "weng": "ㄨㄥ",
    "yong": "ㄩㄥ",
    "er": "ㄦ", "a": "ㄚ", "o": "ㄛ", "e": "ㄜ", "ai": "ㄞ", "ei": "ㄟ", "ao": "ㄠ", "ou": "ㄡ",
    "an": "ㄢ", "en": "ㄣ", "ang": "ㄤ", "eng": "ㄥ",
    "hm": "ㄏㄇ", "hng": "ㄏㄥ", "m": "ㄇ", "n": "ㄋ", "ng": "ㄫ",
}

INITIAL_MAP = [
    ("zh", "ㄓ"), ("ch", "ㄔ"), ("sh", "ㄕ"),
    ("b", "ㄅ"), ("p", "ㄆ"), ("m", "ㄇ"), ("f", "ㄈ"),
    ("d", "ㄉ"), ("t", "ㄊ"), ("n", "ㄋ"), ("l", "ㄌ"),
    ("g", "ㄍ"), ("k", "ㄎ"), ("h", "ㄏ"),
    ("j", "ㄐ"), ("q", "ㄑ"), ("x", "ㄒ"),
    ("r", "ㄖ"), ("z", "ㄗ"), ("c", "ㄘ"), ("s", "ㄙ"),
]

FINAL_MAP = {
    "a": "ㄚ", "o": "ㄛ", "e": "ㄜ", "ai": "ㄞ", "ei": "ㄟ", "ao": "ㄠ", "ou": "ㄡ",
    "an": "ㄢ", "en": "ㄣ", "ang": "ㄤ", "eng": "ㄥ",
    "i": "ㄧ", "ia": "ㄧㄚ", "io": "ㄧㄛ", "ie": "ㄧㄝ", "iai": "ㄧㄞ", "iao": "ㄧㄠ",
    "iu": "ㄧㄡ", "ian": "ㄧㄢ", "in": "ㄧㄣ", "iang": "ㄧㄤ", "ing": "ㄧㄥ", "iong": "ㄩㄥ",
    "u": "ㄨ", "ua": "ㄨㄚ", "uo": "ㄨㄛ", "uai": "ㄨㄞ", "ui": "ㄨㄟ",
    "uan": "ㄨㄢ", "un": "ㄨㄣ", "uang": "ㄨㄤ", "ong": "ㄨㄥ",
    "v": "ㄩ", "ve": "ㄩㄝ", "ue": "ㄩㄝ", "van": "ㄩㄢ", "vn": "ㄩㄣ",
}


def strip_tone(accented: str) -> tuple[str, int]:
    tone = 5
    out = []
    for ch in accented.lower():
        if ch in TONE_VOWELS:
            base, t = TONE_VOWELS[ch]
            out.append(base)
            if t != 5:
                tone = t
        elif ch.isalpha():
            out.append(ch)
    # 若完全無調號標記且非輕聲字，預設視為一聲或輕聲（Unihan 一聲皆有 ā/ē/ī/ō/ū，無標記為輕聲 5）
    return "".join(out), tone


def pinyin_to_zhuyin(accented: str) -> tuple[str, str] | None:
    raw_py, tone = strip_tone(accented)
    if not raw_py:
        return None

    if raw_py in WHOLE_SYLLABLES:
        bopo = WHOLE_SYLLABLES[raw_py]
    else:
        init_bopo = ""
        rest = raw_py
        for py_i, zy_i in INITIAL_MAP:
            if raw_py.startswith(py_i):
                init_bopo = zy_i
                rest = raw_py[len(py_i):]
                # j, q, x 後接 u 實為 ü (ㄩ)
                if py_i in ("j", "q", "x") and rest.startswith("u"):
                    rest = "v" + rest[1:]
                break
        if not init_bopo or rest not in FINAL_MAP:
            return None
        bopo = init_bopo + FINAL_MAP[rest]

    # 拼音查詢鍵將 v 同時標準化為 u/v 易打拼法（此處保留標準無調字母，ü -> v 相容鍵盤輸入）
    ascii_py = raw_py
    return bopo + TONE_MARKS[tone], ascii_py


def cp_from_uplus(tok: str) -> str:
    return chr(int(tok[2:], 16))


def main() -> None:
    if not CACHE_ZIP.exists():
        print(f"[Unihan] Downloading {UNIHAN_URL} ...")
        urllib.request.urlretrieve(UNIHAN_URL, CACHE_ZIP)

    big5_code: dict[str, int] = {}
    mandarin: dict[str, list[str]] = {}
    simp_var: dict[str, str] = {}

    with zipfile.ZipFile(CACHE_ZIP, "r") as zf:
        for line in zf.read("Unihan_OtherMappings.txt").decode("utf-8").splitlines():
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) >= 3 and parts[1] == "kBigFive":
                m = re.match(r"([0-9A-Fa-f]{4})", parts[2].strip())
                if m:
                    ch = cp_from_uplus(parts[0])
                    big5_code[ch] = int(m.group(1), 16)

        for line in zf.read("Unihan_Readings.txt").decode("utf-8").splitlines():
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) >= 3 and parts[1] == "kMandarin":
                ch = cp_from_uplus(parts[0])
                # Unihan kMandarin 若有兩岸差異會給兩個值 (zh-Hans zh-Hant)，優先取台灣標準讀音 (最後一個或全部收錄)
                readings = parts[2].split()
                mandarin[ch] = list(reversed(readings))

        for line in zf.read("Unihan_Variants.txt").decode("utf-8").splitlines():
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) >= 3 and parts[1] == "kSimplifiedVariant":
                ch = cp_from_uplus(parts[0])
                first_u = parts[2].split()[0].split("<")[0]
                if first_u.startswith("U+"):
                    simp_var[ch] = cp_from_uplus(first_u)

    # 依 Big5 編碼排序 (0xA440..0xC67E 常用 5401 字優先，接著 0xC940..0xF9D5 次常用 7652 字)
    sorted_chars = sorted(big5_code.keys(), key=lambda c: big5_code[c])

    grouped_trad: dict[tuple[str, str], list[str]] = defaultdict(list)
    grouped_simp: dict[tuple[str, str], list[str]] = defaultdict(list)
    covered_chars = set()

    for ch in sorted_chars:
        readings = mandarin.get(ch, [])
        for rd in readings:
            conv = pinyin_to_zhuyin(rd)
            if not conv:
                continue
            zy, py = conv
            key = (zy, py)
            if ch not in grouped_trad[key]:
                grouped_trad[key].append(ch)
                covered_chars.add(ch)
            sc = simp_var.get(ch, ch)
            if sc not in grouped_simp[key]:
                grouped_simp[key].append(sc)

    out_path = Path("assets/unihan_big5_13k.tsv")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    lines = ["# Big5 13,000+ Traditional/Simplified Chinese Zhuyin+Pinyin Lexicon (Unicode Unihan)"]
    for (zy, py) in sorted(grouped_trad.keys(), key=lambda k: (k[1], k[0])):
        t_str = "|".join(grouped_trad[(zy, py)])
        s_str = "|".join(grouped_simp[(zy, py)])
        lines.append(f"{zy}\t{py}\t{t_str}\t{s_str}")

    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(
        f"[Unihan] Generated {len(grouped_trad)} syllable groups covering "
        f"{len(covered_chars)} unique Big5 Traditional Chinese characters -> {out_path}"
    )


if __name__ == "__main__":
    main()
