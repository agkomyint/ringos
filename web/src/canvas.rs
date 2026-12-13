//! The 320x200 canvas, as in `kernel/src/gfx.rs` but drawn into an RGBA buffer for a web page
//! instead of video memory. Keep the two in step: a game must look the same on both.
pub const VW: usize = 320;
pub const VH: usize = 200;

pub struct Canvas {
    canvas: Vec<u8>,  // VW*VH colour numbers
    pal: [u32; 256],  // colour number -> 0xRRGGBB
    pub rgba: Vec<u8>, // what the page shows, VW*VH*4
    shake: (i64, i64),
}

/// 0-15 the classic PC colours, 16-231 a 6x6x6 colour cube, 232-255 greys.
fn rgb(c: usize) -> u32 {
    const EGA: [u32; 16] = [
        0x000000, 0x0000aa, 0x00aa00, 0x00aaaa, 0xaa0000, 0xaa00aa, 0xaa5500, 0xaaaaaa, 0x555555, 0x5555ff, 0x55ff55, 0x55ffff, 0xff5555, 0xff55ff, 0xffff55,
        0xffffff,
    ];
    if c < 16 {
        EGA[c]
    } else if c < 232 {
        let i = c - 16;
        let lv = |v: usize| (v * 51) as u32;
        (lv(i / 36) << 16) | (lv(i / 6 % 6) << 8) | lv(i % 6)
    } else {
        let g = (8 + (c - 232) * 10) as u32;
        (g << 16) | (g << 8) | g
    }
}

fn glyph_color(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}

impl Default for Canvas {
    fn default() -> Self {
        let mut pal = [0u32; 256];
        for (i, p) in pal.iter_mut().enumerate() {
            *p = rgb(i);
        }
        Canvas { canvas: vec![0; VW * VH], pal, rgba: vec![255; VW * VH * 4], shake: (0, 0) }
    }
}

impl Canvas {
    pub fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u8) {
        for yy in y..y.saturating_add(h).min(VH) {
            let row = yy * VW;
            for xx in x..x.saturating_add(w).min(VW) {
                self.canvas[row + xx] = c;
            }
        }
    }

    pub fn clear(&mut self, c: u8) {
        self.canvas.fill(c);
    }

    pub fn set_color(&mut self, i: usize, r: i64, g: i64, b: i64) {
        self.pal[i & 255] = (r.clamp(0, 255) as u32) << 16 | (g.clamp(0, 255) as u32) << 8 | b.clamp(0, 255) as u32;
    }

    pub fn shake(&mut self, dx: i64, dy: i64) {
        self.shake = (dx, dy);
    }

    pub fn sprite(&mut self, x: i64, y: i64, data: &[u8], w: i64, scale: i64) {
        let (w, s) = (w.clamp(1, 4096), scale.clamp(1, 64));
        for (i, &ch) in data.iter().enumerate() {
            let Some(c) = glyph_color(ch) else { continue };
            let px = x.saturating_add((i as i64 % w) * s);
            let py = y.saturating_add((i as i64 / w) * s);
            let (x0, x1) = (px.max(0), px.saturating_add(s).min(VW as i64));
            let (y0, y1) = (py.max(0), py.saturating_add(s).min(VH as i64));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            for yy in y0..y1 {
                let row = yy as usize * VW;
                self.canvas[row + x0 as usize..row + x1 as usize].fill(c);
            }
        }
    }

    pub fn tiles(&mut self, map: &[u8], map_w: i64, sheet: &[u8], tile: i64, sx: i64, sy: i64) {
        let (t, mw) = (tile.clamp(1, 64), map_w.clamp(1, 4096));
        let area = (t * t) as usize;
        let ntiles = sheet.len() / area;
        let rows = (map.len() as i64 + mw - 1) / mw;
        for ty in sy.div_euclid(t)..=(sy.saturating_add(VH as i64 - 1)).div_euclid(t) {
            if ty < 0 || ty >= rows {
                continue;
            }
            for tx in sx.div_euclid(t)..=(sx.saturating_add(VW as i64 - 1)).div_euclid(t) {
                if tx < 0 || tx >= mw {
                    continue;
                }
                let Some(&n) = map.get((ty * mw + tx) as usize) else { continue };
                if n as usize >= ntiles {
                    continue;
                }
                let base = n as usize * area;
                for py in 0..t {
                    let yy = ty * t + py - sy;
                    if yy < 0 || yy >= VH as i64 {
                        continue;
                    }
                    for px in 0..t {
                        let xx = tx * t + px - sx;
                        if xx < 0 || xx >= VW as i64 {
                            continue;
                        }
                        if let Some(c) = glyph_color(sheet[base + (py * t + px) as usize]) {
                            self.canvas[yy as usize * VW + xx as usize] = c;
                        }
                    }
                }
            }
        }
    }

    pub fn text(&mut self, x: usize, y: usize, chars: impl Iterator<Item = char>, c: u8, mult: usize) {
        let mut cx = x;
        for ch in chars {
            let glyph = font8x8::legacy::BASIC_LEGACY.get(ch as usize).copied().unwrap_or([0; 8]);
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if bits >> col & 1 == 1 {
                        self.rect(cx + col * mult, y + row * mult, mult, mult, c);
                    }
                }
            }
            cx += 8 * mult;
        }
    }

    /// Turn the colour numbers into the RGBA picture the page draws.
    pub fn present(&mut self) {
        let (dx, dy) = core::mem::take(&mut self.shake);
        for vy in 0..VH {
            let srow = vy as i64 - dy;
            for vx in 0..VW {
                let scol = vx as i64 - dx;
                let c = if srow < 0 || srow >= VH as i64 || scol < 0 || scol >= VW as i64 { 0 } else { self.canvas[srow as usize * VW + scol as usize] };
                let p = self.pal[c as usize];
                let o = (vy * VW + vx) * 4;
                self.rgba[o] = (p >> 16) as u8;
                self.rgba[o + 1] = (p >> 8) as u8;
                self.rgba[o + 2] = p as u8;
            }
        }
    }
}
