//! Song folder, titles, per-song look and timed lyrics.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use symphonia::core::{formats::FormatOptions, io::MediaSourceStream, meta::{MetadataOptions, StandardTagKey}, probe::Hint};

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Look { pub title: String, pub artist: String, pub character: String, pub palette: String, pub font: String, pub fx: String, pub particles: String, pub backdrop: String }
#[derive(Clone, Default)]
pub struct Word { pub t: f32, pub e: f32, pub s: String }
pub struct Song { pub path: PathBuf, pub key: String, pub title: String, pub artist: String, pub dur: f32, pub look: Look }

#[derive(Serialize, Deserialize, Default, Clone)]
struct Meta { len: u64, title: String, artist: String, dur: f32 }

const EXT: [&str; 7] = ["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"];
pub fn is_audio(p: &Path) -> bool { p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXT[..6].contains(&e.to_lowercase().as_str())) }
pub fn hash(s: &str) -> u32 { s.bytes().fold(2166136261, |h, b| (h ^ b as u32).wrapping_mul(16777619)) }

/// Folder that contains `Song` (next to the exe or above it).
pub fn root() -> PathBuf {
    let e = std::env::current_exe().unwrap_or_default();
    e.ancestors().skip(1).find(|d| d.join("Song").is_dir()).or(e.parent()).map(Path::to_path_buf).unwrap_or_default()
}

fn clean(s: &str) -> String {
    let mut o = s.replace('_', " ");
    for (a, b) in [('(', ')'), ('[', ']')] {
        while let Some(i) = o.to_lowercase().find(&format!("{a}sefon")).or_else(|| o.find(&format!("{a}muzanex"))) { let Some(j) = o[i..].find(b) else { break }; o.replace_range(i..=i + j, ""); }
    }
    o.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn tags(p: &Path) -> Meta {
    let mut m = Meta { len: std::fs::metadata(p).map_or(0, |m| m.len()), ..Default::default() };
    let (mut title, mut artist) = (String::new(), String::new());
    if let Ok(f) = std::fs::File::open(p) {
        let mut h = Hint::new(); if let Some(e) = p.extension().and_then(|e| e.to_str()) { h.with_extension(e); }
        if let Ok(mut r) = symphonia::default::get_probe().format(&h, MediaSourceStream::new(Box::new(f), Default::default()), &FormatOptions::default(), &MetadataOptions::default()) {
            let mut take = |r: &symphonia::core::meta::MetadataRevision| for t in r.tags() { match t.std_key { Some(StandardTagKey::TrackTitle) => title = t.value.to_string(), Some(StandardTagKey::Artist) => artist = t.value.to_string(), _ => {} } };
            if let Some(r) = r.metadata.get().as_ref().and_then(|m| m.current()) { take(r) }
            if let Some(r) = r.format.metadata().current() { take(r) }
            if let Some(t) = r.format.default_track() { if let (Some(n), Some(s)) = (t.codec_params.n_frames, t.codec_params.sample_rate) { m.dur = n as f32 / s as f32; } }
        }
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let (a, t) = stem.replace('–', "-").split_once(" - ").map_or((String::new(), stem.clone()), |(a, t)| (a.to_string(), t.to_string()));
    m.title = clean(if title.trim().is_empty() { &t } else { &title }); m.artist = clean(if artist.trim().is_empty() { &a } else { &artist });
    m
}

pub fn looks(root: &Path) -> BTreeMap<String, Look> { std::fs::read_to_string(root.join("data/songs.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }

/// Last change of the song folder and the size of everything in it.
pub type Folder = (std::time::SystemTime, u64);
pub fn folder(root: &Path) -> Option<Folder> {
    let d = root.join("Song"); let t = std::fs::metadata(&d).ok()?.modified().ok()?;
    Some((t, std::fs::read_dir(d).ok()?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()))
}
/// Is a song still being written? Opening it without sharing it for writing fails then.
pub fn copying(root: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::read_dir(root.join("Song")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_audio(p)).any(|p| std::fs::OpenOptions::new().read(true).share_mode(1).open(p).is_err_and(|e| e.raw_os_error() == Some(32)))
}
pub fn scan(root: &Path) -> Vec<Song> {
    let looks = looks(root); let idx = root.join("cache/index.json");
    let old: BTreeMap<String, Meta> = std::fs::read_to_string(&idx).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut new = BTreeMap::new(); let mut v = vec![];
    let chars = characters(root);
    for e in std::fs::read_dir(root.join("Song")).into_iter().flatten().flatten() {
        let p = e.path(); if !is_audio(&p) { continue; }
        let key = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let len = e.metadata().map_or(0, |m| m.len());
        let m = old.get(&key).filter(|m| m.len == len).cloned().unwrap_or_else(|| tags(&p));
        let mut l = looks.get(&key).cloned().unwrap_or_default(); let h = hash(&key) as usize;
        let pick = |s: &mut String, o: &[&str], k: usize| if s.is_empty() { *s = o[(h >> k) % o.len()].into() };
        pick(&mut l.palette, &["white", "white", "black", "red"], 0); pick(&mut l.font, &["fira", "dela", "unbounded", "condensed", "russo"], 3);
        pick(&mut l.fx, &["slide", "slam", "drop", "glitch", "stamp", "rise"], 6); pick(&mut l.particles, &["dots", "embers", "petals", "shards", "snow", "rain"], 9); pick(&mut l.backdrop, &["none", "sun", "halftone", "brush", "rings", "bars"], 12);
        if chars.contains(&key) { l.character = key.clone() } // own picture dropped next to the others
        if (l.character.is_empty() || !chars.contains(&l.character)) && !chars.is_empty() { l.character = chars[h % chars.len()].clone(); }
        v.push(Song { title: if l.title.is_empty() { m.title.clone() } else { l.title.clone() }, artist: if l.artist.is_empty() { m.artist.clone() } else { l.artist.clone() }, dur: m.dur, path: p, look: l, key: key.clone() });
        new.insert(key, m);
    }
    v.sort_by_key(|s| (s.title.to_lowercase(), s.artist.to_lowercase()));
    let _ = std::fs::create_dir_all(root.join("cache"));
    if let Ok(s) = serde_json::to_string(&new) { let _ = std::fs::write(idx, s); }
    v
}
pub fn characters(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root.join("data/characters")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).filter_map(|p| Some(p.file_stem()?.to_string_lossy().to_string())).collect();
    v.sort(); v
}

fn stamp(s: &str) -> Option<f32> { let (m, s) = s.split_once(':')?; Some(m.trim().parse::<f32>().ok()? * 60.0 + s.trim().parse::<f32>().ok()?) }
/// Reads enhanced LRC (`<mm:ss.xx>word`) and plain LRC (words are spread over the line).
pub fn lyrics(root: &Path, key: &str) -> Vec<Vec<Word>> {
    let Ok(s) = std::fs::read_to_string(root.join("data/lyrics").join(format!("{key}.lrc"))) else { return vec![] };
    let mut raw: Vec<(f32, Vec<(f32, String)>, f32)> = vec![];
    for l in s.lines() {
        let l = l.trim(); let Some(r) = l.strip_prefix('[') else { continue }; let Some((a, body)) = r.split_once(']') else { continue }; let Some(t) = stamp(a) else { continue };
        let mut ws: Vec<(f32, String)> = vec![]; let mut end = 0.0;
        if body.contains('<') {
            for p in body.split('<').skip(1) { let Some((a, w)) = p.split_once('>') else { continue }; let Some(t) = stamp(a) else { continue }; let w = w.trim(); if w.is_empty() { end = t } else { ws.push((t, w.into())) } }
        } else { ws = body.split_whitespace().map(|w| (-1.0, w.to_string())).collect() }
        raw.push((t, ws, end));
    }
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));
    let next: Vec<f32> = (0..raw.len()).map(|i| raw.get(i + 1).map_or(raw[i].0 + 4.0, |n| n.0)).collect();
    raw.into_iter().zip(next).filter(|(r, _)| !r.1.is_empty()).map(|((t, ws, end), nx)| {
        let n: usize = ws.iter().map(|w| w.1.chars().count() + 1).sum(); let span = (nx - t).min(n as f32 * 0.085).max(0.2); let mut c = 0;
        let mut v: Vec<Word> = ws.into_iter().map(|(a, s)| { let k = s.chars().count() + 1; let w = if a < 0.0 { Word { t: t + span * c as f32 / n as f32, e: 0.0, s } } else { Word { t: a, e: 0.0, s } }; c += k; w }).collect();
        let l = v.len(); for i in 0..l { v[i].e = if i + 1 < l { v[i + 1].t } else if end > 0.0 { end } else { t + span }; }
        v
    }).collect()
}
