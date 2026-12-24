//! One-time analysis of a track (kicks, energy, waveform). Cached on disk, so visuals need no FFT at runtime.
use crate::audio::Decoder;
use std::path::Path;

pub const HZ: f32 = 100.0;
pub const PEAKS: usize = 240;
#[derive(Default, Clone)]
pub struct Track { pub dur: f32, pub gain: f32, pub low: Vec<u8>, pub full: Vec<u8>, pub high: Vec<u8>, pub peaks: Vec<u8>, pub kicks: Vec<(f32, f32)>, pub hits: Vec<(f32, f32)> }

fn env(v: &[u8], t: f32) -> f32 {
    if v.is_empty() || t < 0.0 { return 0.0; }
    let x = t * HZ; let i = x as usize; let g = |i: usize| v.get(i).copied().unwrap_or(0) as f32 / 255.0;
    g(i) + (g(i + 1) - g(i)) * x.fract()
}
impl Track {
    pub fn low(&self, t: f32) -> f32 { env(&self.low, t) }
    pub fn full(&self, t: f32) -> f32 { env(&self.full, t) }
    pub fn high(&self, t: f32) -> f32 { env(&self.high, t) }
    /// (seconds since the last event, its strength, its index)
    pub fn last(v: &[(f32, f32)], t: f32) -> Option<(f32, f32, usize)> { let i = v.partition_point(|k| k.0 <= t); (i > 0).then(|| (t - v[i - 1].0, v[i - 1].1, i - 1)) }
    pub fn kick(&self, t: f32) -> f32 { Self::last(&self.kicks, t).map_or(0.0, |(d, s, _)| (-d * 9.0).exp() * s) }

    pub fn analyze(p: &Path) -> Option<Track> {
        let mut d = Decoder::open(p)?;
        let sr = d.rate as f32; let hop = (sr / HZ) as usize;
        let k = |f: f32| 1.0 - (-2.0 * std::f32::consts::PI * f / sr).exp();
        let (kl, kh) = (k(120.0), k(4000.0));
        let (mut l1, mut l2, mut h1) = (0f32, 0f32, 0f32);
        let (mut el, mut ef, mut eh, mut pk, mut n) = (0f32, 0f32, 0f32, 0f32, 0usize);
        let (mut low, mut full, mut high, mut sq, mut cnt, mut peak) = (vec![], vec![], vec![], 0f64, 0u64, 0f32);
        while let Some(b) = d.next() {
            for f in b.chunks_exact(2) {
                let x = (f[0] + f[1]) * 0.5;
                l1 += kl * (x - l1); l2 += kl * (l1 - l2); h1 += kh * (x - h1);
                el += l2 * l2; ef += x * x; eh += (x - h1) * (x - h1); pk = pk.max(x.abs()); n += 1;
                if n == hop { let q = |e: f32| (e / hop as f32).sqrt(); low.push(q(el)); full.push(q(ef)); high.push(q(eh)); sq += ef as f64; cnt += hop as u64; peak = peak.max(pk); (el, ef, eh, pk, n) = (0.0, 0.0, 0.0, 0.0, 0); }
            }
        }
        if full.len() < 50 { return None; }
        let rms = (sq / cnt.max(1) as f64).sqrt() as f32;
        let gain = (0.17 / rms.max(1e-4)).clamp(0.25, 1.6).min(1.0f32.max(0.98 / peak.max(1e-3)));
        let norm = |v: &[f32]| { let mut s = v.to_vec(); s.sort_by(f32::total_cmp); let m = s[(s.len() - 1) * 98 / 100].max(1e-5); v.iter().map(|x| (x / m).min(1.0)).collect::<Vec<_>>() };
        let (low, full, high) = (norm(&low), norm(&full), norm(&high));
        // onsets: rise of (mostly low) energy against the local average
        let nov: Vec<f32> = (0..low.len()).map(|i| { let a = i.saturating_sub(3); (low[i] - low[a]).max(0.0) + 0.35 * (full[i] - full[a]).max(0.0) }).collect();
        let mut kicks: Vec<(f32, f32)> = vec![];
        for i in 2..nov.len() - 2 {
            let (a, b) = (i.saturating_sub(40), (i + 40).min(nov.len()));
            let m = nov[a..b].iter().sum::<f32>() / (b - a) as f32;
            if nov[i] > 0.12 && nov[i] > m * 2.2 && nov[i] >= nov[i - 1] && nov[i] >= nov[i - 2] && nov[i] > nov[i + 1] && nov[i] >= nov[i + 2] {
                let (t, s) = ((i as f32 - 1.5) / HZ, (nov[i] * low[(i + 2).min(low.len() - 1)].max(0.3)).min(1.0));
                match kicks.last_mut() { Some(l) if t - l.0 < 0.16 => if s > l.1 { *l = (t, s) }, _ => kicks.push((t, s)) }
            }
        }
        // camera hits: the strongest kicks, not closer than 1.9 s
        let mut o: Vec<_> = kicks.clone(); o.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut hits: Vec<(f32, f32)> = vec![];
        for k in o.iter().take(kicks.len() * 6 / 10) { if hits.iter().all(|h| (h.0 - k.0).abs() > 1.9) { hits.push(*k) } }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let q = |v: &[f32]| v.iter().map(|x| (x * 255.0) as u8).collect::<Vec<u8>>();
        let peaks = (0..PEAKS).map(|i| { let (a, b) = (i * full.len() / PEAKS, ((i + 1) * full.len() / PEAKS).max(i * full.len() / PEAKS + 1).min(full.len())); let s = &full[a..b]; ((s.iter().sum::<f32>() / s.len() as f32 * 0.7 + s.iter().fold(0.0, |m: f32, x| m.max(*x)) * 0.3).min(1.0) * 255.0) as u8 }).collect();
        Some(Track { dur: full.len() as f32 / HZ, gain, low: q(&low), full: q(&full), high: q(&high), peaks, kicks, hits })
    }
    pub fn save(&self, p: &Path) {
        let mut o = b"XYA2".to_vec();
        o.extend(self.dur.to_le_bytes()); o.extend(self.gain.to_le_bytes());
        for v in [&self.low, &self.full, &self.high, &self.peaks] { o.extend((v.len() as u32).to_le_bytes()); o.extend(v.iter()); }
        for v in [&self.kicks, &self.hits] { o.extend((v.len() as u32).to_le_bytes()); for k in v.iter() { o.extend(k.0.to_le_bytes()); o.extend(k.1.to_le_bytes()); } }
        let _ = std::fs::write(p, o);
    }
    pub fn load(p: &Path) -> Option<Track> {
        let b = std::fs::read(p).ok()?; let mut i = 4; if b.get(..4)? != b"XYA2" { return None; }
        fn u(b: &[u8], i: &mut usize) -> Option<[u8; 4]> { let r = b.get(*i..*i + 4)?.try_into().ok()?; *i += 4; Some(r) }
        let mut t = Track { dur: f32::from_le_bytes(u(&b, &mut i)?), gain: f32::from_le_bytes(u(&b, &mut i)?), ..Default::default() };
        for v in [&mut t.low, &mut t.full, &mut t.high, &mut t.peaks] { let n = u32::from_le_bytes(u(&b, &mut i)?) as usize; *v = b.get(i..i + n)?.to_vec(); i += n; }
        for v in [&mut t.kicks, &mut t.hits] { let n = u32::from_le_bytes(u(&b, &mut i)?); for _ in 0..n { v.push((f32::from_le_bytes(u(&b, &mut i)?), f32::from_le_bytes(u(&b, &mut i)?))); } }
        Some(t)
    }
}
