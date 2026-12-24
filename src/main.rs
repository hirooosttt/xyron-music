#![windows_subsystem = "windows"]
mod analysis; mod app; mod audio; mod gfx; mod library; mod media; mod scene; mod text; mod win;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|x| x == "--shot") { shot(&a[1..]); return; }
    if let Err(e) = win::run() { let _ = std::fs::write(library::root().join("error.log"), format!("{e}")); }
}

/// Off-screen pictures for checking the design: `--shot <folder> <W>x<H> <song>:<seconds>[:flags] …`
/// flags: g settings, f full screen, p paused by a game, w mid-transition, n no list, c settings closing (0.05 s after the click).
fn shot(a: &[String]) {
    let (w, h) = a[1].split_once('x').unwrap(); let mut x = app::App::new(Default::default(), true); x.set = Default::default(); assert!(x.attach(w.parse().unwrap(), h.parse().unwrap(), None));
    let _ = std::fs::create_dir_all(&a[0]); let mut last = usize::MAX;
    for s in &a[2..] {
        let p: Vec<&str> = s.split(':').collect(); let (i, t): (usize, f32) = (p[0].parse().unwrap(), p[1].parse().unwrap()); let f = p.get(2).copied().unwrap_or("");
        if i != last { x.pose(i, t); last = i; } x.warp(t);
        x.set.list = !f.contains('n'); x.debug(f.contains('g'), f.contains('f'), if f.contains('w') { 0.3 } else { 1.0 }, f.contains('p'), if f.contains('m') { (150.0, 330.0) } else { (-1.0, -1.0) });
        for _ in 0..12 { x.render(0.1); } if f.contains('c') { x.debug(false, f.contains('f'), 1.0, false, (-1.0, -1.0)); for _ in 0..3 { x.render(1.0 / 60.0); } } x.render(0.0);
        if let Some(im) = x.gfx.as_ref().unwrap().grab() { im.save(&std::path::Path::new(&a[0]).join(format!("{}.png", s.replace(':', "_")))); }
    }
}
