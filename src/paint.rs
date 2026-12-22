//! الرسم البرمجي (software rendering) على مصفوفة بكسلات 0x00RRGGBB.

use crate::css::Color;
use crate::layout::{BgImg, BoxItem, ImageItem, Item, Layout};
use cosmic_text::{Color as CColor, FontSystem, SwashCache};

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    pub clip: (i32, i32, i32, i32), // x0, y0, x1, y1 (حصري)
}

#[inline]
fn blend(dst: &mut u32, c: Color) {
    if c.a == 255 {
        *dst = ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32;
    } else if c.a > 0 {
        let a = c.a as u32;
        let ia = 255 - a;
        let dr = (*dst >> 16) & 255;
        let dg = (*dst >> 8) & 255;
        let db = *dst & 255;
        let r = (c.r as u32 * a + dr * ia + 127) / 255;
        let g = (c.g as u32 * a + dg * ia + 127) / 255;
        let b = (c.b as u32 * a + db * ia + 127) / 255;
        *dst = (r << 16) | (g << 8) | b;
    }
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u32], w: i32, h: i32) -> Canvas<'a> {
        Canvas { buf, w, h, clip: (0, 0, w, h) }
    }

    pub fn clear(&mut self, c: Color) {
        let v = ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32;
        self.buf.fill(v);
    }

    pub fn fill_i(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        let x0 = x.max(self.clip.0).max(0);
        let y0 = y.max(self.clip.1).max(0);
        let x1 = (x + w).min(self.clip.2).min(self.w);
        let y1 = (y + h).min(self.clip.3).min(self.h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            for px in &mut self.buf[row + x0 as usize..row + x1 as usize] {
                blend(px, c);
            }
        }
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let x0 = x.round() as i32;
        let y0 = y.round() as i32;
        let x1 = (x + w).round() as i32;
        let y1 = (y + h).round() as i32;
        self.fill_i(x0, y0, x1 - x0, y1 - y0, c);
    }

    /// امتداد الصف داخل مستطيل بزوايا دائرية (إحداثيات مركز الصف).
    fn round_span(x: f32, y: f32, w: f32, h: f32, r: f32, row_y: f32) -> Option<(f32, f32)> {
        if row_y < y || row_y > y + h {
            return None;
        }
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let dy = if row_y < y + r {
            y + r - row_y
        } else if row_y > y + h - r {
            row_y - (y + h - r)
        } else {
            0.0
        };
        let inset = if dy > 0.0 && r > 0.0 { r - (r * r - dy * dy).max(0.0).sqrt() } else { 0.0 };
        Some((x + inset, x + w - inset))
    }

    pub fn fill_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if r <= 0.5 {
            return self.fill(x, y, w, h, c);
        }
        let y0 = y.floor() as i32;
        let y1 = (y + h).ceil() as i32;
        for yy in y0..y1 {
            if let Some((a, b)) = Self::round_span(x, y, w, h, r, yy as f32 + 0.5) {
                self.fill_i(a.round() as i32, yy, (b - a).round() as i32, 1, c);
            }
        }
    }

    fn draw_box(&mut self, b: &BoxItem, oy: f32) {
        let y = b.y + oy;
        if y > self.clip.3 as f32 || y + b.h < self.clip.1 as f32 {
            return;
        }
        if b.bg.a > 0 {
            self.fill_round(b.x, y, b.w, b.h, b.radius, b.bg);
        }
        if let Some(bg) = &b.bg_img {
            self.draw_bg(bg, b, y);
        }
        let [(t, tc), (r, rc), (bt, bc), (l, lc)] = b.borders;
        if b.radius > 0.5 && t > 0.0 && t == r && r == bt && bt == l && tc == rc && rc == bc && bc == lc {
            // إطار دائري: الفرق بين المستطيلين الخارجي والداخلي
            let y0 = y.floor() as i32;
            let y1 = (y + b.h).ceil() as i32;
            for yy in y0..y1 {
                let cy = yy as f32 + 0.5;
                if let Some((oa, ob)) = Self::round_span(b.x, y, b.w, b.h, b.radius, cy) {
                    match Self::round_span(b.x + l, y + t, b.w - l - r, b.h - t - bt, (b.radius - t).max(0.0), cy) {
                        Some((ia, ib)) => {
                            self.fill_i(oa.round() as i32, yy, (ia - oa).round() as i32, 1, tc);
                            self.fill_i(ib.round() as i32, yy, (ob - ib).round() as i32, 1, tc);
                        }
                        None => self.fill_i(oa.round() as i32, yy, (ob - oa).round() as i32, 1, tc),
                    }
                }
            }
            return;
        }
        if t > 0.0 {
            self.fill(b.x, y, b.w, t, tc);
        }
        if bt > 0.0 {
            self.fill(b.x, y + b.h - bt, b.w, bt, bc);
        }
        if l > 0.0 {
            self.fill(b.x, y + t, l, b.h - t - bt, lc);
        }
        if r > 0.0 {
            self.fill(b.x + b.w - r, y + t, r, b.h - t - bt, rc);
        }
    }

    /// يرسم المستند. `top`: إزاحة رأس منطقة المحتوى بالبكسل، `scroll`: إزاحة التمرير.
    pub fn draw_layout(&mut self, layout: &mut Layout, fs: &mut FontSystem, swash: &mut SwashCache, top: f32, scroll: f32) {
        let doc_oy = top - scroll;
        let base_clip = self.clip;
        let item_fixed = layout.item_fixed.clone();
        for (i, it) in layout.items.iter_mut().enumerate() {
            let fixed = item_fixed.get(i).copied().unwrap_or(false);
            let oy = if fixed { top } else { doc_oy };
            let mut clip = base_clip;
            if let Some(Some(r)) = layout.clip_of.get(i) {
                clip = (
                    clip.0.max(r[0].floor() as i32),
                    clip.1.max((r[1] + oy).floor() as i32),
                    clip.2.min((r[0] + r[2]).ceil() as i32),
                    clip.3.min((r[1] + r[3] + oy).ceil() as i32),
                );
                if clip.2 <= clip.0 || clip.3 <= clip.1 {
                    continue;
                }
            }
            self.clip = clip;
            let (vy0, vy1) = (self.clip.1 as f32, self.clip.3 as f32);
            match it {
                Item::Box(b) => self.draw_box(b, oy),
                Item::Image(im) => self.draw_image(im, oy),
                Item::Text(t) => {
                    let y = t.y + oy;
                    if y > vy1 || y + t.h < vy0 {
                        continue;
                    }
                    let ox = t.x.round() as i32;
                    let oyi = y.round() as i32;
                    let base = CColor::rgba(t.color.r, t.color.g, t.color.b, t.color.a);
                    let mut cv = |x: i32, yy: i32, w: u32, h: u32, c: CColor| {
                        self.fill_i(ox + x, oyi + yy, w as i32, h as i32, Color { r: c.r(), g: c.g(), b: c.b(), a: c.a() });
                    };
                    t.buf.draw(fs, swash, base, &mut cv);
                }
            }
        }
        self.clip = base_clip;
    }

    fn blit(&mut self, x: i32, y: i32, w: i32, h: i32, px: &[u32], clip: (i32, i32, i32, i32), alpha: f32) {
        let cx0 = clip.0.max(self.clip.0).max(0);
        let cy0 = clip.1.max(self.clip.1).max(0);
        let cx1 = clip.2.min(self.clip.2).min(self.w);
        let cy1 = clip.3.min(self.clip.3).min(self.h);
        for row in 0..h {
            let yy = y + row;
            if yy < cy0 || yy >= cy1 {
                continue;
            }
            let src_row = (row * w) as usize;
            let dst_row = (yy * self.w) as usize;
            let xs = cx0.max(x);
            let xe = cx1.min(x + w);
            for xx in xs..xe {
                let p = px[src_row + (xx - x) as usize];
                let a = ((p >> 24) as f32 * alpha) as u8;
                blend(&mut self.buf[dst_row + xx as usize], Color { r: (p >> 16) as u8, g: (p >> 8) as u8, b: p as u8, a });
            }
        }
    }

    fn draw_bg(&mut self, bg: &BgImg, b: &BoxItem, y: f32) {
        let [(t, _), (r, _), (bt, _), (l, _)] = b.borders;
        let area = ((b.x + l).round() as i32, (y + t).round() as i32, (b.x + b.w - r).round() as i32, (y + b.h - bt).round() as i32);
        let (w, h) = (bg.w as i32, bg.h as i32);
        let x0 = area.0 + bg.ox.round() as i32;
        let y0 = area.1 + bg.oy.round() as i32;
        if !bg.repeat {
            self.blit(x0, y0, w, h, &bg.px, area, b.alpha);
            return;
        }
        let mut sx = x0 - ((x0 - area.0).max(0) / w.max(1) + 1) * w;
        let mut sy = y0 - ((y0 - area.1).max(0) / h.max(1) + 1) * h;
        while sx + w <= area.0 {
            sx += w;
        }
        while sy + h <= area.1 {
            sy += h;
        }
        let mut count = 0;
        let mut ty = sy;
        while ty < area.3 && count < 6000 {
            let mut tx = sx;
            while tx < area.2 && count < 6000 {
                self.blit(tx, ty, w, h, &bg.px, area, b.alpha);
                tx += w;
                count += 1;
            }
            ty += h;
        }
    }

    fn draw_image(&mut self, im: &ImageItem, oy: f32) {
        let y = im.y + oy;
        if y > self.clip.3 as f32 || y + im.h < self.clip.1 as f32 {
            return;
        }
        let (w, h) = (im.w as i32, im.h as i32);
        let (x0, y0) = (im.x.round() as i32, y.round() as i32);
        let cx0 = self.clip.0.max(0);
        let cx1 = self.clip.2.min(self.w);
        for row in 0..h {
            let yy = y0 + row;
            if yy < self.clip.1.max(0) || yy >= self.clip.3.min(self.h) {
                continue;
            }
            let (sx0, sx1) = if im.radius > 0.5 {
                match Self::round_span(x0 as f32, y0 as f32, im.w, im.h, im.radius, yy as f32 + 0.5) {
                    Some((a, b)) => (a.round() as i32, b.round() as i32),
                    None => continue,
                }
            } else {
                (x0, x0 + w)
            };
            let src_row = (row * w) as usize;
            let dst_row = (yy * self.w) as usize;
            for col in 0..w {
                let xx = x0 + col;
                if xx < cx0 || xx >= cx1 || xx < sx0 || xx >= sx1 {
                    continue;
                }
                let p = im.px[src_row + col as usize];
                let a = ((p >> 24) as f32 * im.alpha) as u8;
                blend(&mut self.buf[dst_row + xx as usize], Color { r: (p >> 16) as u8, g: (p >> 8) as u8, b: p as u8, a });
            }
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, th: f32, c: Color) {
        let steps = ((x1 - x0).abs().max((y1 - y0).abs()) * 2.0).ceil().max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = x0 + (x1 - x0) * t;
            let y = y0 + (y1 - y0) * t;
            self.fill(x - th / 2.0, y - th / 2.0, th, th, c);
        }
    }
}

pub fn save_png(path: &str, buf: &[u32], w: u32, h: u32) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for px in buf {
        data.push((px >> 16) as u8);
        data.push((px >> 8) as u8);
        data.push(*px as u8);
    }
    wr.write_image_data(&data).map_err(|e| e.to_string())
}
