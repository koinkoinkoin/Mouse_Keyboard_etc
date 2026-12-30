#![cfg_attr(not(test), windows_subsystem = "windows")]

mod actions;
mod config;
mod hid;
mod hidpp;
mod k2he;
mod keyboard;
mod keycodes;
mod layout;
mod mouse;
#[cfg_attr(not(windows), allow(dead_code))]
mod ring;
mod ring_win;
mod sim;
mod stack;
mod ui;
mod win;

use std::sync::{mpsc, Arc, Mutex};
use ui::{App, Engines, Page};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();

    if let Some(path) = value("--report") {
        let _ = std::fs::write(path, report());
        return;
    }
    let demo = has("--demo");
    #[cfg(windows)]
    if !demo && !win::claim_single_instance() {
        return;
    }

    let config = if demo { config::Config::default() } else { config::Config::load() };
    let page = if value("--page").as_deref() == Some("keyboard") { Page::Keyboard } else { Page::Mouse };
    let tab = value("--tab").and_then(|t| t.parse().ok()).unwrap_or(0);
    let hidden = has("--minimized");
    let icon = eframe::egui::IconData { rgba: include_bytes!("../assets/icon32.rgba").to_vec(), width: 32, height: 32 };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("DeskTuner")
            .with_inner_size([1160.0, 780.0])
            .with_min_inner_size([880.0, 600.0])
            .with_icon(icon),
        ..Default::default()
    };
    let result = eframe::run_native(
        "DeskTuner",
        options,
        Box::new(move |cc| {
            let engines = start(&cc.egui_ctx, &config, demo);
            #[cfg(windows)]
            {
                let e = engines.clone();
                win::spawn_tray(move || {
                    e.stop();
                    std::process::exit(0);
                });
            }
            Ok(Box::new(App::new(cc, engines, config, page, tab, hidden, demo)))
        }),
    );
    if let Err(e) = result {
        let _ = std::fs::create_dir_all(config::dir());
        let _ = std::fs::write(config::dir().join("error.txt"), format!("The window could not open: {e}\n"));
    }
}

fn start(ctx: &eframe::egui::Context, config: &config::Config, demo: bool) -> Arc<Engines> {
    let ctx = ctx.clone();
    let repaint: mouse::Repaint = Arc::new(move || ctx.request_repaint());
    let (mouse_tx, mouse_rx) = mpsc::channel();
    let (kb_tx, kb_rx) = mpsc::channel();
    let mouse_state = Arc::new(Mutex::new(mouse::State::default()));
    let keyboard_state = Arc::new(Mutex::new(keyboard::State::default()));

    let (find_mouse, find_kb, out): (mouse::Finder, keyboard::Finder, Box<dyn actions::Output>) = if demo {
        let (m, k) = (sim::MouseSim::new(), sim::KeyboardSim::new(0x0E21));
        (
            Box::new(move || Ok(Some((m.connect(), "MX Master 4".into())))),
            Box::new(move || Ok(Some((k.connect(), 0x0E21)))),
            Box::new(sim::Recorder::default()),
        )
    } else {
        #[cfg(windows)]
        let system = {
            let (tx, rx) = mpsc::channel();
            ring_win::spawn(rx, mouse_tx.clone());
            actions::System { ring: tx }
        };
        #[cfg(not(windows))]
        let system = actions::System {};
        (Box::new(hidpp::find_mouse), Box::new(k2he::find), Box::new(system))
    };
    let backups = if demo { std::env::temp_dir().join("DeskTuner-demo") } else { config::dir() };

    let (ms, ks, cfg, r2) = (mouse_state.clone(), keyboard_state.clone(), config.mouse.clone(), repaint.clone());
    let lights = config.lighting.clone();
    let threads = vec![
        std::thread::spawn(move || mouse::run(mouse_rx, ms, cfg, find_mouse, out, repaint)),
        std::thread::spawn(move || keyboard::run(kb_rx, ks, lights, find_kb, backups, r2)),
    ];
    Arc::new(Engines { mouse: mouse_tx, mouse_state, keyboard: kb_tx, keyboard_state, threads: Mutex::new(threads) })
}

/// Read-only summary of both devices, for troubleshooting. Contains no serial numbers.
fn report() -> String {
    use std::fmt::Write;
    let mut o = format!("DeskTuner {}\n", env!("CARGO_PKG_VERSION"));
    for vid in [hidpp::LOGITECH, k2he::KEYCHRON] {
        match hid::enumerate(vid) {
            Ok(list) => {
                for i in list {
                    let _ = writeln!(o, "hid {:04X}:{:04X} usage {:04X}/{:04X} if {} {}", i.vid, i.pid, i.usage_page, i.usage, i.interface, i.product);
                }
            }
            Err(e) => {
                let _ = writeln!(o, "enumerate {vid:04X}: {e}");
            }
        }
    }
    let _ = match hidpp::find_mouse() {
        Ok(Some((mut h, n))) => match mouse::read_state(&mut h, n) {
            Ok(mut s) => {
                // Computer names are private.
                s.hosts.names.iter_mut().for_each(|n| *n = if n.is_empty() { "empty".into() } else { "named".into() });
                writeln!(o, "mouse {s:#?}")
            }
            Err(e) => writeln!(o, "mouse read failed: {e}"),
        },
        Ok(None) => writeln!(o, "mouse not found"),
        Err(e) => writeln!(o, "mouse error: {e}"),
    };
    let _ = match k2he::find() {
        Ok(Some((mut k, pid))) => match keyboard::read_state(&mut k, pid) {
            Ok(s) => {
                let globals: Vec<_> = s.profiles.iter().map(|p| p.global).collect();
                writeln!(o, "keyboard {pid:04X} fw {:?} {:?} layers {} default {} light {:?} per-key {}\nglobals {globals:?}\nlive {:?}\nerror {:?}", s.firmware, s.info, s.keymap.len(), s.default_layer, s.light, s.per_key, k.live((3, 1)), s.error)
            }
            Err(e) => writeln!(o, "keyboard read failed: {e}"),
        },
        Ok(None) => writeln!(o, "keyboard not found (USB cable needed)"),
        Err(e) => writeln!(o, "keyboard error: {e}"),
    };
    o
}
