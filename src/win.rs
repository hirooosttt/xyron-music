//! The window, tray, hotkeys and everything that keeps games untouched.
use crate::app::{now, App, Ev};
use crate::gfx::Rect;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::System::{Com::*, LibraryLoader::*, Performance::*, ProcessStatus::*, Threading::*};
use windows::Win32::UI::{Accessibility::*, Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*};

pub const WM_ENDED: u32 = WM_APP + 1; pub const WM_LOADED: u32 = WM_APP + 2; const WM_SHOWME: u32 = WM_APP + 3; const WM_STATE: u32 = WM_APP + 77; const WM_TRAY: u32 = WM_APP + 4; pub const WM_MEDIA: u32 = WM_APP + 5;
const CLASS: PCWSTR = w!("XyronMusicWindow");

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static HIT: RefCell<(Vec<Rect>, Rect, bool)> = const { RefCell::new((Vec::new(), Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, false)) };
    static CURSOR: Cell<bool> = const { Cell::new(true) };
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static SAVED: Cell<Option<(WINDOWPLACEMENT, i32)>> = const { Cell::new(None) };
    static TIP: RefCell<String> = const { RefCell::new(String::new()) };
    static TRAY: Cell<bool> = const { Cell::new(false) };
    static LOOP: Cell<Pace> = const { Cell::new(Pace { ready: false, scan: 0.0, shown: true, occluded: false, since: 0.0, game: false, still: false, due: 0.0, folder: 0.0 }) };
    static ALARM: HANDLE = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).unwrap_or_default() };
}
#[derive(Clone, Copy)]
struct Pace { ready: bool, scan: f64, shown: bool, occluded: bool, since: f64, game: bool, still: bool, due: f64, folder: f64 }

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn push(e: Ev) { EVENTS.with_borrow_mut(|q| q.push_back(e)); }
pub fn qpf() -> f64 { let mut f = 0; unsafe { let _ = QueryPerformanceFrequency(&mut f); } f as f64 }
pub fn post(raw: isize, msg: u32, w: usize) { unsafe { let _ = PostMessageW(Some(HWND(raw as _)), msg, WPARAM(w), LPARAM(0)); } }
pub fn title(h: HWND, s: &str) { if !h.is_invalid() { unsafe { let _ = SetWindowTextW(h, PCWSTR(wide(&format!("{s} · Xyron Music")).as_ptr())); } } }
pub fn minimize(h: HWND) { unsafe { let _ = ShowWindow(h, SW_MINIMIZE); } }
pub fn maximize(h: HWND) { unsafe { let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); } }
pub fn zoomed(h: HWND) -> bool { !h.is_invalid() && unsafe { IsZoomed(h).as_bool() } }
pub fn close(h: HWND) { unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
pub fn open_folder(p: &Path) { let _ = std::fs::create_dir_all(p); let p = wide(&p.to_string_lossy()); unsafe { ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), None, None, SW_SHOWNORMAL); } }
pub fn hit_info(r: Vec<Rect>, strip: Rect, full: bool) { HIT.with_borrow_mut(|h| *h = (r, strip, full)); }
pub fn cursor(on: bool) { if CURSOR.replace(on) != on { unsafe { SetCursor(if on { LoadCursorW(None, IDC_ARROW).ok() } else { None }); } } }
pub fn trim() { unsafe { let _ = EmptyWorkingSet(GetCurrentProcess()); } }
pub fn background_thread() { unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN); let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE); } }

/// Tells Windows that both processor and video card belong to the game first.
pub fn polite(game: bool) {
    unsafe {
        let me = GetCurrentProcess(); let _ = SetPriorityClass(me, if game { IDLE_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS });
        if let Ok(g) = GetModuleHandleW(w!("gdi32.dll")) { if let Some(f) = GetProcAddress(g, s!("D3DKMTSetProcessSchedulingPriorityClass")) { let f: extern "system" fn(HANDLE, i32) -> i32 = std::mem::transmute(f); f(me, if game { 0 } else { 1 }); } }
        if game { trim(); }
    }
}

/// Ctrl+Alt+... keys that work in any program. Another program may own Ctrl+Alt+Space, pause moves to P then.
pub fn hotkeys(h: HWND, on: bool) {
    if h.is_invalid() { return; }
    for id in [10, 6, 7, 11, 12] { unsafe { let _ = UnregisterHotKey(Some(h), id); } }
    if !on { return; }
    let reg = |id: i32, k: VIRTUAL_KEY| unsafe { let m = MOD_CONTROL | MOD_ALT; RegisterHotKey(Some(h), id, if id < 11 { m | MOD_NOREPEAT } else { m }, k.0 as u32).is_ok() };
    for (id, k) in [(6, VK_RIGHT), (7, VK_LEFT), (11, VK_UP), (12, VK_DOWN)] { reg(id, k); }
    PAUSE_P.store(!reg(10, VK_SPACE) && reg(10, VIRTUAL_KEY(b'P' as u16)), std::sync::atomic::Ordering::Relaxed);
}
pub static PAUSE_P: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ---------- tray ----------
fn nid(h: HWND) -> NOTIFYICONDATAW {
    let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_TRAY, ..Default::default() };
    n.hIcon = icon(16); let t: Vec<u16> = TIP.with_borrow(|t| t.encode_utf16().take(120).collect()); n.szTip[..t.len()].copy_from_slice(&t); n
}
fn icon(px: i32) -> HICON { unsafe { let i = GetModuleHandleW(None).unwrap_or_default(); LoadImageW(Some(i.into()), PCWSTR(1 as _), IMAGE_ICON, px, px, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default() } }
pub fn tray(h: HWND, on: bool) { if h.is_invalid() || TRAY.replace(on) == on { return; } let n = nid(h); unsafe { let _ = Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &n); } }
pub fn tray_tip(h: HWND, s: &str) { TIP.with_borrow_mut(|t| *t = s.into()); if TRAY.get() { let n = nid(h); unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &n); } } }
fn tray_menu(h: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for (id, s) in [(1, w!("Играть / пауза")), (2, w!("Следующий трек")), (3, w!("Предыдущий трек")), (0, w!("")), (4, w!("Открыть Xyron Music")), (5, w!("Выход"))] { let _ = AppendMenuW(m, if id == 0 { MF_SEPARATOR } else { MF_STRING }, id, s); }
        let _ = SetMenuDefaultItem(m, 4, 0); let mut p = POINT::default(); let _ = GetCursorPos(&mut p); let _ = SetForegroundWindow(h);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None); let _ = DestroyMenu(m);
        match c.0 { 1 => push(Ev::Media(10)), 2 => push(Ev::Media(6)), 3 => push(Ev::Media(7)), 4 => reveal(h), 5 => { let _ = DestroyWindow(h); } _ => {} }
    }
}
fn reveal(h: HWND) { unsafe { if IsIconic(h).as_bool() { let _ = ShowWindow(h, SW_RESTORE); } else { let _ = ShowWindow(h, SW_SHOW); } let _ = SetForegroundWindow(h); } }

// ---------- geometry ----------
fn monitor(h: HWND) -> (MONITORINFO, f32) {
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST); let mut i = MONITORINFOEXW::default(); i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32; let _ = GetMonitorInfoW(m, &mut i as *mut _ as *mut MONITORINFO);
        let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() }; let ok = EnumDisplaySettingsW(PCWSTR(i.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d).as_bool();
        (i.monitorInfo, if ok && d.dmDisplayFrequency > 20 { d.dmDisplayFrequency as f32 } else { 60.0 })
    }
}
pub fn fullscreen(h: HWND, on: bool) {
    if h.is_invalid() { return; }
    unsafe {
        if on {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() }; let _ = GetWindowPlacement(h, &mut p); let st = GetWindowLongW(h, GWL_STYLE); SAVED.set(Some((p, st)));
            let r = monitor(h).0.rcMonitor; SetWindowLongW(h, GWL_STYLE, (st & !(WS_OVERLAPPEDWINDOW.0 as i32) & !(WS_MAXIMIZE.0 as i32)) | WS_POPUP.0 as i32); let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        } else if let Some((p, st)) = SAVED.take() { SetWindowLongW(h, GWL_STYLE, st); let _ = SetWindowPlacement(h, &p); let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED); }
    }
}

/// True when nothing of the window can be seen behind other windows.
fn covered(h: HWND) -> bool {
    unsafe {
        let mut c = 0u32; let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut _ as _, 4); if c != 0 { return true; }
        let mut r = RECT::default(); let _ = GetWindowRect(h, &mut r);
        for y in 0..5 { for x in 0..7 { let p = POINT { x: r.left + (r.right - r.left) * (2 * x + 1) / 14, y: r.top + (r.bottom - r.top) * (2 * y + 1) / 10 }; let w = WindowFromPoint(p); if !w.is_invalid() && GetAncestor(w, GA_ROOT) == h { return false; } } }
        true
    }
}

/// True while something runs full screen in front: a game in exclusive or borderless mode.
fn game() -> bool {
    unsafe {
        let f = GetForegroundWindow(); if f.is_invalid() { return false; } let mut pid = 0; GetWindowThreadProcessId(f, Some(&mut pid)); if pid == GetCurrentProcessId() { return false; }
        if SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) { return true; }
        let mut n = [0u16; 64]; let k = GetClassNameW(f, &mut n); let n = String::from_utf16_lossy(&n[..k as usize]);
        if ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "MultitaskingViewFrame", "TaskSwitcherWnd", "ForegroundStaging", "Windows.UI.Core.CoreWindow", "LockScreen"].contains(&n.as_str()) || GetWindowLongW(f, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 { return false; }
        let (mut r, m) = (RECT::default(), monitor(f).0.rcMonitor); let _ = GetWindowRect(f, &mut r); if r.left > m.left || r.top > m.top || r.right < m.right || r.bottom < m.bottom { return false; }
        // a full-screen video in a browser or player is not a game
        let mut name = String::new(); if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) { let mut b = [0u16; 512]; let mut l = 512; if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut l).is_ok() { name = String::from_utf16_lossy(&b[..l as usize]).to_lowercase(); } let _ = CloseHandle(p); }
        let exe = name.rsplit('\\').next().unwrap_or(""); !["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "brave.exe", "browser.exe", "vivaldi.exe", "vlc.exe", "mpv.exe", "mpc-hc64.exe", "mpc-be64.exe", "potplayermini64.exe", "explorer.exe", "powerpnt.exe"].contains(&exe)
    }
}

// ---------- loop ----------
/// When to start the next frame: every n-th refresh of the monitor. The app keeps the pace itself, because
/// with vertical sync switched off in the video driver nothing else would hold it back.
fn next_frame(due: f64, t: f64, hz: f64, n: u32) -> f64 {
    let mut per = 1.0 / hz.max(30.0); let start = if (t - due).abs() < per { due } else { t };
    let mut i = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    if unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut i) }.is_ok() {
        let (f, mut c) = (qpf(), 0); unsafe { let _ = QueryPerformanceCounter(&mut c); } let (p, v) = (i.qpcRefreshPeriod as f64 / f, now() + (i.qpcVBlank as i64 - c) as f64 / f);
        if (p - per).abs() < per * 0.05 { per = p; let x = start + n as f64 * p - 0.0005; return v + ((x - v) / p).round() * p + 0.0005; }
    }
    start + n as f64 * per
}
/// One pass: events, checks, maybe a frame. Returns how long to sleep and what else to wait for.
fn tick() -> (u32, Option<HANDLE>) {
    APP.with(|c| { let Ok(mut c) = c.try_borrow_mut() else { return (50, None) }; let Some(a) = c.as_mut() else { return (50, None) }; let h = a.hwnd;
        while let Some(e) = EVENTS.with_borrow_mut(|q| q.pop_front()) { a.event(e); }
        tray(h, a.set.tray);
        let (vis, t) = unsafe { (IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool(), now()) }; let mut p = LOOP.get();
        if t >= p.scan {
            let g = game(); if g != p.game || p.scan == 0.0 { p.game = g; p.still = false; polite(g); }
            let o = vis && covered(h); if o != p.occluded { p.occluded = o; p.since = t; if !o { a.wake(0.3); } }
            if vis && !g && !o && t >= p.folder { p.folder = t + 2.0; a.watch(); }
            p.scan = t + if g { 1.5 } else { 0.5 };
        }
        if vis != p.shown { p.shown = vis; p.since = t; if vis { p.occluded = false; p.scan = 0.0; } }
        let g = p.game && !a.set.draw_in_game; if g != a.game { p.still = false; a.set_game(g); }
        let mut wait = (500, None);
        if !vis || p.occluded {
            // nobody sees the picture: no frames at all, then no video memory either
            let keep = if !vis || p.game { 2.0 } else { 20.0 }; if a.gfx.is_some() && t - p.since > keep { a.detach(); }
            p.still = false; wait.0 = if !vis && a.gfx.is_none() { 3000 } else { 500 };
        } else if g && p.still { wait.0 = 1500; }
        else if a.busy() || g {
            if a.gfx.is_none() { let mut r = RECT::default(); unsafe { let _ = GetClientRect(h, &mut r); } a.dpi = unsafe { GetDpiForWindow(h) } as f32 / 96.0; a.hz = monitor(h).1; if !a.attach(r.right.max(1) as u32, r.bottom.max(1) as u32, Some(h)) { LOOP.set(p); return (1000, None); } p.ready = false; }
            let w = a.gfx.as_ref().unwrap().wait;
            if !p.ready { p.ready = unsafe { WaitForSingleObject(w, 0) } == WAIT_OBJECT_0; }
            let left = p.due - now(); let alarm = ALARM.with(|x| *x);
            if p.ready && left > 0.0002 && left < 0.5 && !alarm.is_invalid() { // too early for the next frame
                unsafe { let _ = SetWaitableTimer(alarm, &-((left * 1e7) as i64), 0, None, None, false); } LOOP.set(p); return (100, Some(alarm));
            }
            if p.ready {
                p.ready = false; let q0 = now(); a.frame(); let n = if a.set.fps == 0 { 1 } else { (a.hz / a.set.fps as f32).round().clamp(1.0, 12.0) as u32 }; p.due = next_frame(p.due, q0, a.hz as f64, n);
                if !a.gfx.as_ref().unwrap().present(1) { a.detach(); LOOP.set(p); return (200, None); }
                p.still = g && !a.loading();
            }
            wait = (100, Some(w));
        } else if a.full { wait.0 = 500; }
        LOOP.set(p); wait
    })
}

fn xy(l: LPARAM) -> (f32, f32) { ((l.0 & 0xffff) as i16 as f32, ((l.0 >> 16) & 0xffff) as i16 as f32) }

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_NCCALCSIZE if w.0 != 0 => {
                if IsZoomed(h).as_bool() { let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0]; let m = monitor(h).0.rcWork; *r = m; }
                return LRESULT(0);
            }
            WM_NCACTIVATE => return LRESULT(1), WM_ERASEBKGND => return LRESULT(1),
            WM_NCHITTEST => {
                let (x, y) = xy(l); let mut p = POINT { x: x as i32, y: y as i32 }; let _ = ScreenToClient(h, &mut p); let mut r = RECT::default(); let _ = GetClientRect(h, &mut r);
                return LRESULT(HIT.with_borrow(|(hot, strip, full)| {
                    if *full { return HTCLIENT; }
                    if !IsZoomed(h).as_bool() { let b = (GetDpiForWindow(h) * 7 / 96) as i32; let (le, re, te, be) = (p.x < b, p.x >= r.right - b, p.y < b.min(5), p.y >= r.bottom - b); match (le, re, te, be) { (true, _, true, _) => return HTTOPLEFT, (_, true, true, _) => return HTTOPRIGHT, (true, _, _, true) => return HTBOTTOMLEFT, (_, true, _, true) => return HTBOTTOMRIGHT, (true, ..) => return HTLEFT, (_, true, ..) => return HTRIGHT, (_, _, true, _) => return HTTOP, (_, _, _, true) => return HTBOTTOM, _ => {} } }
                    let q = (p.x as f32, p.y as f32); if strip.has(q) && !hot.iter().any(|a| a.has(q)) { HTCAPTION } else { HTCLIENT }
                }) as isize);
            }
            WM_GETMINMAXINFO => { let i = &mut *(l.0 as *mut MINMAXINFO); let d = GetDpiForWindow(h).max(96) as i32; i.ptMinTrackSize = POINT { x: 960 * d / 96, y: 600 * d / 96 }; return LRESULT(0); }
            WM_SIZE => { if w.0 as u32 != SIZE_MINIMIZED { push(Ev::Size((l.0 & 0xffff) as u32, ((l.0 >> 16) & 0xffff) as u32)); let mut p = LOOP.get(); p.scan = p.scan.min(now()); LOOP.set(p); } tick(); return LRESULT(0); }
            WM_DPICHANGED => { let r = &*(l.0 as *const RECT); let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); metrics(h); return LRESULT(0); }
            WM_DISPLAYCHANGE | WM_EXITSIZEMOVE => { let _ = KillTimer(Some(h), 1); metrics(h); }
            WM_SYSCOMMAND if (w.0 & 0xfff0) as u32 == SC_KEYMENU && l.0 != 0x20 => return LRESULT(0), // Alt alone must not freeze the picture
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => { SetTimer(Some(h), 1, 8, None); }
            WM_EXITMENULOOP => { let _ = KillTimer(Some(h), 1); }
            WM_TIMER => { tick(); return LRESULT(0); }
            WM_PAINT => { let _ = ValidateRect(Some(h), None); push(Ev::Size(0, 0)); APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut() { a.wake(0.1); } }); return LRESULT(0); }
            WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => { SetCursor(if CURSOR.get() { LoadCursorW(None, IDC_ARROW).ok() } else { None }); return LRESULT(1); }
            WM_MOUSEMOVE => { if !TRACK.replace(true) { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); } let p = xy(l); EVENTS.with_borrow_mut(|q| if let Some(Ev::Move(x, y)) = q.back_mut() { (*x, *y) = p } else { q.push_back(Ev::Move(p.0, p.1)) }); return LRESULT(0); }
            WM_MOUSELEAVE => { TRACK.set(false); push(Ev::Leave); return LRESULT(0); }
            WM_LBUTTONDOWN => { SetCapture(h); let p = xy(l); push(Ev::Down(p.0, p.1)); return LRESULT(0); }
            WM_LBUTTONDBLCLK => { SetCapture(h); let p = xy(l); push(Ev::Double(p.0, p.1)); return LRESULT(0); }
            WM_LBUTTONUP => { let _ = ReleaseCapture(); push(Ev::Up); return LRESULT(0); }
            WM_MOUSEWHEEL => { push(Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0)); return LRESULT(0); }
            WM_KEYDOWN => { push(Ev::Key(w.0 as u32, GetKeyState(VK_CONTROL.0 as i32) < 0)); return LRESULT(0); }
            WM_HOTKEY => { push(Ev::Media(w.0 as u32)); return LRESULT(0); }
            WM_MEDIA => { push(Ev::Media(w.0 as u32)); return LRESULT(0); }
            WM_LOADED => { push(Ev::Loaded); return LRESULT(0); }
            WM_ENDED => { push(Ev::Ended); return LRESULT(0); }
            WM_SHOWME => { reveal(h); return LRESULT(0); }
            WM_STATE => return LRESULT(APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| if w.0 == 0 { (a.pos() * 1000.0) as isize } else { a.frames as isize })).unwrap_or(-1))), // for checks: song position in ms, frames drawn
            WM_ACTIVATEAPP => { let mut p = LOOP.get(); p.scan = 0.01; LOOP.set(p); if w.0 != 0 { push(Ev::Foreground); } }
            WM_TRAY => { match (l.0 & 0xffff) as u32 { WM_LBUTTONUP => reveal(h), WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(h), _ => {} } return LRESULT(0); }
            WM_DROPFILES => { let d = HDROP(w.0 as _); let n = DragQueryFileW(d, u32::MAX, None); let v = (0..n).map(|i| { let k = DragQueryFileW(d, i, None) as usize; let mut b = vec![0u16; k + 1]; DragQueryFileW(d, i, Some(&mut b)); PathBuf::from(String::from_utf16_lossy(&b[..k])) }).collect(); DragFinish(d); push(Ev::Drop(v)); return LRESULT(0); }
            WM_CLOSE => { if TRAY.get() { let _ = ShowWindow(h, SW_HIDE); } else { let _ = DestroyWindow(h); } return LRESULT(0); }
            WM_ENDSESSION => { quit(h); return LRESULT(0); }
            WM_DESTROY => { quit(h); PostQuitMessage(0); return LRESULT(0); }
            _ => { if m != 0 && m == RegisterWindowMessageW(w!("TaskbarCreated")) && TRAY.replace(false) { tray(h, true); } }
        }
        DefWindowProcW(h, m, w, l)
    }
}
fn metrics(h: HWND) { APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut() { a.dpi = unsafe { GetDpiForWindow(h) } as f32 / 96.0; a.hz = monitor(h).1; a.wake(0.5); } }); }
fn quit(h: HWND) {
    APP.with(|a| if let Ok(mut a) = a.try_borrow_mut() { if let Some(a) = a.as_mut() {
        if a.full { fullscreen(h, false); a.full = false; }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() }; unsafe { let _ = GetWindowPlacement(h, &mut p); } let r = p.rcNormalPosition; a.set.window = [r.left, r.top, r.right, r.bottom]; a.set.maximized = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0; a.save();
    } });
    tray(h, false);
}
/// Another window came to the front: look for a game right away and once more when it has settled.
unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) { let mut p = LOOP.get(); p.scan = 0.01; LOOP.set(p); }

pub fn run() -> Result<()> {
    unsafe {
        let _m = CreateMutexW(None, false, w!("XyronMusicSingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS { if let Ok(h) = FindWindowW(CLASS, None) { let mut pid = 0; GetWindowThreadProcessId(h, Some(&mut pid)); let _ = AllowSetForegroundWindow(pid); let _ = PostMessageW(Some(h), WM_SHOWME, WPARAM(0), LPARAM(0)); } return Ok(()); }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); let _ = SetCurrentProcessExplicitAppUserModelID(w!("Xyron.Music")); polite(false);
        let i: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(proc), hInstance: i, hIcon: icon(32), hIconSm: icon(16), hCursor: LoadCursorW(None, IDC_ARROW)?, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: CLASS, ..Default::default() });
        let h = CreateWindowExW(WS_EX_ACCEPTFILES, CLASS, w!("Xyron Music"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1280, 800, None, None, Some(i), None)?;
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 1 }); let dark = 1i32; let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        for m in [WM_DROPFILES, WM_COPYDATA, 0x49] { let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None); }
        let mut a = App::new(h, false); a.dpi = GetDpiForWindow(h) as f32 / 96.0; let (mi, hz) = monitor(h); a.hz = hz; hotkeys(h, a.set.hotkeys);
        let v = a.set.window; let saved = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] }; let work = mi.rcWork; let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        let r = if v[2] - v[0] >= 600 && !MonitorFromRect(&saved, MONITOR_DEFAULTTONULL).is_invalid() { saved } else { let (cw, ch) = ((ww as f32 * 0.78) as i32, (wh as f32 * 0.82) as i32); let (x, y) = (work.left + (ww - cw) / 2, work.top + (wh - ch) / 2); RECT { left: x, top: y, right: x + cw, bottom: y + ch } };
        let max = a.set.maximized; APP.with(|c| *c.borrow_mut() = Some(a));
        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE); let _ = ShowWindow(h, if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(front), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        let mut m = MSG::default();
        'run: loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { if m.message == WM_QUIT { break 'run; } let _ = TranslateMessage(&m); DispatchMessageW(&m); }
            let (ms, w) = tick(); let hs = w.map(|h| [h]);
            let r = MsgWaitForMultipleObjectsEx(hs.as_ref().map(|h| &h[..]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if hs.is_some() && r == WAIT_OBJECT_0 { let mut p = LOOP.get(); p.ready = true; LOOP.set(p); }
        }
        let _ = UnhookWinEvent(hook); hotkeys(h, false); APP.with(|c| c.borrow_mut().take());
    }
    Ok(())
}
