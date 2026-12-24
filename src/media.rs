//! System media controls: the volume flyout, media keys, headsets.
use crate::win;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::*;
use windows::Storage::{StorageFile, Streams::RandomAccessStreamReference};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::{Com::*, WinRT::ISystemMediaTransportControlsInterop};

enum Msg { Song(String, String, PathBuf), Playing(bool) }
pub struct Media { tx: Sender<Msg> }

impl Media {
    pub fn new(hwnd: HWND) -> Result<Media> {
        let i: ISystemMediaTransportControlsInterop = factory::<SystemMediaTransportControls, _>()?; let c: SystemMediaTransportControls = unsafe { i.GetForWindow(hwnd)? };
        c.SetIsEnabled(true)?; c.SetIsPlayEnabled(true)?; c.SetIsPauseEnabled(true)?; c.SetIsNextEnabled(true)?; c.SetIsPreviousEnabled(true)?;
        let raw = hwnd.0 as isize;
        c.ButtonPressed(&TypedEventHandler::new(move |_, a: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| { if let Some(a) = a.as_ref() { win::post(raw, win::WM_MEDIA, a.Button()?.0 as usize); } Ok(()) }))?;
        // the first call into the system can take a while, so it never happens on the drawing thread
        let (tx, rx) = channel::<Msg>();
        std::thread::spawn(move || { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } for m in rx { let _ = apply(&c, m); } });
        Ok(Media { tx })
    }
    pub fn song(&self, title: &str, artist: &str, pic: &Path) { let _ = self.tx.send(Msg::Song(title.into(), artist.into(), pic.into())); }
    pub fn playing(&self, on: bool) { let _ = self.tx.send(Msg::Playing(on)); }
}

fn apply(c: &SystemMediaTransportControls, m: Msg) -> Result<()> {
    match m {
        Msg::Playing(on) => c.SetPlaybackStatus(if on { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused }),
        Msg::Song(t, a, p) => {
            let d = c.DisplayUpdater()?; d.ClearAll()?; d.SetType(MediaPlaybackType::Music)?; let mp = d.MusicProperties()?; mp.SetTitle(&HSTRING::from(t))?; mp.SetArtist(&HSTRING::from(a))?;
            if let Ok(f) = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.to_string_lossy().replace('/', "\\"))).and_then(|o| o.join()) { d.SetThumbnail(&RandomAccessStreamReference::CreateFromFile(&f)?)?; }
            d.Update()
        }
    }
}
