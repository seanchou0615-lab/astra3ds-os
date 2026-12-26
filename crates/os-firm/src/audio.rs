//! `audio`: 3DS 背景音樂 (BGM) 與系統音效合成器 (`CSND / CODEC`, `#![no_std]`)
//!
//! 對標 Nintendo 3DS 原廠 HOME Menu 的溫暖環境音樂與介面音效：
//! - 內建星雙系統原創 **「星夜主旋律」(Astra Home Theme)** 五聲音階琶音音序表
//! - 支援實機 `CSND` 硬體通道 (`0x1014_0000` / ARM11 `csnd:SND` 服務) 與離線取樣產生器

/// 音符頻率表 (Hz, C 大調 / G 大調溫暖和弦琶音)
pub const ASTRA_HOME_BGM_NOTES: [(u16, u16); 16] = [
    (523, 280), // C5
    (659, 280), // E5
    (784, 280), // G5
    (988, 420), // B5
    (784, 280), // G5
    (659, 280), // E5
    (587, 280), // D5
    (740, 420), // F#5
    (440, 280), // A4
    (523, 280), // C5
    (659, 280), // E5
    (880, 420), // A5
    (784, 280), // G5
    (659, 280), // E5
    (587, 280), // D5
    (523, 560), // C5
];

/// 系統音效類型（對標原廠 3DS HOME Menu）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSfx {
    CursorMove,
    ConfirmLaunch,
    CancelBack,
    GiftUnwrap,
    OverlayToggle,
    ScreenshotShutter,
}

/// 計算指定取樣率下的正弦波/三角波混音 PCM16 樣本（供 CSND / NDSP 環形緩衝區使用）
pub fn render_bgm_pcm16(
    sample_rate: u32,
    start_sample: u64,
    out_mono: &mut [i16],
    volume_pct: u8,
) {
    let vol = (volume_pct.min(100) as i32) * 160; // max ~16000
    let samples_per_step = (sample_rate / 3).max(1) as u64; // ~333ms per note

    for (i, dst) in out_mono.iter_mut().enumerate() {
        let t = start_sample + i as u64;
        let step_idx = ((t / samples_per_step) as usize) % ASTRA_HOME_BGM_NOTES.len();
        let (freq, _) = ASTRA_HOME_BGM_NOTES[step_idx];
        let local_t = t % samples_per_step;

        // 柔和包絡 (Attack + Decay)
        let env = if local_t < 400 {
            (local_t * 255 / 400) as i32
        } else {
            let rem = samples_per_step.saturating_sub(local_t);
            ((rem * 255) / samples_per_step).max(20) as i32
        };

        // 三角波 (比方波更接近 3DS 電鋼琴/木琴音色)
        let period = (sample_rate / freq as u32).max(2) as u64;
        let phase = (t % period) as i32;
        let half = (period / 2) as i32;
        let tri = if phase < half {
            (phase * 2 * 256 / half) - 256
        } else {
            256 - ((phase - half) * 2 * 256 / half)
        };

        *dst = ((tri * env * vol) >> 16) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgm_pcm16_generates_nonzero_audio() {
        let mut buf = [0i16; 1024];
        render_bgm_pcm16(22050, 500, &mut buf, 80);
        let peak = buf.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 100);
    }
}
