//! `game`: 星雙系統內建裸眼 3D 原生遊戲引擎 — **《星雙戰機 3D》(Astra Starfighter 3D)** (`#![no_std]`)
//!
//! 不需依賴外部卡帶或作業系統，直接在 3DS ARM9 `.firm` 或 `.3dsx / .cia` 雙螢幕環境流暢執行：
//! - **上螢幕 (`400x240` 左眼 + 右眼雙緩衝)**：三層景深立體星空、玩家戰機、雙聯電漿雷射與敵機編隊（支援實體 3D 滑桿調整出屏視差）
//! - **下螢幕 (`320x240` 觸控戰術儀表板)**：即時戰術雷達縮圖、護盾能量條、觸控移動區與「雙聯雷射 / 星爆清場」大觸控鍵
//! - 全程零動態記憶體配置 (`no_std`)、零浮點數、零硬體除法，完美適配 Old 3DS 與 ARM946E-S。

use crate::font::{draw_text_bgr8, fill_bevel_card_bgr8, fill_rect_bgr8};
use crate::touch::{TouchPoint, TouchRect};
use crate::{PadKeys, ScreenKind};

const MAX_LASERS: usize = 8;
const MAX_ENEMIES: usize = 6;

#[derive(Clone, Copy, Debug)]
struct Laser {
    active: bool,
    x: i16,
    y: i16,
}

#[derive(Clone, Copy, Debug)]
struct Enemy {
    active: bool,
    x: i16,
    y: i16,
    vx: i8,
    vy: i8,
    hp: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameLoopOutcome {
    Continue,
    Redraw,
    ExitToDesktop,
}

pub struct StarfighterGame {
    pub ship_x: i16,
    pub ship_y: i16,
    pub shield: u8,
    pub bombs: u8,
    pub score: u32,
    pub wave: u16,
    pub game_over: bool,
    pub frame: u32,
    cooldown: u8,
    flash_ticks: u8,
    rng_state: u32,
    lasers: [Laser; MAX_LASERS],
    enemies: [Enemy; MAX_ENEMIES],
    prev_keys: PadKeys,
}

impl Default for StarfighterGame {
    fn default() -> Self {
        Self::new()
    }
}

impl StarfighterGame {
    pub const fn new() -> Self {
        let mut g = Self {
            ship_x: 192,
            ship_y: 194,
            shield: 5,
            bombs: 3,
            score: 0,
            wave: 1,
            game_over: false,
            frame: 0,
            cooldown: 0,
            flash_ticks: 0,
            rng_state: 0xA572_A3D5,
            lasers: [Laser {
                active: false,
                x: 0,
                y: 0,
            }; MAX_LASERS],
            enemies: [Enemy {
                active: false,
                x: 0,
                y: 0,
                vx: 1,
                vy: 1,
                hp: 1,
            }; MAX_ENEMIES],
            prev_keys: PadKeys(0),
        };
        g.enemies[0] = Enemy {
            active: true,
            x: 80,
            y: 44,
            vx: 2,
            vy: 1,
            hp: 1,
        };
        g.enemies[1] = Enemy {
            active: true,
            x: 200,
            y: 36,
            vx: -2,
            vy: 1,
            hp: 2,
        };
        g.enemies[2] = Enemy {
            active: true,
            x: 310,
            y: 52,
            vx: -1,
            vy: 1,
            hp: 1,
        };
        g
    }

    pub fn reset(&mut self) {
        let prev = self.prev_keys;
        *self = Self::new();
        self.prev_keys = prev;
    }

    #[inline]
    fn next_rand(&mut self) -> u32 {
        // Xorshift32 (無除法極速亂數)
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = if x == 0 { 0x1357_9BDF } else { x };
        self.rng_state
    }

    fn fire_laser(&mut self) {
        if self.cooldown > 0 || self.game_over {
            return;
        }
        let mut spawned = 0u8;
        let offsets = [-8i16, 8i16];
        for laser in &mut self.lasers {
            if !laser.active {
                laser.active = true;
                laser.x = self.ship_x + offsets[spawned as usize];
                laser.y = self.ship_y - 10;
                spawned += 1;
                if spawned >= 2 {
                    break;
                }
            }
        }
        if spawned > 0 {
            self.cooldown = 5;
        }
    }

    fn trigger_nova_bomb(&mut self) {
        if self.bombs == 0 || self.game_over {
            return;
        }
        self.bombs -= 1;
        self.flash_ticks = 6;
        for e in &mut self.enemies {
            if e.active {
                e.active = false;
                self.score = self.score.saturating_add(50);
            }
        }
    }

    fn spawn_wave_if_cleared(&mut self) {
        if self.enemies.iter().any(|e| e.active) {
            return;
        }
        self.wave = self.wave.saturating_add(1);
        let count = ((2 + (self.wave as usize >> 1)).min(MAX_ENEMIES)).max(3);
        let speed_y = if self.wave >= 4 { 2i8 } else { 1i8 };
        for i in 0..count {
            let r = self.next_rand();
            let ex = 36 + ((r & 0xFF) as i16) + ((i as i16) * 18);
            let vx = if (r & 0x100) != 0 { 2 } else { -2 };
            self.enemies[i] = Enemy {
                active: true,
                x: ex.clamp(28, 372),
                y: 34 + ((i as i16 & 3) * 10),
                vx,
                vy: speed_y,
                hp: if (i & 1) == 0 { 2 } else { 1 },
            };
        }
    }

    /// 推進一個遊戲物理影格並處理按鍵輸入
    pub fn tick(&mut self, keys: PadKeys, touch_pt: Option<TouchPoint>) -> GameLoopOutcome {
        let newly = PadKeys(keys.0 & !self.prev_keys.0);
        self.prev_keys = keys;

        if newly.is_pressed(PadKeys::SELECT) || newly.is_pressed(PadKeys::START) {
            if self.game_over {
                self.reset();
                return GameLoopOutcome::Redraw;
            }
            return GameLoopOutcome::ExitToDesktop;
        }

        if self.game_over {
            if newly.is_pressed(PadKeys::A) {
                self.reset();
                return GameLoopOutcome::Redraw;
            }
            if newly.is_pressed(PadKeys::B) {
                return GameLoopOutcome::ExitToDesktop;
            }
            return GameLoopOutcome::Continue;
        }

        // 玩家戰機移動（支援十字鍵與 L/R 側向衝刺）
        let step = if keys.is_pressed(PadKeys::L) || keys.is_pressed(PadKeys::R) {
            7i16
        } else {
            4i16
        };
        if keys.is_pressed(PadKeys::DPAD_LEFT) {
            self.ship_x = (self.ship_x - step).max(22);
        }
        if keys.is_pressed(PadKeys::DPAD_RIGHT) {
            self.ship_x = (self.ship_x + step).min(378);
        }
        if keys.is_pressed(PadKeys::DPAD_UP) {
            self.ship_y = (self.ship_y - 3).max(60);
        }
        if keys.is_pressed(PadKeys::DPAD_DOWN) {
            self.ship_y = (self.ship_y + 3).min(216);
        }

        if keys.is_pressed(PadKeys::A) {
            self.fire_laser();
        }
        if newly.is_pressed(PadKeys::X) || newly.is_pressed(PadKeys::Y) {
            self.trigger_nova_bomb();
        }

        // 下螢幕觸控戰術操作
        if let Some(pt) = touch_pt {
            // 右下角「FIRE 雷射」大鍵
            if TouchRect::new(206, 56, 102, 64).contains(pt) {
                self.fire_laser();
            } else if TouchRect::new(206, 130, 102, 54).contains(pt) {
                // 「NOVA 星爆」鍵
                self.trigger_nova_bomb();
            } else if TouchRect::new(206, 196, 102, 32).contains(pt) {
                // 「EXIT 返回桌面」鍵
                return GameLoopOutcome::ExitToDesktop;
            } else if TouchRect::new(12, 56, 182, 140).contains(pt) {
                // 左側觸控戰術雷達：觸控筆直接引導戰機位置！
                let target_x = 22 + (((pt.x.saturating_sub(12) as i32) * 356) >> 7).min(356) as i16;
                self.ship_x = target_x.clamp(22, 378);
                self.fire_laser();
            }
        }

        self.frame = self.frame.wrapping_add(1);
        if self.cooldown > 0 {
            self.cooldown -= 1;
        }
        if self.flash_ticks > 0 {
            self.flash_ticks -= 1;
        }

        // 更新雷射飛行
        for laser in &mut self.lasers {
            if laser.active {
                laser.y -= 9;
                if laser.y < 28 {
                    laser.active = false;
                }
            }
        }

        // 更新敵機軌跡與碰撞判定
        for e in &mut self.enemies {
            if !e.active {
                continue;
            }
            e.x += e.vx as i16;
            if e.x <= 24 || e.x >= 376 {
                e.vx = -e.vx;
            }
            if (self.frame & 1) == 0 {
                e.y += e.vy as i16;
            }

            // 雷射命中敵機判定
            for laser in &mut self.lasers {
                if laser.active && (laser.x - e.x).abs() <= 13 && (laser.y - e.y).abs() <= 12 {
                    laser.active = false;
                    if e.hp > 1 {
                        e.hp -= 1;
                    } else {
                        e.active = false;
                        self.score = self.score.saturating_add(25);
                        break;
                    }
                }
            }

            if !e.active {
                continue;
            }

            // 敵機撞擊玩家或突破防線
            let hit_ship = (e.x - self.ship_x).abs() <= 15 && (e.y - self.ship_y).abs() <= 14;
            if hit_ship || e.y >= 226 {
                e.active = false;
                if self.shield > 1 {
                    self.shield -= 1;
                } else {
                    self.shield = 0;
                    self.game_over = true;
                }
            }
        }

        self.spawn_wave_if_cleared();
        GameLoopOutcome::Redraw
    }

    fn format_u32_5(mut val: u32, out: &mut [u8; 5]) -> &str {
        let mut idx = 5;
        while idx > 0 {
            idx -= 1;
            out[idx] = b'0' + (val % 10) as u8;
            val /= 10;
        }
        core::str::from_utf8(out).unwrap_or("00000")
    }

    /// 繪製上螢幕裸眼 3D 雙眼視差戰場畫面 (`400x240 BGR8`)
    pub fn render_top_stereo(
        &self,
        left_fb: &mut [u8],
        right_fb: Option<&mut [u8]>,
        slider_3d: u8,
    ) {
        let shift = ((slider_3d as isize) * 3) >> 7;
        self.render_top_eye(left_fb, -shift);
        if let Some(rfb) = right_fb {
            if shift > 0 {
                self.render_top_eye(rfb, shift);
            } else {
                let n = left_fb.len().min(rfb.len());
                rfb[..n].copy_from_slice(&left_fb[..n]);
            }
        }
    }

    fn render_top_eye(&self, fb: &mut [u8], dx: isize) {
        let bg = if self.flash_ticks > 0 {
            (28, 56, 108)
        } else {
            (4, 8, 22)
        };
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 240, bg);

        // 遠景捲動星塵（負視差深邃背景層）
        let far_dx = -(dx / 2);
        let scroll = (self.frame as usize * 2) % 210;
        for i in 0..14usize {
            let sx = ((i * 73 + 19) % 384) as isize + far_dx;
            let sy = 28 + ((i * 41 + scroll) % 206);
            fill_rect_bgr8(
                fb,
                ScreenKind::Top,
                sx.clamp(4, 394) as usize,
                sy,
                2,
                2,
                if (i & 1) == 0 {
                    (96, 152, 230)
                } else {
                    (46, 78, 138)
                },
            );
        }

        // 頂部零視差 HUD 狀態列
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 0, 400, 24, (10, 20, 46));
        fill_rect_bgr8(fb, ScreenKind::Top, 0, 23, 400, 1, (44, 78, 138));
        draw_text_bgr8(fb, ScreenKind::Top, 10, 6, "ASTRA STARFIGHTER 3D", (212, 230, 255));

        let mut score_buf = [b'0'; 5];
        let score_s = Self::format_u32_5(self.score, &mut score_buf);
        draw_text_bgr8(fb, ScreenKind::Top, 204, 6, "SCORE:", (132, 184, 248));
        draw_text_bgr8(fb, ScreenKind::Top, 256, 6, score_s, (248, 252, 255));

        // 護盾格顯示
        for s in 0..5u8 {
            let c = if s < self.shield {
                (108, 198, 255)
            } else {
                (24, 38, 68)
            };
            fill_rect_bgr8(fb, ScreenKind::Top, 326 + (s as usize) * 13, 7, 10, 9, c);
        }

        // 敵機編隊（中景視差層）
        let enemy_dx = dx / 2;
        for e in &self.enemies {
            if !e.active {
                continue;
            }
            let ex = ((e.x as isize) - 11 + enemy_dx).clamp(4, 374) as usize;
            let ey = (e.y as usize).saturating_sub(8).clamp(26, 220);
            let hull = if e.hp > 1 {
                (238, 118, 142)
            } else {
                (136, 178, 246)
            };
            fill_bevel_card_bgr8(fb, ScreenKind::Top, ex, ey, 22, 16, (20, 36, 74), hull);
            fill_rect_bgr8(fb, ScreenKind::Top, ex + 8, ey + 5, 6, 6, hull);
        }

        // 雙聯電漿雷射（近景出屏視差）
        for laser in &self.lasers {
            if laser.active {
                let lx = ((laser.x as isize) + dx).clamp(4, 394) as usize;
                let ly = (laser.y as usize).clamp(26, 226);
                fill_rect_bgr8(fb, ScreenKind::Top, lx, ly, 3, 10, (186, 234, 255));
            }
        }

        // 玩家星雙戰機（出屏立體主角層）
        if !self.game_over {
            let px = ((self.ship_x as isize) - 12 + dx).clamp(6, 370) as usize;
            let py = (self.ship_y as usize).saturating_sub(10).clamp(40, 214);
            // 機翼與座艙
            fill_rect_bgr8(fb, ScreenKind::Top, px, py + 8, 24, 6, (72, 146, 248));
            fill_rect_bgr8(fb, ScreenKind::Top, px + 6, py + 4, 12, 12, (164, 212, 255));
            fill_rect_bgr8(fb, ScreenKind::Top, px + 10, py, 4, 16, (242, 248, 255));
            // 尾焰推進光
            let flame_h = if (self.frame & 2) == 0 { 5 } else { 3 };
            fill_rect_bgr8(fb, ScreenKind::Top, px + 9, py + 16, 6, flame_h, (110, 214, 255));
        } else {
            fill_bevel_card_bgr8(
                fb,
                ScreenKind::Top,
                84,
                86,
                232,
                68,
                (12, 24, 54),
                (122, 184, 255),
            );
            draw_text_bgr8(fb, ScreenKind::Top, 136, 102, "MISSION OVER", (242, 248, 255));
            draw_text_bgr8(
                fb,
                ScreenKind::Top,
                108,
                126,
                "[A] RETRY   [B] DESKTOP",
                (132, 190, 255),
            );
        }
    }

    /// 繪製下螢幕戰術雷達與觸控射擊面板 (`320x240 BGR8`)
    pub fn render_bottom(&self, bot_fb: &mut [u8]) {
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 240, (6, 12, 28));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 0, 320, 26, (12, 24, 52));
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, 0, 25, 320, 1, (40, 70, 124));
        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            12,
            7,
            "TACTICAL RADAR & TOUCH DECK",
            (212, 230, 255),
        );

        // 左側戰術雷達觸控區 (12, 46, 182, 152)
        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            12,
            44,
            182,
            154,
            (9, 20, 44),
            (46, 82, 146),
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 22, 52, "TOUCH RADAR TO STEER", (132, 178, 236));
        for e in &self.enemies {
            if e.active {
                let rx = 18 + (((e.x as usize) * 164) / 400).min(168);
                let ry = 68 + (((e.y as usize) * 116) / 240).min(120);
                fill_rect_bgr8(bot_fb, ScreenKind::Bottom, rx, ry, 4, 4, (238, 122, 146));
            }
        }
        let sx = 18 + (((self.ship_x as usize) * 164) / 400).min(168);
        let sy = 68 + (((self.ship_y as usize) * 116) / 240).min(120);
        fill_rect_bgr8(bot_fb, ScreenKind::Bottom, sx, sy, 5, 5, (122, 212, 255));

        // 右側 3 顆觸控大按鍵：FIRE / NOVA BOMB / EXIT
        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            206,
            44,
            102,
            68,
            (20, 48, 102),
            (122, 184, 255),
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 224, 72, "[A] FIRE", (248, 252, 255));

        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            206,
            122,
            102,
            54,
            (16, 34, 74),
            (86, 142, 224),
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 220, 143, "[X] NOVA", (196, 224, 255));

        fill_bevel_card_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            206,
            186,
            102,
            32,
            (12, 22, 46),
            (46, 76, 132),
        );
        draw_text_bgr8(bot_fb, ScreenKind::Bottom, 216, 197, "[SEL] 桌面", (168, 192, 226));

        draw_text_bgr8(
            bot_fb,
            ScreenKind::Bottom,
            14,
            214,
            "[DPAD] MOVE   [L/R] BOOST",
            (132, 158, 198),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starfighter_moves_fires_and_renders_3d() {
        let mut game = StarfighterGame::new();
        let init_x = game.ship_x;
        assert_eq!(
            game.tick(PadKeys(PadKeys::DPAD_RIGHT | PadKeys::A), None),
            GameLoopOutcome::Redraw
        );
        assert!(game.ship_x > init_x);
        assert!(game.lasers.iter().filter(|l| l.active).count() >= 2);

        // Trigger Nova Bomb clears wave 1 and advances to wave 2
        let _ = game.tick(PadKeys(0), None);
        let _ = game.tick(PadKeys(PadKeys::X), None);
        assert_eq!(game.wave, 2);
        assert!(game.score >= 150);

        let mut left = [0u8; ScreenKind::Top.framebuffer_bytes()];
        let mut right = [0u8; ScreenKind::Top.framebuffer_bytes()];
        let mut bot = [0u8; ScreenKind::Bottom.framebuffer_bytes()];
        game.render_top_stereo(&mut left, Some(&mut right), 180);
        game.render_bottom(&mut bot);
        // 立體 3D 滑桿開啟時，左右眼視差緩衝區內容必然不同
        assert_ne!(left.as_slice(), right.as_slice());
    }
}
