#!/usr/bin/env python3
"""
build_cjk_dict.py — R3DC 零拷貝二進位中文字詞庫編譯器 (`SD:/rust3ds/dict/cjk_full.bin`)

可讀取任意擴充 TSV 詞表 (`注音<TAB>拼音<TAB>繁體候選(|分隔)<TAB>簡體候選(|分隔)`)，
例如將 Rime / libchewing / 萌典萬字表匯入後直接編譯成 3DS `os-ime` 免記憶體配置的 `R3DC` 二進位檔。
若未指定外部 TSV，預設輸出內建高頻繁簡常用字與 3DS 遊戲/連線詞庫！
"""

import argparse
import struct
from pathlib import Path

MAGIC = b"R3DC"
VERSION = 2

# 預設高頻詞表（支援透過 --tsv 合併 13,000+ 完整 Big5/萬字表）
STARTER_ENTRIES = [
    ("ㄋㄧˇ", "ni", "你|妳|擬|尼", "你|妳|拟|尼"),
    ("ㄏㄠˇ", "hao", "好|號|毫|豪", "好|号|毫|豪"),
    ("ㄨㄛˇ", "wo", "我|握|臥", "我|握|卧"),
    ("ㄉㄜ˙", "de", "的|得|地", "的|得|地"),
    ("ㄕˋ", "shi", "是|事|市|試|室|世", "是|事|市|试|室|世"),
    ("ㄅㄨˋ", "bu", "不|部|步|布", "不|部|步|布"),
    ("ㄗㄞˋ", "zai", "在|再|載", "在|再|载"),
    ("ㄧㄡˇ", "you", "有|友|酉", "有|友|酉"),
    ("ㄓㄨㄥ", "zhong", "中|終|鐘|忠", "中|终|钟|忠"),
    ("ㄨㄣˊ", "wen", "文|聞|紋|蚊", "文|闻|纹|蚊"),
    ("ㄊㄞˊ", "tai", "台|臺|抬|颱", "台|抬|台"),
    ("ㄨㄢ", "wan", "灣|彎|灣", "湾|弯"),
    ("ㄨㄢˊ", "wan", "玩|完|頑|丸", "玩|完|顽|丸"),
    ("ㄖㄣˋ", "ren", "任|認|刃", "任|认|刃"),
    ("ㄊㄧㄢ", "tian", "天|添", "天|添"),
    ("ㄊㄤˊ", "tang", "堂|糖|唐|塘", "堂|糖|唐|塘"),
    ("ㄙ", "si", "私|司|思|斯|絲", "私|司|思|斯|丝"),
    ("ㄈㄨˊ", "fu", "服|福|符|浮|扶", "服|福|符|浮|扶"),
    ("ㄑㄧˋ", "qi", "器|氣|棄|汽", "器|气|弃|汽"),
    ("ㄌㄧㄢˊ", "lian", "連|聯|憐|蓮", "连|联|怜|莲"),
    ("ㄒㄧㄢˋ", "xian", "線|現|限|獻|縣", "线|现|限|献|县"),
    ("ㄨㄤˇ", "wang", "網|往|枉", "网|往|枉"),
    ("ㄌㄨˋ", "lu", "路|錄|陸|鹿", "路|录|陆|鹿"),
    ("ㄧㄡˊ", "you", "遊|由|油|郵|尤", "游|由|油|邮|尤"),
    ("ㄒㄧˋ", "xi", "戲|系|細", "戏|系|细"),
    ("ㄊㄨㄥˇ", "tong", "統|桶|筒|統", "统|桶|筒"),
    ("ㄗˋ", "zi", "自|字|漬", "自|字|渍"),
    ("ㄓˋ", "zhi", "製|制|智|治|至|志", "制|智|治|至|志"),
    ("ㄅㄠˇ", "bao", "寶|保|飽|堡", "宝|保|饱|堡"),
    ("ㄎㄜˇ", "ke", "可|渴|克", "可|渴|克"),
    ("ㄇㄥˋ", "meng", "夢|孟|猛", "梦|孟|猛"),
    ("ㄇㄚˇ", "ma", "瑪|馬|碼|螞", "玛|马|码|蚂"),
    ("ㄌㄧˋ", "li", "利|力|歷|立|麗", "利|力|历|立|丽"),
    ("ㄡ", "ou", "歐|鷗|區", "欧|鸥|区"),
    ("ㄙㄞˋ", "sai", "賽|塞", "赛|塞"),
    ("ㄔㄜ", "che", "車|硨", "车"),
    ("ㄇㄛˊ", "mo", "魔|磨|摩|膜", "魔|磨|摩|膜"),
    ("ㄨˋ", "wu", "物|務|誤|霧|勿", "物|务|误|雾|勿"),
    ("ㄌㄧㄝˋ", "lie", "獵|列|烈|裂", "猎|列|烈|裂"),
    ("ㄖㄣˊ", "ren", "人|仁|壬", "人|仁|壬"),
    ("ㄙㄚˋ", "sa", "薩|颯|卅", "萨|飒|卅"),
    ("ㄦˇ", "er", "爾|耳|餌", "尔|耳|饵"),
    ("ㄉㄚˊ", "da", "達|答|打", "达|答|打"),
    ("ㄕㄤ", "shang", "商|傷|湯", "商|伤"),
    ("ㄉㄧㄢˋ", "dian", "店|電|殿|墊", "店|电|殿|垫"),
    ("ㄏㄠˋ", "hao", "號|好|浩|耗", "号|好|浩|耗"),
    ("ㄓㄤˋ", "zhang", "帳|丈|仗|脹", "帐|丈|仗|胀"),
    ("ㄎㄚˇ", "ka", "卡|咔", "卡|咔"),
    ("ㄉㄞˋ", "dai", "帶|代|待|袋", "带|代|待|袋"),
    ("ㄎㄞ", "kai", "開|揩", "开|揩"),
    ("ㄐㄧ", "ji", "機|基|擊|雞|積", "机|基|击|鸡|积"),
    ("ㄍㄨㄢ", "guan", "關|觀|官|冠", "关|观|官|冠"),
]


def load_tsv(path: Path) -> list[tuple[str, str, str, str]]:
    rows = []
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) >= 3:
            zhuyin, pinyin, trad = parts[0], parts[1], parts[2]
            simp = parts[3] if len(parts) >= 4 else trad
            rows.append((zhuyin, pinyin, trad, simp))
    return rows


def merge_and_sort_entries(
    entries: list[tuple[str, str, str, str]],
) -> list[tuple[str, str, str, str]]:
    """合併相同 (注音, 拼音) 詞條（保留高頻詞優先順序並去重候選字），最後依注音 UTF-8 字典序排序以支援 O(log N) 二分搜尋。"""
    merged: dict[tuple[str, str], tuple[list[str], list[str]]] = {}
    for zhuyin, pinyin, trad, simp in entries:
        key = (zhuyin, pinyin)
        t_words = [w for w in trad.split("|") if w]
        s_words = [w for w in simp.split("|") if w]
        if key not in merged:
            # 去除同一詞條內重複字並維持順序
            merged[key] = (list(dict.fromkeys(t_words)), list(dict.fromkeys(s_words)))
        else:
            cur_t, cur_s = merged[key]
            seen_t = set(cur_t)
            for w in t_words:
                if w not in seen_t:
                    cur_t.append(w)
                    seen_t.add(w)
            seen_s = set(cur_s)
            for w in s_words:
                if w not in seen_s:
                    cur_s.append(w)
                    seen_s.add(w)

    out = [
        (z, p, "|".join(t_list), "|".join(s_list))
        for (z, p), (t_list, s_list) in merged.items()
    ]
    out.sort(key=lambda item: (item[0].encode("utf-8"), item[1].encode("utf-8")))
    return out


def compile_r3dc(entries: list[tuple[str, str, str, str]]) -> bytes:
    pool = bytearray()
    records = bytearray()
    intern_cache: dict[bytes, tuple[int, int]] = {}

    def intern(s: str) -> tuple[int, int]:
        b = s.encode("utf-8")
        if len(b) > 65535:
            b = b[:65535]
        cached = intern_cache.get(b)
        if cached is not None:
            return cached
        off = len(pool)
        pool.extend(b)
        res = (off, len(b))
        intern_cache[b] = res
        return res

    for zhuyin, pinyin, trad, simp in entries:
        z_off, z_len = intern(zhuyin)
        p_off, p_len = intern(pinyin)
        t_off, t_len = intern(trad)
        s_off, s_len = intern(simp)
        records.extend(
            struct.pack("<IIIIHHHH", z_off, p_off, t_off, s_off, z_len, p_len, t_len, s_len)
        )

    header_size = 16
    pool_offset = header_size + len(records)
    header = struct.pack("<4sIII", MAGIC, VERSION, len(entries), pool_offset)
    return header + bytes(records) + bytes(pool)


def main() -> None:
    ap = argparse.ArgumentParser(description="Compile TSV lexicon into R3DC zero-copy 3DS dictionary")
    ap.add_argument("--tsv", type=Path, help="Optional external TSV lexicon to merge")
    ap.add_argument("-o", "--output", type=Path, required=True, help="Output .bin dictionary path")
    args = ap.parse_args()

    raw_entries = list(STARTER_ENTRIES)
    if args.tsv:
        raw_entries.extend(load_tsv(args.tsv))

    entries = merge_and_sort_entries(raw_entries)
    blob = compile_r3dc(entries)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(blob)
    print(
        f"[build_cjk_dict] Compiled {len(entries)} sorted/deduped entries ({len(blob)} bytes) -> {args.output}"
    )


if __name__ == "__main__":
    main()
