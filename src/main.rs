mod app;
mod css;
mod dom;
mod forms;
mod js;
mod layout;
mod net;
mod page;
mod paint;
mod style;

use cosmic_text::{FontSystem, SwashCache};

fn screenshot(args: &[String]) {
    let mut out = "shot.png".to_string();
    let (mut w, mut h) = (1100u32, 800u32);
    let mut scale = 1.0f32;
    let mut url = "about:home".to_string();
    let mut js = std::env::var_os("RUSTBROWSER_NO_JS").is_none();
    let mut wait_ms = 600u128;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" => {
                out = args[i + 1].clone();
                i += 1;
            }
            "--width" => {
                w = args[i + 1].parse().unwrap_or(w);
                i += 1;
            }
            "--height" => {
                h = args[i + 1].parse().unwrap_or(h);
                i += 1;
            }
            "--scale" => {
                scale = args[i + 1].parse().unwrap_or(1.0);
                i += 1;
            }
            "--wait" => {
                wait_ms = args[i + 1].parse().unwrap_or(wait_ms);
                i += 1;
            }
            "--no-js" => js = false,
            a => url = net::normalize_input(a),
        }
        i += 1;
    }
    let fetched = net::fetch_page(&url).unwrap_or_else(|e| net::Fetched::simple(&url, net::error_page(&url, &e)));
    let mut fs = FontSystem::new();
    let mut swash = SwashCache::new();
    let t = std::time::Instant::now();
    let mut page = page::Page::load(&fetched, (w as f32 / scale, h as f32 / scale), scale, js);
    // دع المؤقتات تعمل لفترة قصيرة قبل التقاط الصورة
    if let Some(rt) = page.js.as_mut() {
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_millis() < wait_ms {
            match rt.tick() {
                Some(ms) => std::thread::sleep(std::time::Duration::from_millis((ms as u64).clamp(1, 40))),
                None => break,
            }
        }
    }
    let mut layout = page.layout(&mut fs, w as f32, h as f32, scale);
    eprintln!("load+layout: {:?} | items={} | height={:.0}", t.elapsed(), layout.items.len(), layout.height);
    let mut buf = vec![0u32; (w * h) as usize];
    let mut cv = paint::Canvas::new(&mut buf, w as i32, h as i32);
    cv.clear(layout.canvas_bg);
    cv.draw_layout(&mut layout, &mut fs, &mut swash, 0.0, 0.0);
    paint::save_png(&out, &buf, w, h).expect("save png");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--screenshot") {
        screenshot(&args);
    } else {
        let js = !args.iter().any(|a| a == "--no-js") && std::env::var_os("RUSTBROWSER_NO_JS").is_none();
        let urls: Vec<String> = args.into_iter().filter(|a| !a.starts_with("--")).collect();
        app::run(urls, js);
    }
}
