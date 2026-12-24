//! Application state, input and the black/white/red interface.
use crate::analysis::Track;
use crate::audio::{qpc, Cmd, Player};
use crate::gfx::*;
use crate::library::{self, hash, Song};
use crate::media::Media;
use crate::scene::{out3, pal, wipe, Pal, Show};
use crate::text::{Atlas, F};
use crate::win;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::HWND;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings { pub volume: f32, pub shuffle: bool, pub repeat: u8, pub last: String, pub pos: f32, pub fps: u32, pub draw_in_game: bool, pub strobe: bool, pub tray: bool, pub hotkeys: bool, pub list: bool, pub ahead: f32, pub offsets: BTreeMap<String, f32>, pub window: [i32; 4], pub maximized: bool }
impl Default for Settings { fn default() -> Self { Settings { volume: 0.8, shuffle: false, repeat: 1, last: String::new(), pos: 0.0, fps: 60, draw_in_game: false, strobe: true, tray: false, hotkeys: true, list: true, ahead: 1.0, offsets: BTreeMap::new(), window: [0; 4], maximized: false } } }

#[derive(Debug)]
pub enum Ev { Move(f32, f32), Leave, Down(f32, f32), Up, Double(f32, f32), Wheel(f32), Key(u32, bool), Size(u32, u32), Drop(Vec<PathBuf>), Media(u32), Loaded, Ended, Foreground, Device }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Play(usize), Toggle, Next, Prev, Shuffle, Repeat, Mute, Volume(Rect), Seek(Rect), Full, Gear, Min, Max, Close, Fps(u32), Game, Strobe, Tray, Hotkeys, Ahead(f32), Offset(f32), OffsetReset, Folder, List, Nothing }

enum Job { Char { gen: u32, path: PathBuf }, Thumbs(Vec<String>) }
enum Done { Char { gen: u32, im: Option<Image> }, Thumbs(Image), Track { key: String, t: Track } }
#[derive(Default)]
pub struct Queue { q: Mutex<VecDeque<(String, PathBuf)>>, cv: Condvar, pub quiet: AtomicBool }

const BLACK: Col = [0.027, 0.027, 0.031, 1.0]; const RED: Col = [0.89, 0.024, 0.106, 1.0]; const WHITE: Col = [0.965, 0.965, 0.965, 1.0];
const GRAY: Col = [0.55, 0.55, 0.57, 1.0]; const DARK: Col = [0.115, 0.115, 0.125, 1.0]; const K: f32 = 0.055;

pub fn now() -> f64 { use std::sync::OnceLock; static Z: OnceLock<(i64, f64)> = OnceLock::new(); let (z, f) = *Z.get_or_init(|| (qpc(), win::qpf())); (qpc() - z) as f64 / f }
fn tm(t: f32) -> String { let t = t.max(0.0) as u32; format!("{}:{:02}", t / 60, t % 60) }
fn toward(v: &mut f32, to: f32, dt: f32, rate: f32) -> bool { let d = to - *v; if d.abs() < 0.002 { *v = to; return false; } *v += d * (1.0 - (-dt * rate).exp()); true }

pub struct App {
    pub hwnd: HWND, pub root: PathBuf, pub songs: Vec<Song>, pub cur: usize, pub set: Settings, player: Option<Player>, pub playing: bool, gen: u32, fake: f32,
    pub gfx: Option<Gfx>, atlas: Atlas, stage: Batch, ui: Batch, show: Option<Show>, track: Option<Track>, view: usize, thumbs: HashMap<String, usize>, durs: f32,
    jobs: Option<Sender<Job>>, done: Receiver<Done>, tx: Sender<Done>, queue: Arc<Queue>, pic: Option<Option<Image>>, media: Option<Media>,
    pub w: f32, pub h: f32, pub dpi: f32, mouse: (f32, f32), par: (f32, f32), hot: Vec<(Rect, Act)>, drag: Option<Act>, down: Option<Act>, anim: HashMap<u32, f32>, moving: bool,
    last: f64, amb: f32, flow: f32, gray: f32, age0: f64, wipe: f32, pub awake: f64, seen: f64, scroll: f32, scroll_to: f32, side: f32, bar: f32, lay: (f32, f32), panel: f32, gear: bool,
    pub full: bool, pub game: bool, toast: (String, f64), bag: Vec<usize>, back: Vec<usize>, muted: bool, rng: u32, pub hz: f32, stamp: Option<library::Folder>, glimpse: Option<library::Folder>, pub frames: u64,
}

impl App {
    pub fn new(hwnd: HWND, offline: bool) -> App {
        let root = library::root(); let set: Settings = std::fs::read_to_string(root.join("data/settings.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let (tx, done) = channel(); let raw = hwnd.0 as isize;
        let mut a = App { hwnd, songs: library::scan(&root), root, cur: usize::MAX, player: (!offline).then(|| Player::new(move || win::post(raw, win::WM_ENDED, 0))), playing: false, gen: 0, fake: 0.0,
            gfx: None, atlas: Atlas::new(), stage: Batch::default(), ui: Batch::default(), show: None, track: None, view: usize::MAX, thumbs: HashMap::new(), durs: 0.0, jobs: None, done, tx, queue: Default::default(), pic: None, media: None,
            w: 1280.0, h: 800.0, dpi: 1.0, mouse: (-1.0, -1.0), par: (0.0, 0.0), hot: vec![], drag: None, down: None, anim: HashMap::new(), moving: false, last: now(), amb: 7.0, flow: 0.0, gray: 0.0, age0: 0.0, wipe: 1.0, awake: 0.0, seen: 0.0, scroll: 0.0, scroll_to: 0.0,
            side: if set.list { 1.0 } else { 0.0 }, bar: 1.0, lay: (if set.list { 1.0 } else { 0.0 }, 1.0), panel: 0.0, gear: false, full: false, game: false, toast: (String::new(), 0.0), bag: vec![], back: vec![], muted: false, rng: qpc() as u32 | 1, hz: 60.0, stamp: None, glimpse: None, frames: 0, set };
        a.stamp = library::folder(&a.root);
        if !offline {
            a.media = Media::new(hwnd).ok(); a.workers(); a.enqueue();
            a.volume(a.set.volume);
            let i = a.songs.iter().position(|s| s.key == a.set.last).unwrap_or(0); let p = a.set.pos;
            if !a.songs.is_empty() { a.open(i, p, false); }
        }
        a
    }

    // ---------- background work ----------
    fn workers(&mut self) {
        let (jt, jr) = channel::<Job>(); self.jobs = Some(jt); let (tx, root, raw) = (self.tx.clone(), self.root.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || for j in jr {
            let d = match j { Job::Char { gen, path } => Done::Char { gen, im: Image::load(&path) }, Job::Thumbs(v) => Done::Thumbs(thumbs(&root, &v)) };
            if tx.send(d).is_err() { return; } win::post(raw, win::WM_LOADED, 0);
        });
        let (tx, root, q, raw) = (self.tx.clone(), self.root.clone(), self.queue.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || { win::background_thread(); loop {
            let (key, path) = { let mut g = q.q.lock().unwrap(); while g.is_empty() || q.quiet.load(Relaxed) { g = q.cv.wait(g).unwrap(); } g.pop_front().unwrap() };
            let c = cache(&root, &key, &path); if c.exists() { continue; }
            if let Some(t) = Track::analyze(&path) { t.save(&c); let _ = tx.send(Done::Track { key, t }); win::post(raw, win::WM_LOADED, 0); }
        } });
    }
    fn enqueue(&mut self) {
        let mut g = self.queue.q.lock().unwrap(); g.clear(); g.extend(self.songs.iter().map(|s| (s.key.clone(), s.path.clone()))); drop(g); self.queue.cv.notify_all();
        self.thumb_job();
    }
    fn thumb_job(&mut self) {
        let mut v: Vec<String> = self.songs.iter().map(|s| s.look.character.clone()).filter(|c| !c.is_empty()).collect(); v.sort(); v.dedup(); v.truncate(64);
        self.thumbs = v.iter().cloned().enumerate().map(|(i, c)| (c, i)).collect(); self.durs = self.songs.iter().map(|s| s.dur).sum();
        if self.gfx.is_some() { if let Some(j) = &self.jobs { let _ = j.send(Job::Thumbs(v)); } }
    }
    fn char_job(&self) { if self.gfx.is_none() { return; } if let (Some(s), Some(j)) = (self.songs.get(self.cur), &self.jobs) { let _ = j.send(Job::Char { gen: self.gen, path: self.root.join("data/characters").join(format!("{}.png", s.look.character)) }); } }
    fn loaded(&mut self) {
        while let Ok(d) = self.done.try_recv() { match d {
            Done::Char { gen, im } => if gen == self.gen { self.pic = Some(im); self.wake(1.0); },
            Done::Thumbs(im) => { if let Some(g) = &mut self.gfx { g.set_image(3, Some(&im)); } self.wake(0.3); }
            Done::Track { key, t } => if self.songs.get(self.cur).is_some_and(|s| s.key == key) { self.track = Some(t); if self.view == self.cur { self.build(None); } self.wake(0.5); },
        } }
    }

    // ---------- playback ----------
    pub fn pos(&self) -> f32 { self.player.as_ref().map_or(self.fake, |p| p.pos() as f32) }
    fn dur(&self) -> f32 { self.track.as_ref().map(|t| t.dur).or(self.songs.get(self.cur).map(|s| s.dur)).unwrap_or(0.0).max(0.01) }
    fn volume(&mut self, v: f32) { self.set.volume = v.clamp(0.0, 1.0); let a = if self.muted { 0.0 } else { self.set.volume * self.set.volume }; if let Some(p) = &self.player { p.send(Cmd::Volume(a)); } }
    fn open(&mut self, i: usize, at: f32, play: bool) {
        let Some(s) = self.songs.get(i) else { return }; let same = self.cur == i && self.view == i;
        self.cur = i; self.gen += 1; self.playing = play;
        self.track = Track::load(&cache(&self.root, &s.key, &s.path));
        if self.track.is_none() { self.queue.q.lock().unwrap().push_front((s.key.clone(), s.path.clone())); self.queue.cv.notify_all(); }
        let gain = self.track.as_ref().map_or(1.0, |t| t.gain);
        if let Some(p) = &self.player { p.send(Cmd::Load { path: s.path.clone(), at: at as f64, play, gain, gen: self.gen }); p.hint(at as f64); }
        if let Some(m) = &self.media { m.song(&s.title, &s.artist, &self.root.join("data/characters/thumb").join(format!("{}.png", s.look.character))); m.playing(play); }
        win::tray_tip(self.hwnd, &format!("{} — {}", s.title, s.artist));
        win::title(self.hwnd, &if s.artist.is_empty() { s.title.clone() } else { format!("{} — {}", s.title, s.artist) });
        self.set.last = s.key.clone(); self.set.pos = at;
        if !same { self.pic = None; if self.gfx.is_some() { self.wipe = if self.view == usize::MAX { 0.5 } else { 0.0 }; self.char_job(); } }
        let rh = 60.0 * self.s(); let (y, vh) = (i as f32 * rh, self.list_rect().h); if y < self.scroll_to + rh || y > self.scroll_to + vh - rh * 2.0 { self.scroll_to = y - vh * 0.4; }
        if self.player.is_some() && play { self.save(); }
        self.wake(2.0);
    }
    pub fn toggle(&mut self) { if self.cur >= self.songs.len() { return; } self.playing = !self.playing; if let Some(p) = &self.player { p.send(if self.playing { Cmd::Play } else { Cmd::Pause }); } if let Some(m) = &self.media { m.playing(self.playing); } self.wake(1.6); }
    fn rand(&mut self) -> u32 { self.rng ^= self.rng << 13; self.rng ^= self.rng >> 17; self.rng ^= self.rng << 5; self.rng }
    fn next(&mut self, auto: bool) {
        let n = self.songs.len(); if n == 0 { return; }
        if auto && self.set.repeat == 2 { let c = self.cur; return self.open(c, 0.0, true); }
        self.back.push(self.cur); if self.back.len() > 200 { self.back.remove(0); }
        let i = if self.set.shuffle && n > 1 {
            if self.bag.is_empty() { self.bag = (0..n).filter(|&i| i != self.cur).collect(); for k in (1..self.bag.len()).rev() { let j = self.rand() as usize % (k + 1); self.bag.swap(k, j); } }
            self.bag.pop().unwrap()
        } else {
            if auto && self.set.repeat == 0 && self.cur + 1 >= n { let c = self.cur; return self.open(c, 0.0, false); }
            (self.cur.wrapping_add(1)) % n
        };
        self.open(i, 0.0, true);
    }
    fn prev(&mut self) { let n = self.songs.len(); if n == 0 { return; } if self.pos() > 4.0 { return self.seek(0.0); } let i = self.back.pop().filter(|&i| i < n).unwrap_or((self.cur + n - 1) % n); self.open(i, 0.0, true); }
    fn seek(&mut self, t: f32) { let t = t.clamp(0.0, (self.dur() - 0.3).max(0.0)); self.fake = t; if let Some(p) = &self.player { p.send(Cmd::Seek(t as f64)); p.hint(t as f64); } self.wake(0.6); }
    pub fn save(&mut self) {
        if self.player.is_none() { return; }
        self.set.pos = if self.cur < self.songs.len() { self.pos() } else { 0.0 }; let _ = std::fs::create_dir_all(self.root.join("data"));
        if let Ok(s) = serde_json::to_string_pretty(&self.set) { let _ = std::fs::write(self.root.join("data/settings.json"), s); }
    }
    /// Called every other second while the window is in use: picks up songs that were added or removed.
    pub fn watch(&mut self) {
        let t = library::folder(&self.root); let calm = t == self.glimpse; self.glimpse = t;
        if t != self.stamp && calm && !library::copying(&self.root) { self.rescan(); }
    }
    fn rescan(&mut self) {
        self.stamp = library::folder(&self.root);
        let k = self.songs.get(self.cur).map(|s| s.key.clone()); let old = self.songs.len(); self.songs = library::scan(&self.root); self.back.clear(); self.bag.clear();
        self.cur = k.and_then(|k| self.songs.iter().position(|s| s.key == k)).unwrap_or(usize::MAX); self.view = self.cur; self.enqueue();
        if self.cur == usize::MAX && !self.songs.is_empty() { self.open(0, 0.0, false); }
        if self.songs.len() > old { self.say(format!("Добавлено: {}", self.songs.len() - old)); }
        self.wake(1.0);
    }
    fn say(&mut self, s: String) { self.toast = (s, now()); self.wake(2.2); }
    pub fn wake(&mut self, s: f64) { self.awake = self.awake.max(now() + s); }

    // ---------- graphics life cycle ----------
    pub fn attach(&mut self, w: u32, h: u32, hwnd: Option<HWND>) -> bool {
        if self.gfx.is_none() {
            let Ok(g) = Gfx::new(hwnd, w, h) else { return false }; self.atlas.reset(); self.gfx = Some(g); (self.w, self.h) = (w as f32, h as f32); self.pic = None; self.view = usize::MAX;
            self.wipe = 0.5; self.thumb_job(); self.char_job(); self.last = now(); self.wake(2.0);
        }
        true
    }
    /// Frees every byte of video memory.
    pub fn detach(&mut self) { if self.gfx.take().is_some() { self.show = None; self.view = usize::MAX; self.pic = None; self.atlas = Atlas::new(); self.stage = Batch::default(); self.ui = Batch::default(); win::trim(); } }
    pub fn set_game(&mut self, on: bool) { if on != self.game { self.game = on; self.queue.quiet.store(on, Relaxed); self.queue.cv.notify_all(); win::polite(on); self.wake(0.5); } }

    fn build(&mut self, im: Option<Option<Image>>) {
        let Some(s) = self.songs.get(self.cur) else { return };
        let asp = match (&im, &self.show) { (Some(Some(i)), _) => (i.w as f32 / i.h as f32, i.inset()), (Some(None), _) => (0.0, 0.0), (None, Some(o)) => o.asp(), _ => (0.0, 0.0) };
        if let (Some(i), Some(g)) = (&im, &mut self.gfx) { g.set_image(1, i.as_ref()); }
        self.show = Some(Show::new(&s.look, &s.title, &s.artist, &library::lyrics(&self.root, &s.key), self.track.as_ref(), self.dur(), asp, self.set.ahead.clamp(0.0, 3.0)));
        if im.is_some() { self.age0 = now(); self.view = self.cur; self.wake(3.0); }
    }
    /// Test helper: jump straight to a settled state without threads.
    pub fn pose(&mut self, i: usize, t: f32) {
        self.cur = i; self.fake = t; self.playing = true; let s = &self.songs[i]; let c = cache(&self.root, &s.key, &s.path);
        self.track = Track::load(&c).or_else(|| { let t = Track::analyze(&s.path)?; let _ = std::fs::create_dir_all(self.root.join("cache")); t.save(&c); Some(t) });
        let im = Image::load(&self.root.join("data/characters").join(format!("{}.png", s.look.character)));
        if self.view == usize::MAX { self.thumb_job(); let mut v: Vec<_> = self.thumbs.iter().map(|(a, b)| (*b, a.clone())).collect(); v.sort(); let im = thumbs(&self.root, &v.into_iter().map(|x| x.1).collect::<Vec<_>>()); if let Some(g) = &mut self.gfx { g.set_image(3, Some(&im)); } }
        self.build(Some(im)); self.age0 = now() - 30.0; self.wipe = 1.0;
    }
    pub fn warp(&mut self, t: f32) { self.fake = t; }
    /// The picture is still being prepared.
    pub fn loading(&self) -> bool { self.view != self.cur || self.pic.is_some() }
    pub fn debug(&mut self, gear: bool, full: bool, wipe: f32, game: bool, mouse: (f32, f32)) { self.gear = gear; self.full = full; self.wipe = wipe; self.game = game; self.mouse = mouse; }

    // ---------- input ----------
    pub fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => { if (x, y) != self.mouse { self.mouse = (x, y); self.seen = now(); if let Some(a) = self.drag { self.dragged(a); } self.wake(0.7); } }
            Ev::Leave => { self.mouse = (-1.0, -1.0); self.wake(0.6); }
            Ev::Down(x, y) => { self.mouse = (x, y); self.down = self.over(); if let Some(a @ (Act::Seek(_) | Act::Volume(_))) = self.down { self.drag = Some(a); self.dragged(a); } if self.gear && self.down.is_none() { self.gear = false; } self.wake(1.0); }
            Ev::Up => { if let Some(Act::Seek(r)) = self.drag { let t = (self.mouse.0 - r.x) / r.w * self.dur(); self.seek(t); } let was = self.drag.take().is_some(); let d = self.down.take(); if !was && d.is_some() && d == self.over() { self.act(d.unwrap()); } self.wake(1.0); }
            Ev::Double(x, y) => { self.mouse = (x, y); if self.over().is_none() && !self.gear { self.act(Act::Full); } else { self.event(Ev::Down(x, y)); } }
            Ev::Wheel(d) => { if self.side > 0.5 && self.mouse.0 < 340.0 * self.s() && self.mouse.1 < self.h - 96.0 * self.s() { self.scroll_to -= d * 150.0 * self.s(); } else { self.nudge(d * 0.05); } self.wake(1.0); }
            Ev::Key(k, ctrl) => self.key(k, ctrl),
            Ev::Size(w, h) => { if w > 0 && h > 0 { (self.w, self.h) = (w as f32, h as f32); if let Some(g) = &mut self.gfx { if g.resize(w, h).is_err() { self.detach(); } } self.wake(0.5); } }
            Ev::Drop(v) => {
                let d = self.root.join("Song"); let _ = std::fs::create_dir_all(&d);
                for p in v { let l: Vec<PathBuf> = if p.is_dir() { std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).collect() } else { vec![p] }; for f in l { if library::is_audio(&f) { let to = d.join(f.file_name().unwrap()); if !to.exists() { let _ = std::fs::copy(&f, to); } } } }
                self.rescan();
            }
            Ev::Media(b) => match b { 0 => if !self.playing { self.toggle() }, 1 | 2 => if self.playing { self.toggle() }, 6 => self.next(false), 7 => self.prev(), 10 => self.toggle(), 11 => self.nudge(0.05), 12 => self.nudge(-0.05), _ => {} },
            Ev::Loaded => self.loaded(),
            Ev::Ended => if self.player.as_ref().is_some_and(|p| p.ended.load(Relaxed) == self.gen) && self.playing { self.next(true) },
            Ev::Foreground => self.watch(),
            Ev::Device => self.detach(),
        }
    }
    fn over(&self) -> Option<Act> { self.hot.iter().rev().find(|h| h.0.has(self.mouse)).map(|h| h.1) }
    fn nudge(&mut self, d: f32) { self.muted = false; let v = self.set.volume + d; self.volume(v); self.say(format!("Громкость {:.0}%", self.set.volume * 100.0)); }
    fn dragged(&mut self, a: Act) { if let Act::Volume(r) = a { self.muted = false; self.volume((self.mouse.0 - r.x) / r.w); } }
    fn key(&mut self, k: u32, ctrl: bool) {
        match k {
            0x20 => self.toggle(),
            0x25 => if ctrl { self.prev() } else { let t = self.pos() - 5.0; self.seek(t) },
            0x27 => if ctrl { self.next(false) } else { let t = self.pos() + 5.0; self.seek(t) },
            0x26 => self.nudge(0.05), 0x28 => self.nudge(-0.05),
            0x46 | 0x7A => self.act(Act::Full), 0x1B => if self.gear { self.gear = false; self.wake(1.0) } else if self.full { self.act(Act::Full) },
            0x09 | 0x4C => self.act(Act::List), 0x4D => self.act(Act::Mute), 0x53 => self.act(Act::Shuffle), 0x52 => self.act(Act::Repeat), 0x4E => self.next(false), 0x50 => self.prev(),
            0xDB => self.act(Act::Offset(-0.05)), 0xDD => self.act(Act::Offset(0.05)), 0xBC if ctrl => self.act(Act::Gear), _ => {}
        }
    }
    fn act(&mut self, a: Act) {
        self.wake(1.2);
        match a {
            Act::Play(i) => if i == self.cur { self.toggle() } else { self.back.push(self.cur); self.open(i, 0.0, true) },
            Act::Toggle => self.toggle(), Act::Next => self.next(false), Act::Prev => self.prev(),
            Act::Shuffle => { self.set.shuffle ^= true; self.bag.clear(); self.say(if self.set.shuffle { "Вперемешку" } else { "По порядку" }.into()) }
            Act::Repeat => { self.set.repeat = (self.set.repeat + 1) % 3; self.say(["Без повтора", "Повтор списка", "Повтор трека"][self.set.repeat as usize].into()) }
            Act::Mute => { self.muted ^= true; let v = self.set.volume; self.volume(v); }
            Act::Full => { self.full ^= true; self.gear = false; win::fullscreen(self.hwnd, self.full); }
            Act::Gear => self.gear ^= true, Act::List => if !self.full { self.set.list ^= true },
            Act::Min => win::minimize(self.hwnd), Act::Max => if self.full { self.act(Act::Full) } else { win::maximize(self.hwnd) }, Act::Close => win::close(self.hwnd),
            Act::Fps(n) => self.set.fps = n, Act::Game => self.set.draw_in_game ^= true, Act::Strobe => self.set.strobe ^= true, Act::Tray => self.set.tray ^= true,
            Act::Hotkeys => { self.set.hotkeys ^= true; win::hotkeys(self.hwnd, self.set.hotkeys); }
            Act::Ahead(v) => { self.set.ahead = v; if self.view == self.cur { self.build(None); } }
            Act::Offset(d) => if let Some(s) = self.songs.get(self.cur) { let v = self.set.offsets.entry(s.key.clone()).or_default(); *v = ((*v + d) * 100.0).round() / 100.0; let v = *v; self.say(format!("Текст {} на {:.2} с", if v < 0.0 { "раньше" } else { "позже" }, v.abs())) },
            Act::OffsetReset => { if let Some(s) = self.songs.get(self.cur) { self.set.offsets.remove(&s.key); } }
            Act::Folder => win::open_folder(&self.root.join("Song")), Act::Seek(_) | Act::Volume(_) | Act::Nothing => {}
        }
        if matches!(a, Act::Fps(_) | Act::Game | Act::Strobe | Act::Tray | Act::Hotkeys | Act::Ahead(_) | Act::Offset(_) | Act::OffsetReset | Act::Repeat | Act::Shuffle | Act::List) { self.save(); }
    }

    // ---------- drawing ----------
    fn s(&self) -> f32 { self.dpi * (self.h / self.dpi / 860.0).clamp(0.82, 1.3).min((self.w / self.dpi / 1180.0).max(0.7)) }
    fn list_rect(&self) -> Rect { let s = self.s(); Rect::new(0.0, 122.0 * s, 340.0 * s, (self.h - (122.0 + 96.0 + 34.0) * s).max(60.0)) }
    fn hot(&mut self, r: Rect, a: Act) -> bool { self.hot.push((r, a)); r.has(self.mouse) && self.drag.is_none() }
    fn an(&mut self, id: u32, on: bool, dt: f32) -> f32 { let v = self.anim.entry(id).or_insert(0.0); if toward(v, on as u8 as f32, dt, 16.0) { self.moving = true } *v }
    pub fn busy(&self) -> bool { (self.playing && !self.songs.is_empty()) || self.moving || self.wipe < 1.0 || now() < self.awake }

    pub fn frame(&mut self) {
        let t0 = now(); let dt = ((t0 - self.last) as f32).clamp(0.0, 0.1); self.last = t0; self.frames += 1; self.render(dt);
    }
    pub fn render(&mut self, dt: f32) {
        let (w, h, s) = (self.w, self.h, self.s()); let t0 = now(); let frozen = self.game;
        self.moving = false; self.hot.clear(); self.stage.clear(); self.ui.clear(); self.atlas.begin();
        // clocks
        let run = self.playing && !frozen; let mut m = toward(&mut self.flow, run as u8 as f32, dt, 5.0); m |= toward(&mut self.gray, if run || self.songs.is_empty() { 0.0 } else { 0.9 }, dt, 6.0); self.amb += dt * self.flow;
        if self.wipe < 1.0 { if self.wipe < 0.5 { self.wipe = (self.wipe + dt / 0.7).min(0.5) } if self.wipe >= 0.5 && (self.pic.is_none() && self.view == self.cur) { self.wipe = (self.wipe + dt / 0.7).min(1.0) } }
        if self.wipe >= 0.5 { if let Some(im) = self.pic.take() { self.build(Some(im)); } }
        // layout
        let alive = t0 - self.seen < 2.4 && self.mouse.0 >= 0.0 || self.gear || (self.full && self.mouse.1 > h - 96.0 * s); let (list, bar) = if self.full { (alive && self.mouse.0 >= 0.0 && self.mouse.0 < if self.side > 0.3 { 370.0 } else { 40.0 } * s, alive) } else { (self.set.list, true) };
        m |= toward(&mut self.side, list as u8 as f32, dt, 11.0); m |= toward(&mut self.bar, bar as u8 as f32, dt, 11.0); m |= toward(&mut self.panel, self.gear as u8 as f32, dt, if self.gear { 16.0 } else { 26.0 });
        let (l0, l1) = if self.full { (0.0, 0.0) } else { (self.side, self.bar) }; m |= toward(&mut self.lay.0, l0, dt, 14.0); m |= toward(&mut self.lay.1, l1, dt, 14.0);
        win::cursor(!(self.full && !alive));
        let left = 340.0 * s * self.lay.0; let st = Rect::new(left, 0.0, w - left, h - 96.0 * s * self.lay.1);
        let to = if self.mouse.0 < 0.0 { (0.0, 0.0) } else { ((self.mouse.0 - st.cx()) / st.w * 2.0, (self.mouse.1 - st.cy()) / st.h * 2.0) }; m |= toward(&mut self.par.0, to.0.clamp(-1.0, 1.0), dt, 5.0); m |= toward(&mut self.par.1, to.1.clamp(-1.0, 1.0), dt, 5.0);
        self.moving |= m;
        // stage
        let off = self.songs.get(self.cur).and_then(|x| self.set.offsets.get(&x.key)).copied().unwrap_or(0.0); let pos = self.pos(); let mut post = Post::default(); let mut pl = pal("black");
        if let Some(sh) = &self.show { pl = sh.pal; post = sh.draw(&mut self.atlas, &mut self.stage, self.track.as_ref(), st, (w, h), pos, pos - off, self.amb, (t0 - self.age0) as f32, self.par, 2.0, self.set.strobe && run); } else { self.stage.rect(Rect::new(0.0, 0.0, w, h), BLACK); }
        post.desat = [0.0, 0.0, 0.0, self.gray];
        if self.wipe < 1.0 { wipe(&mut self.stage, (w, h), self.wipe); }
        // interface
        if self.songs.is_empty() { let c = (st.cx(), st.cy()); self.atlas.text_center(&mut self.ui, F::Fira, 54.0 * s, c.0, c.1 - 10.0 * s, WHITE, "ЗДЕСЬ ПОКА ТИХО"); self.atlas.text_center(&mut self.ui, F::Ui, 17.0 * s, c.0, c.1 + 30.0 * s, GRAY, "Перетащи сюда mp3 или положи их в папку Song"); }
        if frozen { self.ui.rect(Rect::new(0.0, 0.0, w, h), [0.0, 0.0, 0.0, 0.6]); let c = (st.cx(), st.cy()); self.ui.slab(Rect::new(c.0 - 250.0 * s, c.1 - 52.0 * s, 500.0 * s, 74.0 * s), 0.24, RED); self.atlas.text_center(&mut self.ui, F::Fira, 40.0 * s, c.0, c.1 - 1.0 * s, WHITE, "ИДЁТ ИГРА"); self.atlas.text_center(&mut self.ui, F::Ui, 16.0 * s, c.0, c.1 + 52.0 * s, WHITE, "Картинка на паузе, чтобы не трогать FPS. Музыка играет."); }
        self.window_buttons(s, dt, &pl);
        if self.panel > 0.01 { let n = self.hot.len(); self.settings(s, dt, off); if !self.gear { self.hot.truncate(n); } } // a leaving panel takes no clicks
        if self.side > 0.003 { self.sidebar(s, dt, pos); }
        if self.bar > 0.003 { self.bottom(s, dt, pos); }
        let a = (t0 - self.toast.1) as f32; if a < 1.7 && !self.toast.0.is_empty() {
            let e = out3(a / 0.18) * (1.0 - out3((a - 1.45) / 0.25)); let px = 17.0 * s; let tw = self.atlas.width(F::UiBold, px, &self.toast.0); let (x, y) = (st.cx() - tw / 2.0, h - 96.0 * s * self.bar - 62.0 * s + (1.0 - e) * 30.0 * s); let t = self.toast.0.clone();
            self.ui.slab(Rect::new(x - 22.0 * s, y, tw + 44.0 * s, 38.0 * s), 0.24, fade(BLACK, e)); self.ui.slab(Rect::new(x - 34.0 * s, y, 6.0 * s, 38.0 * s), 0.24, fade(RED, e)); self.atlas.text(&mut self.ui, F::UiBold, px, x, y + 25.0 * s, fade(WHITE, e), &t);
        }
        win::hit_info(self.hot.iter().map(|h| h.0).collect(), Rect::new(0.0, 0.0, w, 40.0 * s), self.full);
        if let Some(g) = &mut self.gfx { g.frame(&mut self.atlas, &self.stage, &self.ui, post, self.amb); }
    }

    fn window_buttons(&mut self, s: f32, dt: f32, p: &Pal) {
        if self.full && self.bar < 0.02 { return; } let a = if self.full { self.bar } else { 1.0 };
        let (bw, bh) = (48.0 * s, 36.0 * s);
        self.ui.slab(Rect::new(self.w - bw * 3.0 - 8.0 * s, -6.0 * s, bw * 3.0 + 40.0 * s, bh + 6.0 * s), 0.24, fade(rgb(0x0b0b0c), a)); // always readable, whatever is behind
        for (k, (ic, act)) in [(13, Act::Close), (if self.full || win::zoomed(self.hwnd) { 14 } else { 12 }, Act::Max), (11, Act::Min)].into_iter().enumerate() {
            let r = Rect::new(self.w - bw * (k + 1) as f32, 0.0, bw, bh); let hv = self.hot(r, act); let e = self.an(9000 + k as u32, hv, dt);
            if e > 0.01 { let c = if p.bg[0] > 0.5 && !p.light && self.panel < 0.5 { BLACK } else { RED }; self.ui.slab(Rect::new(r.x + if k == 0 { 0.0 } else { 4.0 * s }, r.y - 4.0 * s, r.w + if k == 0 { 20.0 * s } else { -4.0 * s }, (r.h + 4.0 * s) * e), 0.24, fade(c, a)); }
            self.ui.icon(ic, r.cx(), r.cy(), 13.0 * s, fade(WHITE, a));
        }
    }

    fn sidebar(&mut self, s: f32, dt: f32, pos: f32) {
        let (w, h) = (340.0 * s, self.h); let off = (self.side - 1.0) * (w + 70.0 * s); let edge = |y: f32| off + w + K * (h * 0.5 - y); let m = self.mouse;
        self.ui.shadow(Rect::new(off - 100.0, -40.0, w + 122.0 * s, h + 80.0), 40.0 * s, [0.0, 0.0, 0.0, 0.35]);
        self.ui.slab(Rect::new(off - 600.0, -20.0, w + 600.0, h + 40.0), K, BLACK); self.ui.slab(Rect::new(off + w, -20.0, 6.0 * s, h + 40.0), K, RED); self.ui.slab(Rect::new(off + w + 11.0 * s, -20.0, 1.6 * s, h + 40.0), K, RED);
        self.hot.push((Rect::new(off, 0.0, w, h), Act::Nothing));
        if self.hot.last().is_some() { let i = self.hot.len() - 1; self.hot[i].0.y = 44.0 * s; } // the strip above still drags the window
        self.atlas.put(&mut self.ui, F::Dela, 430.0 * s, 'X', off - 70.0 * s, h - 40.0 * s, rgb(0x121214), Default::default());
        // logo
        let lw = self.atlas.text(&mut self.ui, F::Unbounded, 33.0 * s, off + 24.0 * s, 58.0 * s, WHITE, "XYRON"); let kick = self.track.as_ref().map_or(0.0, |t| if self.playing { t.kick(pos) } else { 0.0 });
        let lr = Rect::new(off + 34.0 * s + lw, 33.0 * s - kick * 3.0 * s, 78.0 * s, 25.0 * s + kick * 6.0 * s); self.ui.slab(lr, 0.24, RED); self.atlas.text_center(&mut self.ui, F::UiBold, 15.0 * s, lr.cx(), 51.0 * s, WHITE, "MUSIC");
        self.atlas.text(&mut self.ui, F::UiBold, 12.5 * s, off + 25.0 * s, 100.0 * s, GRAY, "ТРЕКИ"); self.ui.slab(Rect::new(off + 78.0 * s, 95.0 * s, edge(95.0 * s) - off - 156.0 * s, 1.5 * s), 0.0, rgb(0x2a2a2d));
        let n = self.songs.len(); self.atlas.text_right(&mut self.ui, F::Condensed, 20.0 * s, edge(100.0 * s) - 20.0 * s, 101.0 * s, RED, &format!("{n:02}"));
        // list
        let l = self.list_rect(); let rh = 60.0 * s; let max = (n as f32 * rh - l.h).max(0.0); self.scroll_to = self.scroll_to.clamp(0.0, max); let to = self.scroll_to; if toward(&mut self.scroll, to, dt, 14.0) { if (self.scroll - to).abs() > 0.3 { self.moving = true } else { self.scroll = to } }
        self.ui.clip(Some(Rect::new(0.0, l.y, edge(l.y).max(1.0), l.h)));
        let first = (self.scroll / rh) as usize;
        for i in first..n.min(first + (l.h / rh) as usize + 2) {
            let y = l.y + i as f32 * rh - self.scroll; let e = edge(y + rh * 0.5); let top = y.max(l.y); let hr = Rect::new(off, top, e - off, (y + rh).min(l.y + l.h) - top); let hv = hr.h > 0.0 && self.hot(hr, Act::Play(i)) && l.has(m); let act = i == self.cur;
            let (hv, av) = (self.an(100 + i as u32, hv, dt), self.an(5000 + i as u32, act, dt)); let x = off + 7.0 * s * hv * (1.0 - av);
            if hv > 0.01 && av < 0.99 { self.ui.slab(Rect::new(off - 30.0 * s, y + 3.0 * s, (e - off + 30.0 * s) * hv, rh - 6.0 * s), K, DARK); }
            if av > 0.01 { self.ui.slab(Rect::new(off - 30.0 * s, y + 3.0 * s, (e - off + 32.0 * s) * av, rh - 6.0 * s), K, RED); }
            if act {
                let t = self.track.as_ref(); let on = self.playing && !self.game; let v = [t.map_or(0.3, |t| t.low(pos)), t.map_or(0.5, |t| t.full(pos)), t.map_or(0.2, |t| t.high(pos))];
                for (k, v) in v.iter().enumerate() { let bh = if on { 4.0 + 18.0 * v } else { 4.0 } * s; self.ui.slab(Rect::new(off + (15.0 + 7.0 * k as f32) * s, y + rh * 0.5 + 10.0 * s - bh, 4.0 * s, bh), 0.2, WHITE); }
            } else { self.atlas.text_center(&mut self.ui, F::Condensed, 18.0 * s, x + 24.0 * s, y + rh * 0.5 + 7.0 * s, mix(rgb(0x57575c), WHITE, hv), &format!("{:02}", i + 1)); }
            let song = &self.songs[i]; let tr = Rect::new(x + 48.0 * s, y + 8.0 * s, 46.0 * s, rh - 16.0 * s);
            if let Some(&k) = self.thumbs.get(&song.look.character) { let (u, v) = ((k % 8) as f32 / 8.0, (k / 8) as f32 / 8.0); self.ui.thumb(tr, 0.16, [u, v, u + 0.125, v + 0.125], 1.0 - hv.max(av), if act { WHITE } else { mix(rgb(0xb9b9bc), WHITE, hv) }, 1.0); } else { self.ui.slab(tr, 0.16, rgb(0x2a2a2d)); }
            let (tx, tw) = (x + 108.0 * s, e - x - 108.0 * s - 60.0 * s);
            let sub = if song.artist.is_empty() { "—" } else { &song.artist };
            self.atlas.text_fit(&mut self.ui, F::UiBold, 15.5 * s, tx, y + 27.0 * s, tw, WHITE, &song.title); self.atlas.text_fit(&mut self.ui, F::Ui, 13.0 * s, tx, y + 45.0 * s, tw, mix(GRAY, WHITE, av * 0.85), sub);
            self.atlas.text_right(&mut self.ui, F::Ui, 13.0 * s, e - 16.0 * s, y + rh * 0.5 + 5.0 * s, mix(rgb(0x6f6f74), WHITE, av.max(hv)), &tm(song.dur));
        }
        self.ui.clip(None);
        if max > 0.0 { let hh = l.h * l.h / (n as f32 * rh); let y = l.y + (l.h - hh) * self.scroll / max; let x = edge(y + hh * 0.5); self.ui.slab(Rect::new(x + 1.5 * s, y, 3.0 * s, hh), K, WHITE); }
        let f = h - 96.0 * s - 13.0 * s; self.atlas.text(&mut self.ui, F::Ui, 12.5 * s, off + 25.0 * s, f, rgb(0x77777c), &format!("{} мин музыки · тащи сюда новые", (self.durs / 60.0).round()));
    }

    fn button(&mut self, s: f32, dt: f32, ic: u32, x: f32, y: f32, z: f32, on: bool, a: Act) {
        let r = Rect::new(x - 19.0 * s, y - 22.0 * s, 38.0 * s, 44.0 * s); let hv = self.hot(r, a); let e = self.an(7000 + ic * 10 + matches!(a, Act::Full | Act::List) as u32, hv, dt);
        if e > 0.01 { self.ui.slab(Rect::new(r.x, r.y + r.h * (1.0 - e), r.w, r.h * e), 0.24, rgb(0x232326)); }
        self.ui.icon(ic, x, y, z * s, if on { RED } else { mix(rgb(0xb4b4b8), WHITE, e) });
        if on { self.ui.slab(Rect::new(x - 7.0 * s, y + 15.0 * s, 14.0 * s, 2.5 * s), 0.24, RED); }
    }

    fn bottom(&mut self, s: f32, dt: f32, pos: f32) {
        let (w, bh) = (self.w, 96.0 * s); let y = self.h - bh * self.bar; let cy = y + bh * 0.5; let dur = self.dur();
        self.hot.push((Rect::new(0.0, y, w, bh), Act::Nothing));
        self.ui.rect(Rect::new(0.0, y, w, bh + 2.0), BLACK); self.ui.rect(Rect::new(0.0, y, w, 2.0 * s), rgb(0x242427));
        let has = self.cur < self.songs.len(); let seeking = matches!(self.drag, Some(Act::Seek(_)));
        // transport
        self.button(s, dt, 4, 36.0 * s, cy, 21.0, self.set.shuffle, Act::Shuffle); self.button(s, dt, 3, 86.0 * s, cy, 20.0, false, Act::Prev);
        let pr = Rect::new(120.0 * s, cy - 29.0 * s, 92.0 * s, 58.0 * s); let hv = self.hot(pr, Act::Toggle); let e = self.an(6000, hv, dt); let kick = if self.playing { self.track.as_ref().map_or(0.0, |t| t.kick(pos)) } else { 0.0 };
        self.ui.slab_stroke(pr.grow((4.0 + 5.0 * kick) * s), 0.24, 1.6 * s, fade(RED, 0.35 + 0.5 * kick)); self.ui.slab(pr, 0.24, mix(RED, rgb(0xff2b41), e)); self.ui.icon(if self.playing { 1 } else { 0 }, pr.cx(), pr.cy(), 25.0 * s, WHITE);
        self.button(s, dt, 2, 246.0 * s, cy, 20.0, false, Act::Next); self.button(s, dt, if self.set.repeat == 2 { 6 } else { 5 }, 296.0 * s, cy, 21.0, self.set.repeat > 0, Act::Repeat);
        // right side
        self.button(s, dt, 9, w - 34.0 * s, cy, 19.0, self.full, Act::Full); self.button(s, dt, 10, w - 78.0 * s, cy, 21.0, self.gear, Act::Gear); self.button(s, dt, 15, w - 122.0 * s, cy, 19.0, self.set.list, Act::List);
        let vr = Rect::new(w - 256.0 * s, cy - 20.0 * s, 98.0 * s, 40.0 * s); self.hot(vr.grow(4.0 * s), Act::Volume(vr)); let v = if self.muted { 0.0 } else { self.set.volume };
        for k in 0..14 { let f = k as f32 / 13.0; let hh = (5.0 + 21.0 * f) * s; self.ui.slab(Rect::new(vr.x + f * 93.0 * s, cy + 13.0 * s - hh, 4.2 * s, hh), 0.2, if v > 0.0 && f <= v { if f > 0.8 { RED } else { WHITE } } else { rgb(0x38383c) }); }
        self.button(s, dt, if v <= 0.0 { 8 } else { 7 }, w - 282.0 * s, cy, 21.0, false, Act::Mute);
        // title + waveform
        let (x0, x1) = (352.0 * s, w - 322.0 * s); if x1 - x0 < 120.0 * s || !has { return; }
        let r = Rect::new(x0 + 46.0 * s, cy - 8.0 * s, x1 - x0 - 92.0 * s, 42.0 * s); let hr = Rect::new(r.x, r.y - 6.0 * s, r.w, r.h + 12.0 * s); let hv = self.hot(hr, Act::Seek(r)) || seeking;
        let mx = ((self.mouse.0 - r.x) / r.w).clamp(0.0, 1.0); let p = if seeking { mx } else { (pos / dur).clamp(0.0, 1.0) }; let n = (r.w / (5.0 * s)) as usize; let e = self.an(6001, hv, dt);
        for k in 0..n {
            let f = (k as f32 + 0.5) / n as f32; let v = self.track.as_ref().filter(|t| !t.peaks.is_empty()).map_or(0.12, |t| { let (a, b) = (k * t.peaks.len() / n, ((k + 1) * t.peaks.len() / n).max(k * t.peaks.len() / n + 1)); t.peaks[a..b.min(t.peaks.len())].iter().copied().max().unwrap_or(0) as f32 / 255.0 });
            let near = if f <= p { (1.0 - (p - f) * n as f32 / 5.0).max(0.0) * kick } else { 0.0 }; let hh = (r.h * (0.1 + 0.9 * v * v) * (1.0 + 0.3 * near)).max(3.0 * s);
            let c = if f <= p { RED } else if hv && f <= mx { rgb(0x8f8f94) } else { mix(rgb(0x3d3d42), rgb(0x58585e), e) }; self.ui.slab(Rect::new(r.x + f * r.w - 1.5 * s, r.cy() - hh * 0.5, 3.0 * s, hh), 0.2, c);
        }
        self.ui.slab(Rect::new(r.x + p * r.w - 1.5 * s, r.y - 5.0 * s, 3.0 * s, r.h + 10.0 * s), 0.2, WHITE);
        self.atlas.text_right(&mut self.ui, F::UiBold, 13.5 * s, r.x - 10.0 * s, r.cy() + 5.0 * s, WHITE, &tm(p * dur)); self.atlas.text(&mut self.ui, F::Ui, 13.5 * s, r.x + r.w + 10.0 * s, r.cy() + 5.0 * s, GRAY, &tm(dur));
        let song = &self.songs[self.cur]; let ty = y + 26.0 * s; let tw = self.atlas.width(F::UiBold, 15.0 * s, &song.title).min(r.w * 0.6); self.atlas.text_fit(&mut self.ui, F::UiBold, 15.0 * s, r.x, ty, r.w * 0.6 + 1.0, WHITE, &song.title);
        if !song.artist.is_empty() { self.ui.slab(Rect::new(r.x + tw + 12.0 * s, ty - 11.0 * s, 3.0 * s, 12.0 * s), 0.24, RED); self.atlas.text_fit(&mut self.ui, F::Ui, 14.0 * s, r.x + tw + 24.0 * s, ty, (r.w - tw - 90.0 * s).max(20.0), GRAY, &song.artist); }
        if hv { self.atlas.text_right(&mut self.ui, F::UiBold, 13.5 * s, r.x + r.w, ty, RED, &tm(mx * dur)); }
    }

    fn settings(&mut self, s: f32, dt: f32, off: f32) {
        let pw = 430.0 * s; let x = self.w - pw * self.panel + (1.0 - self.panel) * 40.0 * s; let h = self.h; let bot = h - 96.0 * s * self.bar;
        self.ui.rect(Rect::new(0.0, 0.0, self.w, h), [0.0, 0.0, 0.0, 0.35 * self.panel]);
        self.ui.slab(Rect::new(x, -20.0, pw + 500.0 * s, h + 40.0), K, BLACK); self.ui.slab(Rect::new(x - 7.0 * s, -20.0, 6.0 * s, h + 40.0), K, RED); self.ui.slab(Rect::new(x - 13.0 * s, -20.0, 1.6 * s, h + 40.0), K, RED);
        self.hot.push((Rect::new(x, 44.0 * s, pw, h), Act::Nothing));
        let (lx, rx) = (x + 38.0 * s, x + pw - 30.0 * s); // everything hangs on the panel and leaves with it
        let mut y = 62.0 * s;
        self.atlas.text(&mut self.ui, F::Fira, 34.0 * s, lx + 8.0 * s, y + 10.0 * s, WHITE, "НАСТРОЙКИ"); y += 42.0 * s; let rh = 63.0 * s;
        let mut row = |me: &mut App, a: &str, b: &str| { me.atlas.text(&mut me.ui, F::UiBold, 15.5 * s, lx, y + 20.0 * s, WHITE, a); me.atlas.text(&mut me.ui, F::Ui, 13.0 * s, lx, y + 39.0 * s, GRAY, b); let c = y + 26.0 * s; me.ui.rect(Rect::new(lx, y + rh - 9.0 * s, rx - lx, 1.0), rgb(0x232326)); y += rh; c };
        let c = row(self, "Плавность картинки", "Кадров в секунду");
        for (k, (n, l)) in [(0, "Макс"), (60, "60"), (30, "30")].into_iter().enumerate() { let r = Rect::new(rx - (k + 1) as f32 * 56.0 * s, c - 15.0 * s, 52.0 * s, 30.0 * s); let hv = self.hot(r, Act::Fps(n)); let on = self.an(8000 + k as u32, self.set.fps == n, dt); self.ui.slab(r, 0.24, mix(if hv { rgb(0x333338) } else { rgb(0x1f1f22) }, RED, on)); self.atlas.text_center(&mut self.ui, F::UiBold, 14.0 * s, r.cx(), c + 5.0 * s, WHITE, l); }
        for (k, (a, b, on, act)) in [("Эффекты во время игры", "Выключено: в играх видеокарта не занята совсем", self.set.draw_in_game, Act::Game), ("Вспышки и тряска", "Резкие удары на битах", self.set.strobe, Act::Strobe), ("Крестик прячет в трей", "Музыка играет дальше", self.set.tray, Act::Tray), ("Клавиши поверх игр", if win::PAUSE_P.load(Relaxed) { "Ctrl+Alt + P (пауза) и стрелки" } else { "Ctrl+Alt + пробел и стрелки" }, self.set.hotkeys, Act::Hotkeys)].into_iter().enumerate() {
            let c = row(self, a, b); let r = Rect::new(rx - 58.0 * s, c - 14.0 * s, 54.0 * s, 28.0 * s); self.hot(r.grow(6.0 * s), act); let e = self.an(8100 + k as u32, on, dt); self.ui.slab(r, 0.24, mix(rgb(0x2b2b2f), RED, e)); self.ui.slab(Rect::new(r.x + (3.0 + 26.0 * e) * s, r.y + 3.0 * s, 22.0 * s, 22.0 * s), 0.24, WHITE);
        }
        let c = row(self, "Текст заранее", "Секунд до голоса");
        for (k, (v, l)) in [(2.0, "2"), (1.0, "1"), (0.5, "0,5"), (0.0, "Нет")].into_iter().enumerate() { let r = Rect::new(rx - (k + 1) as f32 * 48.0 * s, c - 15.0 * s, 44.0 * s, 30.0 * s); let hv = self.hot(r, Act::Ahead(v)); let on = self.an(8200 + k as u32, (self.set.ahead - v).abs() < 0.01, dt); self.ui.slab(r, 0.24, mix(if hv { rgb(0x333338) } else { rgb(0x1f1f22) }, RED, on)); self.atlas.text_center(&mut self.ui, F::UiBold, 14.0 * s, r.cx(), c + 5.0 * s, WHITE, l); }
        let c = row(self, "Сдвиг текста песни", "Клавиши [ и ] · запоминается для трека"); let mut bx = rx;
        for (l, act, bw) in [("+", Act::Offset(0.05), 32.0), ("", Act::OffsetReset, 66.0), ("–", Act::Offset(-0.05), 32.0)] { bx -= (bw + 4.0) * s; let r = Rect::new(bx, c - 15.0 * s, bw * s, 30.0 * s); let hv = self.hot(r, act); self.ui.slab(r, 0.24, if hv { RED } else { rgb(0x1f1f22) }); let t = if l.is_empty() { format!("{off:+.2} с") } else { l.into() }; self.atlas.text_center(&mut self.ui, F::UiBold, 14.0 * s, r.cx(), c + 5.0 * s, WHITE, &t); }
        let c = row(self, "Папка с песнями", "Новые mp3 появятся сами"); let r = Rect::new(rx - 104.0 * s, c - 15.0 * s, 100.0 * s, 30.0 * s); let hv = self.hot(r, Act::Folder); self.ui.slab(r, 0.24, if hv { rgb(0xff2b41) } else { RED }); self.atlas.text_center(&mut self.ui, F::UiBold, 14.0 * s, r.cx(), c + 5.0 * s, WHITE, "Открыть");
        let mut yy = y + 14.0 * s; for (a, b) in [("Пробел", "пауза"), ("Влево, вправо", "перемотка, с Ctrl — треки"), ("Вверх, вниз", "громкость"), ("F", "на весь экран"), ("Tab", "спрятать список")] { if yy + 6.0 * s > bot { break; } self.atlas.text(&mut self.ui, F::UiBold, 13.0 * s, lx, yy, RED, a); self.atlas.text(&mut self.ui, F::Ui, 13.0 * s, lx + 106.0 * s, yy, GRAY, b); yy += 20.0 * s; }
    }
}

fn cache(root: &Path, key: &str, p: &Path) -> PathBuf { root.join("cache").join(format!("{:08x}{:x}.bin", hash(key), std::fs::metadata(p).map_or(0, |m| m.len()))) }

/// 8×8 grid of 128 px faces. A missing thumbnail is cut from the top of the big picture.
fn thumbs(root: &Path, names: &[String]) -> Image {
    let mut o = Image { w: 1024, h: 1024, px: vec![0; 1024 * 1024 * 4] }; let d = root.join("data/characters");
    for (k, n) in names.iter().enumerate().take(64) {
        let tp = d.join("thumb").join(format!("{n}.png"));
        let im = Image::load(&tp).filter(|i| i.w == 128 && i.h == 128).or_else(|| { let b = Image::load(&d.join(format!("{n}.png")))?; let z = (b.w as f32 * 0.6).min(b.h as f32); let mut t = Image { w: 128, h: 128, px: vec![0; 128 * 128 * 4] }; let q = z / 128.0; let x0 = (b.w as f32 - z) * 0.5;
            for y in 0..128 { for x in 0..128 { let (sx, sy) = ((x0 + x as f32 * q) as u32, (y as f32 * q) as u32); let m = (q as u32).max(1); let mut a = [0u32; 4]; let mut c = 0; for j in 0..m { for i in 0..m { let p = (((sy + j).min(b.h - 1) * b.w + (sx + i).min(b.w - 1)) * 4) as usize; for e in 0..4 { a[e] += b.px[p + e] as u32; } c += 1; } } for e in 0..4 { t.px[(y * 128 + x) * 4 + e] = (a[e] / c) as u8; } } }
            let _ = std::fs::create_dir_all(d.join("thumb")); t.save(&tp); Some(t) });
        if let Some(im) = im { let (cx, cy) = (k % 8 * 128, k / 8 * 128); for y in 0..128 { let s = ((cy + y) * 1024 + cx) * 4; o.px[s..s + 512].copy_from_slice(&im.px[y * 512..y * 512 + 512]); } }
    }
    o
}
