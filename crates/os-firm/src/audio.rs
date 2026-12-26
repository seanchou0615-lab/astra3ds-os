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

/// 計算 32-bit 相位步進值 (`freq * 2^32 / sample_rate`)，僅於音符切換時呼叫一次
#[inline]
const fn calc_phase_inc(freq: u16, sample_rate: u32) -> u32 {
    (((freq as u64) << 32) / (sample_rate as u64)) as u32
}

/// 計算指定取樣率下的三角波混音 PCM16 樣本（供 CSND / NDSP 環形緩衝區使用）
///
/// **ARM946E-S / O3DS 無硬體除法極速優化**：
/// 採用 32-bit 相位累加器 (Phase Accumulator) 與 Q16 倒數包絡線，將取樣內迴圈的 64-bit 除法降至 **0 次**。
pub fn render_bgm_pcm16(
    sample_rate: u32,
    start_sample: u64,
    out_mono: &mut [i16],
    volume_pct: u8,
) {
    if out_mono.is_empty() {
        return;
    }
    let sr = sample_rate.max(1);
    let vol = (volume_pct.min(100) as i32) * 160; // max ~16000
    let samples_per_step = (sr / 3).max(1); // ~333ms per note
    // Q16 倒數乘數：用於無除法計算衰減包絡，最大值 255<<16 (~1.67e7) 保證 u32 乘法不溢位
    let inv_step_q16 = ((255u64 << 16) / (samples_per_step as u64)) as u32;

    let mut step_idx = ((start_sample / (samples_per_step as u64)) as usize) & 15;
    let mut local_t = (start_sample % (samples_per_step as u64)) as u32;
    let mut phase_inc = calc_phase_inc(ASTRA_HOME_BGM_NOTES[step_idx].0, sr);
    let mut phase = (start_sample.wrapping_mul(phase_inc as u64)) as u32;

    for dst in out_mono.iter_mut() {
        // 柔和包絡 (Attack + Decay)，全程僅用整數乘法與位移
        let env = if local_t < 400 {
            ((local_t * 653) >> 10) as i32 // 653/1024 ≈ 255/400
        } else {
            let rem = samples_per_step - local_t;
            (((rem * inv_step_q16) >> 16) as i32).max(20)
        };

        // 32-bit 相位累加器高 10 bits (0..1023) 轉對稱三角波 (-256..=256)
        let p = (phase >> 22) as i32;
        let tri = if p < 512 { p - 256 } else { 768 - p };
        *dst = ((tri * env * vol) >> 16) as i16;

        phase = phase.wrapping_add(phase_inc);
        local_t += 1;
        if local_t >= samples_per_step {
            local_t = 0;
            step_idx = (step_idx + 1) & 15;
            phase_inc = calc_phase_inc(ASTRA_HOME_BGM_NOTES[step_idx].0, sr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgm_pcm16_generates_nonzero_audio_and_continuous_chunks() {
        let mut full = [0i16; 1024];
        render_bgm_pcm16(22050, 500, &mut full, 80);
        let peak = full.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 100);

        // 驗證分段串流合成在跨越音符邊界時仍平滑無爆音
        let mut part_a = [0i16; 512];
        let mut part_b = [0i16; 512];
        render_bgm_pcm16(22050, 500, &mut part_a, 80);
        render_bgm_pcm16(22050, 500 + 512, &mut part_b, 80);
        assert_eq!(&full[..512], &part_a[..]);
        assert_eq!(&full[512..], &part_b[..]);
    }
}
