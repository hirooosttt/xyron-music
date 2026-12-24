//! The stage: kinetic lyrics, character, backdrop, particles, camera. A pure function of time, so seeking always looks right.
use crate::analysis::Track;
use crate::gfx::*;
use crate::library::{hash, Look, Word};
use crate::text::{Atlas, Fx, F};

fn h(n: u32) -> f32 { let mut x = n.wrapping_mul(0x9E37_79B1) ^ 0x5bd1_e995; x ^= x >> 15; x = x.wrapping_mul(0x85EB_CA6B); x ^= x >> 13; x = x.wrapping_mul(0xC2B2_AE35); (x ^ (x >> 16)) as f32 / u32::MAX as f32 }
fn c01(x: f32) -> f32 { x.clamp(0.0, 1.0) }
pub fn out3(x: f32) -> f32 { 1.0 - (1.0 - c01(x)).powi(3) }
fn out5(x: f32) -> f32 { 1.0 - (1.0 - c01(x)).powi(5) }
fn back(x: f32) -> f32 { let x = c01(x) - 1.0; 1.0 + 2.9 * x * x * x + 1.9 * x * x }
fn io(x: f32) -> f32 { let x = c01(x); x * x * (3.0 - 2.0 * x) }

#[derive(Clone, Copy)]
pub struct Pal { pub bg: Col, pub bg2: Col, pub ink: Col, pub acc: Col, pub outline: Option<Col>, pub light: bool }
pub fn pal(n: &str) -> Pal {
    match n {
        "black" => Pal { bg: rgb(0x1d1d20), bg2: rgb(0x050506), ink: rgb(0xf6f6f6), acc: rgb(0xff1a2e), outline: Some(rgb(0xf6f6f6)), light: false },
        "red" => Pal { bg: rgb(0xe30a1f), bg2: rgb(0x6d000a), ink: rgb(0xffffff), acc: rgb(0x0b0b0c), outline: Some(rgb(0xffffff)), light: false },
        _ => Pal { bg: rgb(0xfafafa), bg2: rgb(0xb4b4b6), ink: rgb(0x0b0b0c), acc: rgb(0xe3061b), outline: None, light: true },
    }
}
#[derive(Clone, Copy, PartialEq)]
enum K { Slide, Slam, Drop, Glitch, Stamp, Rise }

/// `t0`: first word is sung, `t1`: leaves, `f`: takes the big block, `d`: shows up small below the line that is still being sung (= `f` when there is no such line).
struct Phrase { ws: Vec<Word>, t0: f32, t1: f32, f: f32, d: f32, title: bool, seed: u32, acc: usize }
/// Finished block of a phrase: rows, word widths at 100 px, row (width, stretch), scale, squeeze, height and whether it hugs the left edge.
struct Lay { rows: Vec<Vec<usize>>, w: Vec<f32>, meta: Vec<(f32, f32)>, sc: f32, sh: f32, sp: f32, cap: f32, lh: f32, hh: f32, left: bool }
pub struct Show { ahead: f32, pub pal: Pal, font: F, fx: K, parts: String, back: String, ph: Vec<Phrase>, artist: String, seed: u32, asp: f32, inset: f32, name: String }

const LEAD: f32 = 0.05; // words land a hair before they are sung, as in the reference clip
const XO: f32 = 0.13;

fn up(s: &str) -> String { s.to_uppercase().trim_matches(|c: char| ".,;:—–-\"«»“”()".contains(c)).to_string() }

impl Show {
    pub fn new(look: &Look, title: &str, artist: &str, lines: &[Vec<Word>], tr: Option<&Track>, dur: f32, (asp, inset): (f32, f32), ahead: f32) -> Show {
        let seed = hash(title) ^ hash(artist);
        let mut ph: Vec<Phrase> = vec![];
        for l in lines {
            let mut cur: Vec<Word> = vec![]; let mut len = 0;
            let ws: Vec<Word> = l.iter().map(|w| Word { s: up(&w.s), ..w.clone() }).filter(|w| !w.s.is_empty()).collect();
            let total: usize = ws.iter().map(|w| w.s.chars().count() + 1).sum(); let parts = total.div_ceil(24).max(ws.len().div_ceil(5)).max(1); let goal = total.div_ceil(parts);
            for (i, w) in ws.iter().enumerate() {
                let n = w.s.chars().count() + 1;
                let gap = cur.last().is_some_and(|p| w.t - p.t > 0.4 + 0.11 * p.s.chars().count() as f32 && w.t - p.t > 0.95);
                if !cur.is_empty() && (gap || len + n / 2 > goal || (cur.len() >= 5)) && !(i + 1 == ws.len() && n <= 4 && !gap && cur.len() < 5) { Self::add(&mut ph, std::mem::take(&mut cur), false, seed); len = 0; }
                len += n; cur.push(w.clone());
            }
            if !cur.is_empty() { Self::add(&mut ph, cur, false, seed); }
        }
        ph.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        // the title fills long gaps (and the whole song when there are no lyrics)
        let mut gaps = vec![]; let mut last = 0.0f32;
        for p in &ph { if p.t0 - last > if last == 0.0 { 1.6 + ahead } else { 7.0 } { gaps.push((if last == 0.0 { 0.35 } else { last + 1.4 }, p.t0 - ahead.max(0.35), ph.len())); } last = p.ws.last().unwrap().e.max(p.t0); }
        if dur - last > 7.0 { gaps.push((if last == 0.0 { 0.35 } else { last + 1.4 }, dur - 0.5, ph.len())); }
        for (a, b, _) in gaps {
            let step = if lines.is_empty() { 9.0 } else { 14.0 }; let n = (((b - a) / step).floor() as usize).max(1);
            for i in 0..n {
                let (mut s, e) = (a + (b - a) * i as f32 / n as f32, a + (b - a) * (i + 1) as f32 / n as f32);
                if let (Some(t), true) = (tr, i > 0) { if let Some(k) = t.kicks.iter().find(|k| k.0 > s && k.0 < s + 1.5 && k.1 > 0.45) { s = k.0 } } // enter on a kick
                let ws: Vec<Word> = title.split_whitespace().map(up).filter(|w| !w.is_empty()).take(6).enumerate().map(|(k, w)| Word { t: s + 0.16 * k as f32, e: s + 0.16 * k as f32 + 0.3, s: w }).collect();
                if !ws.is_empty() { let mut p = Phrase { t0: ws[0].t, t1: e - 0.2, f: 0.0, d: 0.0, title: true, seed: seed.wrapping_add(i as u32 * 77), acc: usize::MAX, ws }; if p.ws.len() > 1 { p.acc = p.ws.len() - 1 } ph.push(p); }
            }
        }
        ph.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        for i in 0..ph.len() {
            let (nx, song) = ph.get(i + 1).map_or((f32::MAX, false), |n| (n.t0, !n.title)); let l = ph[i].ws.last().unwrap(); let (lt, e) = (l.t, l.e); let edge = nx - XO * 0.55;
            // a line never leaves before it is sung to the end, but then makes room for the next one early
            if !ph[i].title { ph[i].t1 = (e + 1.1).min(if song { (nx - ahead).max(e + 0.03).min(edge) } else { edge }).max(lt + 0.04) } else { ph[i].t1 = ph[i].t1.min(nx - XO) }
            let (t0, ti) = (ph[i].t0, ph[i].title); let (pt, pf) = if i > 0 { let p = &ph[i - 1]; (if p.title { f32::MIN } else { p.t1 }, p.f) } else { (f32::MIN, f32::MIN) };
            let f = if ti || ahead <= 0.0 { t0 - LEAD } else { pt.max(t0 - ahead).min(t0 - XO * 0.55) };
            let d = (t0 - ahead).max(pf + 0.08); ph[i].f = f; ph[i].d = if ti || ahead <= 0.0 || f - d < 0.05 || pt < f - 0.01 { f } else { d };
        }
        let font = match look.font.as_str() { "dela" => F::Dela, "unbounded" => F::Unbounded, "condensed" => F::Condensed, "paint" => F::Paint, "russo" => F::Russo, _ => F::Fira };
        let fx = match look.fx.as_str() { "slam" => K::Slam, "drop" => K::Drop, "glitch" => K::Glitch, "stamp" => K::Stamp, "rise" => K::Rise, _ => K::Slide };
        Show { ahead, pal: pal(&look.palette), font, fx, parts: look.particles.clone(), back: look.backdrop.clone(), ph, artist: artist.to_uppercase(), seed, asp, inset, name: title.to_uppercase() }
    }
    fn add(v: &mut Vec<Phrase>, ws: Vec<Word>, title: bool, seed: u32) {
        let s = seed.wrapping_add(v.len() as u32 * 131);
        let long = (0..ws.len()).max_by_key(|&i| (ws[i].s.chars().count(), i)).unwrap();
        let acc = if ws[long].s.chars().count() >= 4 && h(s ^ 5) < 0.55 { long } else { usize::MAX };
        v.push(Phrase { t0: ws[0].t, t1: 0.0, f: 0.0, d: 0.0, ws, title, seed: s, acc });
    }

    pub fn asp(&self) -> (f32, f32) { (self.asp, self.inset) }

    /// Draws everything into `b`; returns the camera. `t` = song time, `tx` = the same clock for the words, `amb` = ambient clock, `age` = seconds since the track appeared.
    pub fn draw(&self, at: &mut Atlas, b: &mut Batch, tr: Option<&Track>, st: Rect, win: (f32, f32), t: f32, tx: f32, amb: f32, age: f32, mouse: (f32, f32), slot: f32, strobe: bool) -> Post {
        let p = &self.pal; let u = (st.h / 1000.0).min(st.w / 1500.0).max(0.25);
        let (low, full, kick) = tr.map_or((0.0, 0.0, 0.0), |x| (x.low(t), x.full(t), x.kick(t)));
        // the character keeps its own column: never off the right edge, never under the words
        let (mut ch0, mut cw0) = (st.h * 1.05, st.h * 1.05 * self.asp); if cw0 > st.w * 0.56 { ch0 *= st.w * 0.56 / cw0; cw0 = st.w * 0.56 }
        let cx = st.x + (st.w * 0.76).min(st.w - cw0 * 0.47);
        // background + camera hit
        let mut g = Inst { rect: [win.0 / 2.0, win.1 / 2.0, win.0 * 1.2, win.1 * 1.2], uv: [((st.x + st.w * 0.5) / win.0 - 0.5) / 1.2 + 0.5, 0.46, 1.25 * win.0 / st.w, 1.2], col: p.bg, col2: p.bg2, p0: [7.0, 0.0, 0.0, 0.0], p1: [0.0, 0.0, 0.28, 0.95], ..Default::default() };
        g.p1[3] -= low * 0.06; b.push(g);
        let hit = tr.and_then(|x| Track::last(&x.hits, t)).filter(|q| q.0 < 0.5);
        let (mut amp, mut hi, mut hd) = (0.0, 0u32, 9.0); if let Some((d, s, i)) = hit { amp = (-d * 10.0).exp() * (0.45 + 0.55 * s); hi = i as u32; hd = d; }
        if !strobe { amp *= 0.35 }

        self.backdrop(at, b, tr, st, u, t, amb, age, cx, low, kick);

        // character
        let e = out5(age / 1.05 - 0.12);
        if self.asp > 0.0 && e > 0.0 {
            let (mut ch, mut cw) = (ch0, cw0);
            let z = 1.0 + 0.012 * low + 0.02 * (amb * 0.35).sin() + amp * 0.03; ch *= z; cw *= z;
            let px = cx + (amb * 0.47).sin() * 7.0 * u - mouse.0 * 14.0 * u; let bob = (amb * 0.9).sin() * 6.0 * u;
            let py = st.y + st.h - ch * 0.5 + 0.045 * st.h + bob + (1.0 - e) * st.h * 0.42 - mouse.1 * 6.0 * u;
            let rot = (amb * 0.5).sin() * 0.006;
            let mut im = Inst { rect: [px, py, cw, ch], uv: [0.0, 0.0, 1.0, 1.0], col: [1.0, 1.0, 1.0, c01(e * 2.0)], p0: [slot, 0.0, 0.0, 0.0], p1: [rot, 0.0, 0.007, 0.0], ..Default::default() };
            // misprint silhouettes, pushed out by the kick
            let o = (9.0 + 26.0 * kick + 60.0 * amp) * u; let gh = if p.light { p.acc } else if p.bg[0] > 0.5 { rgb(0x0b0b0c) } else { p.acc };
            let mut s = im; s.rect[0] -= o; s.rect[1] += o * 0.35; s.col2 = gh; s.col[3] *= 0.92; b.push(s);
            if let Some(c) = p.outline { im.p1[3] = (5.0 * u).max(2.0); im.col = [c[0], c[1], c[2], im.col[3]]; }
            b.push(im);
        }

        // text
        let bw = if self.asp > 0.0 { let edge = cx - cw0 * (0.5 - self.inset.min(0.3)); (edge.min(if self.back == "brush" { cx - st.w * 0.3 } else { edge }) - st.x - st.w * 0.045).clamp(st.w * 0.34, st.w * 0.5) } else { st.w * 0.8 };
        let bx = Rect::new(st.x + st.w * 0.035, st.y + st.h * 0.2, bw, st.h * 0.56);
        let bx = |title: bool| if self.ahead > 0.0 && !title { Rect::new(bx.x, st.y + st.h * 0.14, bx.w, st.h * 0.52) } else { bx }; // room for the next line below
        let i = self.ph.partition_point(|q| q.f <= tx);
        for k in i.saturating_sub(2)..i { let q = &self.ph[k]; if tx < q.t1 + XO * 1.5 { let from = if q.d < q.f { Some(self.deck(at, k, bx(false), u)) } else { None }; self.phrase(at, b, q, tx, bx(q.title), u, kick, amp, amb, from); } }
        if let Some(q) = self.ph.get(i).filter(|q| q.d <= tx) { // the next line waits below, small
            let (px, v) = self.deck(at, i, bx(false), u); let (e, a) = (tx - q.d, if p.light { 0.66 } else { 0.78 });
            let g = out5(e / 0.2); let cap = at.cap(self.font, px); let x0 = v.iter().map(|w| w.0).fold(f32::MAX, f32::min); let (y0, y1) = (v[0].1 - cap, v[v.len() - 1].1);
            b.slab(Rect::new(x0 - 20.0 * u, y0 - cap * 0.15 + (1.0 - g) * 14.0 * u, 5.0 * u, (y1 - y0 + cap * 0.3) * g), 0.24, fade(p.acc, g));
            for (k, (w, (x, y))) in q.ws.iter().zip(v).enumerate() { let g = c01((e - k as f32 * 0.03) / 0.16); let mut x = x; if g > 0.0 { for c in w.s.chars() { x += at.put(b, self.font, px, c, x, y, p.ink, Fx { a: a * g, dy: (1.0 - out3(g)) * px * 0.6, blur: [0.0, (1.0 - g).powi(2) * px], ..Default::default() }); } } }
        }

        self.particles(b, st, u, amb, full, kick);
        if hd < 0.3 && strobe && (self.seed ^ hi) % 3 == 0 {
            b.push(Inst { rect: [st.cx(), st.cy(), st.w * 1.1, st.h * 1.1], uv: [0.5, 0.45, 0.0, 0.0], col: fade(p.ink, c01(amp * 1.5)), p0: [10.0, (t * 14.0).floor() + hi as f32, 0.0, 0.0], p1: [0.0, 0.0, amp, 0.0], ..Default::default() });
        }

        let a = h(hi * 7 + 3) * 6.283; let dir = if hi % 2 == 0 { [1.0, 0.12] } else { [a.cos(), a.sin()] }; let w = (hd * 62.0).cos();
        let flash = if strobe && hd < 0.11 { (1.0 - hd / 0.11) * (0.2 + 0.4 * amp) } else { 0.0 };
        Post {
            shift: [dir[0] * amp * 24.0 * u * w + (amb * 0.6).sin() * 2.0 * u, dir[1] * amp * 24.0 * u * w + (amb * 0.8).cos() * 2.0 * u],
            blur: [dir[0] * amp * amp * 78.0 * u, dir[1] * amp * amp * 78.0 * u], chroma: (amp - 0.08).max(0.0) * 11.0 * u, zoom: 1.012 + amp * 0.035 + kick * 0.006, rot: amp * (h(hi * 3) - 0.5) * 0.03,
            invert: if strobe && hi % 7 == 6 && hd < 0.075 { 1.0 } else { 0.0 }, grain: 0.035, time: amb, flash: fade(if p.light { rgb(0xffffff) } else { p.ink }, flash), ..Default::default()
        }
    }

    fn backdrop(&self, at: &mut Atlas, b: &mut Batch, tr: Option<&Track>, st: Rect, u: f32, t: f32, amb: f32, age: f32, cx: f32, low: f32, kick: f32) {
        let p = &self.pal; let cy = st.y + st.h * 0.43; let e = back(age / 0.7 - 0.2); if age < 0.14 { return; }
        let col = if p.light { p.acc } else if p.bg[0] > 0.5 { rgb(0x0b0b0c) } else { p.acc };
        let disc = |b: &mut Batch, r: f32, rough: f32, th: f32, seed: f32, rot: f32, c: Col| b.push(Inst { rect: [cx, cy, r * 2.0, r * 2.0], col: c, p0: [6.0, seed, 0.0, 0.0], p1: [rot, 0.0, rough, th], ..Default::default() });
        match self.back.as_str() {
            "sun" => { let r = st.h * (0.35 + 0.018 * low + 0.012 * kick) * e; disc(b, r, 9.0 * u, 0.0, 3.0, amb * 0.03, col); disc(b, r * 1.13, 7.0 * u, 3.0 * u, 8.0, -amb * 0.05, fade(p.ink, 0.8)); }
            "rings" => for i in 0..4 { let r = st.h * (0.2 + 0.105 * i as f32) * e * (1.0 + 0.03 * kick * (i + 1) as f32); disc(b, r, 8.0 * u, [22.0, 6.0, 12.0, 3.0][i] * u, i as f32 * 5.0, amb * [0.12, -0.2, 0.07, -0.1][i], if i % 2 == 0 { col } else { p.ink }); },
            "halftone" => { let s = st.h * 1.25; b.push(Inst { rect: [cx, cy + st.h * 0.1, s, s], col, p0: [5.0, (0.75 + 0.25 * low) * out3(age), 0.0, 0.0], p1: [0.0, 0.0, 19.0 * u, 1.0], ..Default::default() }) }
            "brush" => for i in 0..4u32 { let f = i as f32; let g = io(age / 0.5 - 0.2 - f * 0.16); if g <= 0.0 { continue; } let w = st.w * (0.62 - 0.05 * f);
                b.push(Inst { rect: [cx - 0.02 * st.w * f + 10.0 * u, cy + (f - 1.35) * st.h * 0.2, w, st.h * (0.2 + 0.06 * h(self.seed + i))], col: if i == 2 { p.ink } else { col }, p0: [9.0, h(self.seed ^ i) * 50.0, 0.0, 0.0], p1: [-0.27 + 0.04 * f, 0.0, g, 0.0], ..Default::default() }); },
            "bars" => { let n = 9; let bw = st.w * 0.052; for i in 0..n { let f = i as f32; let d = (f - 4.0).abs() * 0.05; let v = tr.map_or(0.2, |x| x.low(t - d) * 0.6 + x.full(t - d * 0.7) * 0.4);
                let hh = st.h * (0.2 + 0.72 * v * (1.0 - (f - 4.0).abs() * 0.09)) * out3(age - f * 0.05); let x = cx + (f - 4.0) * bw * 1.16;
                b.slab(Rect::new(x - bw / 2.0, st.y + st.h - hh, bw, hh + 40.0), 0.16, if i % 3 == 1 { fade(p.ink, 0.9) } else { col }); } }
            "marquee" => { let px = st.h * 0.235; let s = format!("{} — ", self.name); let w = at.width(F::Condensed, px, &s).max(1.0); let cap = at.cap(F::Condensed, px);
                for r in 0..4 { let y = st.y + st.h * 0.02 + cap + r as f32 * cap * 1.36; let v = amb * (26.0 + 9.0 * r as f32) * u; let mut x = st.x - w + if r % 2 == 0 { v % w } else { w - v % w }; let c = if r % 2 == 1 { fade(col, if p.light { 0.13 } else { 0.3 }) } else { fade(p.ink, if p.light { 0.07 } else { 0.1 }) };
                    while x < st.x + st.w { for ch in s.chars() { let a = at.put(b, F::Condensed, px, ch, x, y, c, Fx { a: c01(age * 2.0), ..Default::default() }); x += a; } } } }
            _ => { // like the clip: clean paper, only a soft shadow behind the character
                b.dot(cx - st.w * 0.02, st.y + st.h * 0.6, st.h * 1.1, st.h * 0.3, fade(if p.light { rgb(0x000000) } else { col }, if p.light { 0.1 } else { 0.22 + 0.12 * low })); }
        }
    }

    fn lay(&self, at: &mut Atlas, q: &Phrase, bx: Rect, u: f32) -> Lay {
        let f = self.font; let n = q.ws.len(); let w: Vec<f32> = q.ws.iter().map(|w| at.width(f, 100.0, &w.s)).collect();
        let sp = at.advance(f, 100.0, ' ').max(22.0); let cap = at.cap(f, 100.0); let lh = cap * 1.3;
        let just = matches!(f, F::Condensed | F::Dela) || q.title; // poster look: every row is stretched to the block
        // best split into rows
        let mut best = (0.0f32, 0u32);
        for m in 0..1u32 << (n - 1) {
            let mut rows = 1; let (mut mw, mut cw) = (0.0f32, 0.0f32);
            for i in 0..n { if i > 0 && m >> (i - 1) & 1 == 1 { rows += 1; mw = mw.max(cw); cw = 0.0; } cw += w[i] + if cw > 0.0 { sp } else { 0.0 }; }
            mw = mw.max(cw); let s = (bx.w / mw).min(bx.h / (rows as f32 * lh)).min(if q.title { 1.9 } else { 1.62 } * u) * (1.0 - 0.035 * (rows - 1) as f32);
            if s > best.0 + 1e-4 { best = (s, m) }
        }
        let mut rows: Vec<Vec<usize>> = vec![vec![]]; for i in 0..n { if i > 0 && best.1 >> (i - 1) & 1 == 1 { rows.push(vec![]) } rows.last_mut().unwrap().push(i); }
        let sc = best.0;
        let meta: Vec<(f32, f32)> = rows.iter().map(|r| { let w = r.iter().map(|&i| w[i]).sum::<f32>() + sp * (r.len() - 1) as f32; (w, if just { (bx.w / (w * sc)).clamp(1.0, 1.75) } else { 1.0 }) }).collect();
        let tot: f32 = meta.iter().map(|m| m.1 * lh * sc).sum(); let sh = (bx.h * 1.12 / tot).min(1.0); // rows that grew too much
        Lay { rows, w, meta, sc, sh, sp, cap, lh, hh: tot * sh, left: !q.title && self.fx != K::Slide && h(q.seed ^ 91) < 0.4 }
    }

    /// Where phrase `i` waits, under the block of the one before it: letter size and the pen position of every word.
    fn deck(&self, at: &mut Atlas, i: usize, bx: Rect, u: f32) -> (f32, Vec<(f32, f32)>) {
        let (q, l) = (&self.ph[i], self.lay(at, &self.ph[i.saturating_sub(1)], bx, u)); let f = self.font; let sp = l.sp; let n = q.ws.len();
        let w: Vec<f32> = q.ws.iter().map(|w| at.width(f, 100.0, &w.s)).collect(); let wide = |r: std::ops::Range<usize>| w[r.clone()].iter().sum::<f32>() + sp * (r.len() - 1) as f32;
        let (room, top) = (bx.w - 24.0 * u, 58.0 * u * 72.0 / l.cap); let fit = |x: f32| (100.0 * room / x).min(top);
        let mut cut = n; let mut px = fit(wide(0..n)); if px < top * 0.8 { for k in 1..n { let s = fit(wide(0..k).max(wide(k..n))) * 0.86; if s > px { px = s; cut = k } } }
        let cap = l.cap * px / 100.0; let mut y = bx.cy() + l.hh * 0.5 + 34.0 * u + cap; let mut v = vec![];
        for r in [0..cut, cut..n] { if r.is_empty() { continue; } let mut x = if l.left { bx.x + 24.0 * u } else { bx.cx() - wide(r.clone()) * px / 200.0 }; for k in r { v.push((x, y)); x += (w[k] + sp) * px / 100.0; } y += cap * 1.42; }
        (px, v)
    }

    #[allow(clippy::too_many_arguments)]
    fn phrase(&self, at: &mut Atlas, b: &mut Batch, q: &Phrase, t: f32, bx: Rect, u: f32, kick: f32, amp: f32, amb: f32, from: Option<(f32, Vec<(f32, f32)>)>) {
        let (p, f) = (&self.pal, self.font); let o = c01((t - q.t1) / XO); if o >= 1.0 { return; }
        let n = q.ws.len(); let l = self.lay(at, q, bx, u); let (sp, cap, lh, w100) = (l.sp, l.cap, l.lh, &l.w); let early = self.ahead > 0.0 && !q.title;
        let dur = (q.t1 - q.f).max(0.3); let z = (0.985 + 0.045 * c01((t - q.f) / dur.max(1.2)) + 0.016 * kick + 0.05 * amp) * l.sc;
        let vis = |i: usize| if early { 1.0 } else { out3((t - q.ws[i].t + LEAD) / 0.15) };
        let grow: Vec<f32> = l.rows.iter().map(|r| r.iter().map(|&i| vis(i)).fold(0.0, f32::max)).collect();
        let hh: f32 = l.meta.iter().zip(&grow).map(|(m, g)| lh * z * m.1 * l.sh * g).sum::<f32>() + if q.title { 46.0 * u } else { 0.0 };
        let mut y = bx.cy() - hh * 0.5 + (amb * 0.7).sin() * 3.0 * u; let mut put = vec![];
        for ((r, m), g) in l.rows.iter().zip(&l.meta).zip(&grow) {
            let s = z * m.1 * l.sh; let base = y + (lh * s + cap * s) * 0.5 * g; y += lh * s * g;
            let vw: f32 = r.iter().map(|&i| (w100[i] + sp) * vis(i)).sum::<f32>() - sp * vis(r[0]); let mut x = if l.left { bx.x } else { bx.cx() - vw * s * 0.5 };
            for &i in r { let v = vis(i); if v > 0.0 { put.push((i, x, base, s)); } x += (w100[i] + sp) * v * s; }
        }
        if early { // words that are not sung yet: pale, flying in from the waiting line
            let dim = if p.light { 0.3 } else if p.bg[0] > 0.5 { 0.5 } else { 0.4 };
            for &(i, x, y, s) in &put {
                let px = 100.0 * s; let a = (1.0 - c01((t - q.ws[i].t + LEAD) / 0.2)) * (1.0 - o); if a <= 0.0 { continue; }
                let e = c01((t - q.f - i as f32 * 0.02) / 0.24); let m = out5(e);
                let (x0, y0, k, a) = match &from { Some((fp, v)) => (v[i].0, v[i].1, fp / px, a * (dim + (0.7 - dim) * (1.0 - m))), None => (x + w100[i] * s * 0.1, y + px * 0.35, 0.8, a * dim * c01(e * 2.0)) };
                let (x, y, k) = (x0 + (x - x0) * m, y0 + (y - y0) * m, k + (1.0 - k) * m); let mut pen = 0.0; let bl = if e < 1.0 { (1.0 - e).powi(3) * px * 0.5 } else { 0.0 };
                for c in q.ws[i].s.chars() { let ad = at.advance(f, px, c); at.put(b, f, px, c, x + (pen + ad * 0.5) * k - ad * 0.5, y + px * 0.35 * (1.0 - k), p.ink, Fx { a, scale: k, blur: [0.0, bl], ..Default::default() }); pen += ad; }
            }
        }
        for (i, x, y, s) in put { if t >= q.ws[i].t - LEAD { self.word(at, b, q, i, t, x, y, 100.0 * s, w100[i] * s, cap * s, o, kick); } }
        if q.title && !self.artist.is_empty() {
            let e = out3((t - q.ws[n - 1].t - 0.12) / 0.25) * (1.0 - o); if e <= 0.0 { return; }
            let px = 25.0 * u; let w = at.width(F::UiBold, px, &self.artist).min(bx.w); let hs = px * 1.7; let x = bx.cx() - w * 0.5; let yy = y + 16.0 * u;
            let (c, tc) = if p.bg[0] > 0.5 && !p.light { (rgb(0x0b0b0c), rgb(0xffffff)) } else { (p.acc, rgb(0xffffff)) };
            b.slab(Rect::new(x - px * 0.9, yy, (w + px * 1.8) * e, hs), 0.24, c);
            if e > 0.55 { at.text_fit(b, F::UiBold, px, x, yy + hs * 0.5 + px * 0.34, bx.w + 1.0, fade(tc, (e - 0.55) / 0.45), &self.artist); }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn word(&self, at: &mut Atlas, b: &mut Batch, q: &Phrase, i: usize, t: f32, x: f32, y: f32, px: f32, w: f32, cap: f32, o: f32, kick: f32) {
        let p = &self.pal; let wd = &q.ws[i]; let d = t - wd.t + LEAD; let acc = i == q.acc; let n = wd.s.chars().count() as f32; let sd = q.seed.wrapping_add(i as u32 * 17);
        let mut col = if acc { p.acc } else { p.ink }; let f = self.font;
        let slab = self.fx == K::Stamp || (acc && self.fx == K::Slam && h(sd) < 0.5);
        if slab { // block wipe; under an accent word the block stays
            let (g, r) = (out3(d / 0.13), if acc { 0.0 } else { io((d - 0.12) / 0.16) }); let (a, c) = (0.24, fade(p.acc, 1.0 - o));
            let (x0, ww, hh) = (x - px * 0.13, w + px * 0.26, cap * 1.3);
            if r < 1.0 { b.slab(Rect::new(x0 + ww * r + o * px, y - cap * 1.15, ww * (g - r).max(0.0), hh), a * 0.6, c); }
            if acc { col = if p.bg[0] > 0.5 && !p.light { rgb(0xffffff) } else if p.light { rgb(0xffffff) } else { rgb(0x0b0b0c) } }
        }
        let cx = x + w * 0.5; let mut pen = x; let ov = o * o;
        for (k, c) in wd.s.chars().enumerate() {
            let kf = k as f32 / n; let adv = at.advance(f, px, c); let gx = pen; pen += adv; let sk = sd.wrapping_add(k as u32 * 31);
            let mut fx = Fx::default(); let v;
            match self.fx {
                K::Slide => { let e = c01((d - kf * 0.075) / 0.125); v = e; fx.dx = -(1.0 - out3(e)) * px * 0.95; fx.blur[0] = (1.0 - e).powi(2) * px * 2.0; fx.a = c01(e * 3.5); fx.dx -= ov * px * 1.3; fx.blur[0] += o * px * 2.4; }
                K::Slam => { let e = c01(d / 0.17); v = e; let s = 1.0 + (1.0 - back(e)) * 1.5; fx.scale = s * (1.0 + o * 0.35); fx.dx = (gx + adv * 0.5 - cx) * (fx.scale - 1.0); fx.rot = (1.0 - e) * (h(sd) - 0.5) * 0.35; fx.a = c01(e * 2.2); fx.blur = [(1.0 - e) * px * 0.35 + o * px * 0.5; 2]; }
                K::Drop => { let e = c01((d - kf * 0.13) / 0.2); v = e; fx.dy = -(1.0 - back(e)) * px * 0.95 + ov * px * 1.1; fx.blur[1] = (1.0 - e).powi(2) * px * 1.5 + o * px * 1.6; fx.rot = (1.0 - out3(e)) * (h(sk) - 0.5) * 1.1; fx.a = c01(e * 3.0); }
                K::Glitch => { let e = c01(d / 0.24); v = e.max(0.001); let q = 1.0 - e; fx.glitch = q * px * 0.75 + (kick - 0.55).max(0.0) * px * 0.35 + o * px * 1.4; fx.dx = (h(sk ^ (t * 30.0) as u32) - 0.5) * q * px * 0.4; fx.a = if e < 0.75 && h(sk ^ (t * 45.0) as u32) < 0.3 { 0.0 } else { 1.0 };
                    let g = q * 0.13 + kick * 0.018 + o * 0.3; if g > 0.004 && !(p.bg[0] > 0.5 && !p.light && acc) { for s in [-1.0, 1.0] { at.put(b, f, px, c, gx, y, if s < 0.0 { if acc { p.ink } else { p.acc } } else { mix(p.ink, p.bg, 0.45) }, Fx { dx: fx.dx + s * g * px, a: 0.8 * fx.a * (1.0 - o), ..fx }); } } }
                K::Stamp => { v = c01((d - 0.05 - kf * 0.1) / 0.05); fx.a = v; fx.dx = ov * px * 1.1; fx.blur[0] = o * px * 2.0; }
                K::Rise => { let e = c01((d - kf * 0.12) / 0.24); v = e; fx.dy = (1.0 - out5(e)) * px * 0.8 - ov * px * 0.9; fx.blur[1] = (1.0 - e).powi(2) * px * 1.1 + o * px * 1.3; fx.rot = (1.0 - out3(e)) * -0.4; fx.scale = 0.7 + 0.3 * out3(e); fx.a = c01(e * 2.5); }
            }
            if v <= 0.0 { continue; }
            fx.a *= 1.0 - o; at.put(b, f, px, c, gx, y, col, fx);
        }
    }

    fn particles(&self, b: &mut Batch, st: Rect, u: f32, amb: f32, full: f32, kick: f32) {
        let p = &self.pal; let (w, hh) = (st.w, st.h); let s0 = self.seed;
        let n = match self.parts.as_str() { "rain" => 90, "snow" => 70, "embers" => 60, "petals" => 34, "shards" => 30, _ => 44 };
        for i in 0..n as u32 {
            let r = |k: u32| h(s0 ^ i.wrapping_mul(977).wrapping_add(k * 7919)); let z = r(0); let wrap = |v: f32| (v.fract() + 1.0).fract();
            match self.parts.as_str() {
                "embers" => { let y = 1.05 - 1.1 * wrap(r(1) + amb * (0.05 + 0.13 * z)); let x = r(2) + 0.03 * (amb * (0.5 + r(3)) + r(4) * 6.0).sin(); let tw = 0.55 + 0.45 * (amb * (3.0 + 5.0 * r(5)) + r(6) * 6.0).sin(); let d = (2.5 + 8.0 * z * z + 4.0 * kick) * u; let c = if p.bg[0] > 0.5 && !p.light { rgb(0x0b0b0c) } else { p.acc };
                    b.dot(st.x + x * w, st.y + y * hh, d, d * 0.3, fade(c, tw * c01(y * 4.0))); }
                "snow" => { let y = wrap(r(1) + amb * (0.03 + 0.09 * z)) * 1.1 - 0.05; let x = wrap(r(2) + 0.02 * (amb * 0.7 + r(3) * 6.0).sin() - amb * 0.012); let d = (3.0 + 11.0 * z * z) * u; b.dot(st.x + x * w, st.y + y * hh, d, d * (0.15 + 0.35 * z), fade(p.ink, 0.35 + 0.5 * r(4))); }
                "rain" => { let y = wrap(r(1) + amb * (0.9 + 0.9 * z)) * 1.3 - 0.15; let x = r(2) * 1.15 - 0.05 - y * 0.12; let l = (50.0 + 110.0 * z) * u; b.slab(Rect::new(st.x + x * w, st.y + y * hh, (1.0 + 1.6 * z) * u.max(0.6), l), 0.17, fade(if i % 9 == 0 { p.acc } else { p.ink }, 0.16 + 0.36 * z)); }
                "petals" => { let y = wrap(r(1) + amb * (0.05 + 0.07 * z)) * 1.2 - 0.1; let x = wrap(r(2) - amb * (0.03 + 0.03 * r(3))) * 1.2 - 0.1 + 0.03 * (amb * 1.1 + r(4) * 6.0).sin(); let d = (13.0 + 26.0 * z * z) * u; let a = amb * (0.6 + 1.6 * r(5)) + r(6) * 6.3;
                    b.push(Inst { rect: [st.x + x * w, st.y + y * hh, d, d * (0.45 + 0.55 * (a * 0.8).cos().abs())], col: if i % 5 == 0 { p.ink } else { p.acc }, p0: [11.0, 0.0, 0.0, 0.0], p1: [a, 0.0, 0.0, 0.0], ..Default::default() }); }
                "shards" => { let y = 1.1 - 1.2 * wrap(r(1) + amb * (0.015 + 0.05 * z)); let x = r(2) + 0.02 * (amb * 0.4 + r(3) * 6.0).sin(); let d = (6.0 + 24.0 * z * z) * u * (1.0 + 0.35 * kick); let a = amb * (r(4) - 0.5) * 1.6 + r(5) * 6.0;
                    b.push(Inst { rect: [st.x + x * w, st.y + y * hh, d, d * (0.25 + 0.5 * r(6))], col: if i % 3 == 0 { p.acc } else { p.ink }, p1: [a, 0.9, 0.0, 0.0], ..Default::default() }); }
                _ => { // drifting soft ink dots from the reference clip
                    let x = wrap(r(1) + amb * (r(2) - 0.5) * 0.05 + 0.02 * (amb * 0.3 + r(3) * 6.0).sin()) * 1.06 - 0.03; let y = wrap(r(4) - amb * (0.008 + 0.03 * z)) * 1.06 - 0.03; let d = (4.0 + 17.0 * z.powi(3)) * u * (1.0 + 0.25 * full * r(5));
                    b.dot(st.x + x * w, st.y + y * hh, d, d * (0.12 + 0.3 * z), fade(if i % 11 == 0 { p.acc } else { p.ink }, 0.4 + 0.5 * r(6))); }
            }
        }
    }
}

/// Slanted black / red curtains that hide a track change. `x`: 0..1, fully covered at 0.5.
pub fn wipe(b: &mut Batch, win: (f32, f32), x: f32) {
    let (w, hh) = win; let e = if x < 0.5 { out3(x * 2.0) * 0.5 } else { 0.5 + 0.5 * (2.0 * x - 1.0).powi(2) }; let bw = w + hh * 0.5;
    for (k, c) in [(0.34, 0xf4f4f4), (0.17, 0x0a0a0b), (0.0, 0xe3061b)] { let q = e + (e - 0.5) * 0.0 + if x < 0.5 { k * (1.0 - e * 2.0) } else { -k * (e * 2.0 - 1.0) };
        let cx = w * 0.5 + (q - 0.5) * 2.0 * bw * 1.25; b.slab(Rect::new(cx - bw * 0.62, -20.0, bw * 1.24, hh + 40.0), 0.3, rgb(c)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every line of every song: seen before it is sung, on screen until it is sung to the end.
    #[test]
    fn early_words() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        for ahead in [0.0f32, 0.5, 1.0, 2.0] {
            let (mut lead, mut cut, mut deck, mut big) = (vec![], 0, 0, vec![]);
            for (key, look) in crate::library::looks(&root) {
                let ly = crate::library::lyrics(&root, &key); if ly.is_empty() { continue; }
                let s = Show::new(&look, &look.title, &look.artist, &ly, None, 200.0, (0.8, 0.1), ahead);
                for (i, q) in s.ph.iter().enumerate().filter(|x| !x.1.title) {
                    assert!(q.d <= q.f && q.f < q.t0 && q.t1 > q.f, "{key} {i} {} {} {} {}", q.d, q.f, q.t0, q.t1);
                    if i > 0 { assert!(s.ph[i - 1].f <= q.f, "{key} {i}"); assert!(s.ph[i - 1].t1 <= q.f + 0.12 || s.ph[i - 1].ws.last().unwrap().t > q.f - 0.1, "{key} {i} two big lines {} {}", s.ph[i - 1].t1, q.f); }
                    let l = q.ws.last().unwrap(); let nx = s.ph.get(i + 1).map_or(f32::MAX, |n| n.t0);
                    if q.t1 < l.e.min(nx - 0.08) { cut += 1; }
                    lead.push(q.t0 - q.d); big.push(q.t0 - q.f); if q.d < q.f { deck += 1; }
                }
            }
            lead.sort_by(f32::total_cmp); big.sort_by(f32::total_cmp); let n = lead.len(); let at = |v: &[f32], p: usize| v[(n - 1) * p / 100];
            println!("ahead {ahead}: {n} lines, seen before the voice p5 {:.2} p25 {:.2} p50 {:.2} p95 {:.2} s, big p5 {:.2} p50 {:.2} p95 {:.2}, below first {deck}, cut {cut}", at(&lead, 5), at(&lead, 25), at(&lead, 50), at(&lead, 95), at(&big, 5), at(&big, 50), at(&big, 95));
            assert_eq!(cut, 0); if ahead > 0.0 { assert!(at(&lead, 50) > ahead.min(1.3) * 0.7); }
        }
    }
}
