//! Glyph atlas (R8) + text drawing with per-glyph motion blur.
use crate::gfx::{Batch, Col, Inst};
use std::collections::HashMap;

pub const ATLAS: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum F { Fira, Dela, Unbounded, Condensed, Paint, Russo, Ui, UiBold }
const FONTS: [&[u8]; 8] = [
    include_bytes!("../assets/fonts/fira_black.ttf"), include_bytes!("../assets/fonts/dela.ttf"), include_bytes!("../assets/fonts/unbounded_black.ttf"),
    include_bytes!("../assets/fonts/sofia_xcond_black.ttf"), include_bytes!("../assets/fonts/wetpaint.ttf"), include_bytes!("../assets/fonts/russo.ttf"),
    include_bytes!("../assets/fonts/sofia_medium.ttf"), include_bytes!("../assets/fonts/sofia_bold.ttf"),
];

pub struct Upload { pub x: u32, pub y: u32, pub w: u32, pub h: u32, pub px: Vec<u8> }
#[derive(Clone, Copy)]
struct Glyph { uv: [f32; 4], w: f32, h: f32, ox: f32, oy: f32, adv: f32 }

pub struct Atlas { fonts: [Option<fontdue::Font>; 8], map: HashMap<(F, u16, char), Glyph>, up: Vec<Upload>, x: usize, y: usize, row: usize, full: bool }

/// Per-glyph transform used by the kinetic text.
#[derive(Clone, Copy)]
pub struct Fx { pub dx: f32, pub dy: f32, pub a: f32, pub blur: [f32; 2], pub rot: f32, pub scale: f32, pub glitch: f32 }
impl Default for Fx { fn default() -> Self { Fx { dx: 0.0, dy: 0.0, a: 1.0, blur: [0.0; 2], rot: 0.0, scale: 1.0, glitch: 0.0 } } }

impl Atlas {
    pub fn new() -> Self { Atlas { fonts: Default::default(), map: HashMap::new(), up: vec![], x: 1, y: 1, row: 0, full: false } }
    fn font(&mut self, f: F) -> &fontdue::Font {
        self.fonts[f as usize].get_or_insert_with(|| fontdue::Font::from_bytes(FONTS[f as usize], fontdue::FontSettings { scale: 64.0, ..Default::default() }).expect("font"))
    }
    /// Forget everything (new GPU device or the atlas overflowed).
    pub fn reset(&mut self) { self.map.clear(); self.up.clear(); self.x = 1; self.y = 1; self.row = 0; self.full = false; }
    pub fn begin(&mut self) { if self.full || self.y > ATLAS * 85 / 100 { self.reset() } }
    pub fn take_uploads(&mut self) -> Vec<Upload> { std::mem::take(&mut self.up) }
    /// Big sizes are snapped so that auto-fitted phrases do not flood the atlas.
    fn snap(px: f32) -> f32 { if px <= 36.0 { px.round().max(6.0) } else { ((px.log2() * 5.0).ceil() / 5.0).exp2().round().min(260.0) } }
    fn glyph(&mut self, f: F, px: f32, c: char) -> Glyph {
        let k = (f, px as u16, c);
        if let Some(g) = self.map.get(&k) { return *g; }
        let (m, b) = self.font(f).rasterize(c, px);
        let mut g = Glyph { uv: [0.0; 4], w: m.width as f32, h: m.height as f32, ox: m.xmin as f32, oy: -(m.ymin as f32 + m.height as f32), adv: m.advance_width };
        if m.width > 0 && m.height > 0 {
            if self.x + m.width + 2 > ATLAS { self.x = 1; self.y += self.row + 2; self.row = 0; }
            if self.y + m.height + 2 > ATLAS { self.full = true; g.w = 0.0; return g; }
            let s = ATLAS as f32;
            g.uv = [self.x as f32 / s, self.y as f32 / s, (self.x + m.width) as f32 / s, (self.y + m.height) as f32 / s];
            self.up.push(Upload { x: self.x as u32, y: self.y as u32, w: m.width as u32, h: m.height as u32, px: b });
            self.x += m.width + 2; self.row = self.row.max(m.height);
        }
        self.map.insert(k, g);
        g
    }
    pub fn advance(&mut self, f: F, px: f32, c: char) -> f32 { let ft = self.font(f); ft.metrics(c, 100.0).advance_width * px / 100.0 }
    pub fn width(&mut self, f: F, px: f32, s: &str) -> f32 { s.chars().map(|c| self.advance(f, px, c)).sum() }
    /// Height of capital letters.
    pub fn cap(&mut self, f: F, px: f32) -> f32 { self.font(f).metrics('Н', 100.0).height as f32 * px / 100.0 }
    /// `x`,`y` = pen position on the baseline.
    pub fn put(&mut self, b: &mut Batch, f: F, px: f32, c: char, x: f32, y: f32, col: Col, fx: Fx) -> f32 {
        let q = Self::snap(px); let g = self.glyph(f, q, c); let k = px / q; let z = k * fx.scale;
        if g.w > 0.0 && fx.a > 0.003 {
            let (cx, cy) = (x + g.adv * k * 0.5, y - px * 0.35);
            let (gx, gy) = ((g.ox + g.w * 0.5) * k - g.adv * k * 0.5, (g.oy + g.h * 0.5) * k + px * 0.35);
            b.push(Inst { rect: [cx + gx * fx.scale + fx.dx, cy + gy * fx.scale + fx.dy, g.w * z, g.h * z], uv: g.uv, col: [col[0], col[1], col[2], col[3] * fx.a], p0: [1.0, 0.0, fx.blur[0], fx.blur[1]], p1: [fx.rot, 0.0, fx.glitch, 0.0], ..Default::default() });
        }
        g.adv * k
    }
    pub fn text(&mut self, b: &mut Batch, f: F, px: f32, x: f32, y: f32, col: Col, s: &str) -> f32 {
        let (mut p, y) = (x, y.round());
        for c in s.chars() { p += self.put(b, f, px, c, p, y, col, Fx::default()); }
        p - x
    }
    /// Text cut with an ellipsis to fit `w`.
    pub fn text_fit(&mut self, b: &mut Batch, f: F, px: f32, x: f32, y: f32, w: f32, col: Col, s: &str) {
        if self.width(f, px, s) <= w { self.text(b, f, px, x, y, col, s); return; }
        let lim = w - self.advance(f, px, '…'); let (mut n, mut acc) = (0, 0.0);
        for (i, c) in s.char_indices() { acc += self.advance(f, px, c); if acc > lim { break; } n = i + c.len_utf8(); }
        let t = format!("{}…", s[..n].trim_end()); self.text(b, f, px, x, y, col, &t);
    }
    pub fn text_right(&mut self, b: &mut Batch, f: F, px: f32, x: f32, y: f32, col: Col, s: &str) { let w = self.width(f, px, s); self.text(b, f, px, (x - w).round(), y, col, s); }
    pub fn text_center(&mut self, b: &mut Batch, f: F, px: f32, x: f32, y: f32, col: Col, s: &str) { let w = self.width(f, px, s); self.text(b, f, px, (x - w * 0.5).round(), y, col, s); }
}
