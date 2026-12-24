//! Playback thread: symphonia -> 1 s WASAPI shared buffer. Wakes ~4 times a second, so a game never notices it.
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::{audio::SampleBuffer, codecs::*, formats::*, io::MediaSourceStream, meta::MetadataOptions, probe::Hint, units::Time};
use windows::core::{Interface, PWSTR};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;

pub struct Decoder { fmt: Box<dyn FormatReader>, dec: Box<dyn symphonia::core::codecs::Decoder>, id: u32, pub rate: u32, pub dur: f64, buf: Vec<f32>, skip: usize }
impl Decoder {
    pub fn open(p: &Path) -> Option<Decoder> {
        let data = std::fs::read(p).ok()?; // the whole file stays in RAM: no disk access while playing
        let mut h = Hint::new();
        if let Some(e) = p.extension().and_then(|e| e.to_str()) { h.with_extension(e); }
        let mss = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
        let fmt = symphonia::default::get_probe().format(&h, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default()).ok()?.format;
        let t = fmt.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL)?;
        let (id, cp) = (t.id, t.codec_params.clone());
        let dec = symphonia::default::get_codecs().make(&cp, &DecoderOptions::default()).ok()?;
        let rate = cp.sample_rate?;
        let dur = cp.n_frames.map_or(0.0, |n| n as f64 / rate as f64);
        Some(Decoder { fmt, dec, id, rate, dur, buf: vec![], skip: 0 })
    }
    /// Next block of interleaved stereo samples, or None at the end.
    pub fn next(&mut self) -> Option<&[f32]> {
        loop {
            let p = self.fmt.next_packet().ok()?;
            if p.track_id() != self.id { continue; }
            let a = match self.dec.decode(&p) { Ok(a) => a, Err(symphonia::core::errors::Error::DecodeError(_)) => continue, Err(_) => return None };
            let (ch, n) = (a.spec().channels.count(), a.frames());
            if n == 0 || ch == 0 { continue; }
            let mut s = SampleBuffer::<f32>::new(a.capacity() as u64, *a.spec());
            s.copy_interleaved_ref(a);
            let s = s.samples();
            self.buf.clear();
            if ch == 1 { self.buf.extend(s.iter().flat_map(|&x| [x, x])) } else { self.buf.extend(s.chunks_exact(ch).flat_map(|c| [c[0], c[1]])) }
            let k = self.skip.min(n); self.skip -= k;
            if k == n { continue; }
            return Some(&self.buf[k * 2..]);
        }
    }
    pub fn seek(&mut self, t: f64) -> bool {
        let t = t.max(0.0);
        match self.fmt.seek(SeekMode::Accurate, SeekTo::Time { time: Time::from(t), track_id: Some(self.id) }) {
            Ok(s) => { self.skip = s.required_ts.saturating_sub(s.actual_ts) as usize; self.dec.reset(); true }
            Err(_) => false,
        }
    }
}

pub enum Cmd { Load { path: PathBuf, at: f64, play: bool, gain: f32, gen: u32 }, Play, Pause, Seek(f64), Volume(f32), Quit }

#[derive(Clone, Copy, Default)]
struct Anchor { t: f64, qpc: i64, run: bool, dur: f64 }

pub struct Player { tx: Sender<Cmd>, anchor: Arc<Mutex<Anchor>>, pub ended: Arc<AtomicU32>, freq: f64, th: Option<std::thread::JoinHandle<()>> }

pub fn qpc() -> i64 { let mut q = 0; unsafe { let _ = QueryPerformanceCounter(&mut q); } q }
fn qpf() -> f64 { let mut q = 0; unsafe { let _ = QueryPerformanceFrequency(&mut q); } q as f64 }

impl Player {
    /// `on_end` is called from the audio thread when a track has been played to the end.
    pub fn new(on_end: impl Fn() + Send + 'static) -> Player {
        let (tx, rx) = channel(); let anchor = Arc::new(Mutex::new(Anchor::default())); let ended = Arc::new(AtomicU32::new(0));
        let (a, e) = (anchor.clone(), ended.clone());
        let th = std::thread::Builder::new().name("audio".into()).spawn(move || run(rx, a, e, on_end)).unwrap();
        Player { tx, anchor, ended, freq: qpf(), th: Some(th) }
    }
    pub fn send(&self, c: Cmd) { let _ = self.tx.send(c); }
    /// What is being heard right now, in seconds.
    pub fn pos(&self) -> f64 {
        let a = *self.anchor.lock().unwrap();
        let t = if a.run { a.t + (qpc() - a.qpc) as f64 / self.freq } else { a.t };
        if a.dur > 0.0 { t.clamp(0.0, a.dur) } else { t.max(0.0) }
    }
    /// Make the UI jump immediately, before the audio thread has handled the command.
    pub fn hint(&self, t: f64) { let mut a = self.anchor.lock().unwrap(); a.t = t; a.qpc = qpc(); }
}
impl Drop for Player { fn drop(&mut self) { let _ = self.tx.send(Cmd::Quit); if let Some(t) = self.th.take() { let _ = t.join(); } } }

struct Out { client: IAudioClient, render: IAudioRenderClient, clock: IAudioClock, vol: ISimpleAudioVolume, frames: u32, cf: f64, dev: String }
impl Out {
    unsafe fn dev_id(d: &IMMDevice) -> String { d.GetId().map(|p: PWSTR| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s }).unwrap_or_default() }
    unsafe fn default_id(en: &IMMDeviceEnumerator) -> Option<String> { en.GetDefaultAudioEndpoint(eRender, eConsole).ok().map(|d| Self::dev_id(&d)) }
    unsafe fn open(en: &IMMDeviceEnumerator, rate: u32, vol: f32) -> windows::core::Result<Out> {
        let d = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let f = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX { wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16, nChannels: 2, nSamplesPerSec: rate, nAvgBytesPerSec: rate * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 22 },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 }, dwChannelMask: 3, SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 10_000_000, 0, &f as *const _ as *const WAVEFORMATEX, None)?;
        let vo: ISimpleAudioVolume = client.GetService()?; let _ = vo.SetMasterVolume(vol, std::ptr::null());
        let clock: IAudioClock = client.GetService()?;
        Ok(Out { render: client.GetService()?, vol: vo, frames: client.GetBufferSize()?, cf: clock.GetFrequency()? as f64, clock, client, dev: Self::dev_id(&d) })
    }
}

fn run(rx: Receiver<Cmd>, anchor: Arc<Mutex<Anchor>>, ended: Arc<AtomicU32>, on_end: impl Fn()) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL); // ~0.3 ms of work per wake-up
        let en: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) { Ok(e) => e, Err(_) => return };
        let freq = qpf();
        let (mut out, mut dec): (Option<Out>, Option<Decoder>) = (None, None);
        let (mut left, mut lp): (Vec<f32>, usize) = (vec![], 0);
        let (mut base, mut playing, mut eof, mut vol, mut gain, mut gen, mut ramp) = (0f64, false, false, 1f32, 1f32, 0u32, 0usize);
        let mut chk = Instant::now();

        macro_rules! fill { () => { if let (Some(o), Some(d)) = (&out, &mut dec) {
            let mut n = o.frames - o.client.GetCurrentPadding().unwrap_or(o.frames);
            while n > 0 && !eof {
                if lp >= left.len() { match d.next() { Some(s) => { left.clear(); left.extend_from_slice(s); lp = 0; } None => { eof = true; break; } } }
                let k = n.min(((left.len() - lp) / 2) as u32);
                let Ok(p) = o.render.GetBuffer(k) else { break };
                let dst = std::slice::from_raw_parts_mut(p as *mut f32, k as usize * 2);
                for (f, s) in dst.chunks_exact_mut(2).zip(left[lp..].chunks_exact(2)) {
                    let g = gain * if ramp < 480 { ramp += 1; ramp as f32 / 480.0 } else { 1.0 };
                    f[0] = (s[0] * g).clamp(-1.0, 1.0); f[1] = (s[1] * g).clamp(-1.0, 1.0);
                }
                let _ = o.render.ReleaseBuffer(k, 0); lp += k as usize * 2; n -= k;
            }
        } } }
        // position that is really coming out of the device
        macro_rules! sync { () => {{
            let (mut t, mut q) = (base, qpc());
            if let Some(o) = &out { let (mut p, mut pq) = (0u64, 0u64); if o.clock.GetPosition(&mut p, Some(&mut pq)).is_ok() { t = base + p as f64 / o.cf; if pq > 0 { q = (pq as f64 * freq / 1e7) as i64; } } }
            *anchor.lock().unwrap() = Anchor { t, qpc: q, run: playing, dur: dec.as_ref().map_or(0.0, |d| d.dur) }; t
        }} }
        macro_rules! restart { ($t:expr) => {{ // rebuild the queue from media time $t
            let t: f64 = $t;
            if let Some(o) = &out { let _ = o.client.Stop(); let _ = o.client.Reset(); }
            if let Some(d) = &mut dec { d.seek(t); }
            left.clear(); lp = 0; eof = false; ramp = 0; base = t; fill!();
            if playing { if let Some(o) = &out { let _ = o.client.Start(); } }
            let mut a = anchor.lock().unwrap(); a.t = t; a.qpc = qpc(); a.run = playing; a.dur = dec.as_ref().map_or(0.0, |d| d.dur);
        }} }

        loop {
            let wait = if !playing { Duration::from_secs(3600) } else {
                let pad = out.as_ref().and_then(|o| o.client.GetCurrentPadding().ok()).unwrap_or(0) as f64 / dec.as_ref().map_or(44100, |d| d.rate) as f64;
                Duration::from_secs_f64(if eof { pad.clamp(0.005, 0.25) } else { 0.25 })
            };
            match rx.recv_timeout(wait) {
                Ok(Cmd::Load { path, at, play, gain: g, gen: n }) => {
                    if let Some(o) = &out { let _ = o.client.Stop(); }
                    let rate = dec.as_ref().map(|d| d.rate);
                    dec = Decoder::open(&path); gain = g; gen = n; playing = play && dec.is_some();
                    if let Some(d) = &dec { if out.is_none() || rate != Some(d.rate) { out = None; out = Out::open(&en, d.rate, vol).ok(); } }
                    restart!(at);
                    if dec.is_none() && play { ended.store(gen, SeqCst); on_end(); }
                }
                Ok(Cmd::Play) => if !playing && dec.is_some() {
                    playing = true;
                    if out.is_none() || eof { let t = if eof { 0.0 } else { anchor.lock().unwrap().t }; if out.is_none() { out = Out::open(&en, dec.as_ref().unwrap().rate, vol).ok(); } restart!(t); }
                    else { fill!(); if let Some(o) = &out { let _ = o.client.Start(); } sync!(); }
                },
                Ok(Cmd::Pause) => if playing { if let Some(o) = &out { let _ = o.client.Stop(); } playing = false; sync!(); },
                Ok(Cmd::Seek(t)) => restart!(t),
                Ok(Cmd::Volume(v)) => { vol = v; if let Some(o) = &out { let _ = o.vol.SetMasterVolume(v, std::ptr::null()); } }
                Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => { if let Some(o) = &out { let _ = o.client.Stop(); } return; }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !playing { continue; }
            fill!();
            let t = sync!();
            // headphones unplugged / default device changed -> move there
            let dead = out.as_ref().map_or(true, |o| o.client.GetCurrentPadding().is_err());
            if dead || chk.elapsed().as_secs_f32() > 2.0 {
                chk = Instant::now();
                if dead || Out::default_id(&en).is_some_and(|d| out.as_ref().is_some_and(|o| o.dev != d)) {
                    let t = if dead { anchor.lock().unwrap().t } else { t };
                    if let (Some(d), Ok(o)) = (&dec, Out::open(&en, dec.as_ref().map_or(44100, |d| d.rate), vol)) { let _ = d; if let Some(p) = &out { let _ = p.client.Stop(); } out = Some(o); restart!(t); }
                    else if dead { std::thread::sleep(Duration::from_millis(300)); }
                }
            }
            if eof && !dead && out.as_ref().is_some_and(|o| o.client.GetCurrentPadding().unwrap_or(0) == 0) {
                playing = false; if let Some(o) = &out { let _ = o.client.Stop(); }
                { let mut a = anchor.lock().unwrap(); a.run = false; a.t = a.dur.max(a.t); }
                ended.store(gen, SeqCst); on_end();
            }
        }
    }
}
#[allow(unused)] fn _i<T: Interface>() {}
