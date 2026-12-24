//! Tephra: a lightweight, Obsidian-compatible notes app.
//!
//! Opens a vault (file tree + tabs):
//!   tephra <vault-folder>
//!   tephra <path/to/note.md>  — like Obsidian: the vault containing the note opens with the
//!                               note on top; a file in no vault opens on top of the last
//!                               vault (workspace restored), editable outside it, or with no
//!                               vault remembered, in its own folder.
//! Env: TEPHRA_BENCH=1 runs the typing benchmark, prints `REPORT {json}` and exits.
//!      TEPHRA_SCRIPT=<file> replays scripted input (see script.rs).
//!      TEPHRA_NO_WORKSPACE=1 neither restores nor saves .tephra/workspace.json (make perf).
//! Without an argument (app menu, double-clicked .exe) the last opened vault opens again; when
//! there is none (first start, or it was deleted), the welcome page (see welcome.rs).

// Release builds on Windows are GUI-subsystem apps: no console window behind the editor.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_settings;
mod atoms;
mod bench;
mod commands;
mod css;
mod editor;
mod embeds;
mod export;
mod file_drag;
mod fonts;
mod fuzzy;
mod hotkeys;
mod image_view;
mod logging;
mod icons;
mod math;
mod moment;
mod plugins;
mod script;
mod settings_row;
mod settings_ui;
mod theme;
mod touch;
mod ui;
mod vaults;
mod watcher;
mod welcome;
mod workspace;
mod workspace_state;

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::*;

fn main() {
    let t0 = Instant::now();
    // PDF export runs in a short-lived copy of this binary (see export::compile::run_isolated)
    if std::env::args_os().nth(1).is_some_and(|a| a == "--export-worker") {
        if let Some(dir) = std::env::args_os().nth(2) {
            export::compile::worker(std::path::Path::new(&dir));
        }
        return;
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == "--help" || a == "-h") {
        println!("usage: tephra [vault-folder | note.md]\n\
                  tephra --version prints the version\n\
                  A note opens in the vault that contains it. A file outside any vault opens on top of the last vault,\n\
                  or in its own folder if there is none.\n\
                  Without an argument, the last vault opens, or the welcome page if there is none.");
        return;
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == "--version" || a == "-V") {
        println!("tephra {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    logging::init();
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_kit::application().with_assets(icons::AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        // The move transition only runs between buttons in the same row, and leaves an empty gap
        // in the tooltip while it shrinks to a shorter text.
        gpui_kit::component::tooltip::TooltipDefaults::new().with_move_transition(false).install(cx);
        fonts::load(cx);
        editor::bind_keys(cx);
        workspace::bind_keys(cx);
        cx.on_app_quit(|cx| {
            if let Some(v) = cx.try_global::<embeds::VaultRoot>() {
                log::info!("closing vault: {}", v.0.display());
            }
            log::info!("quitting");
            async {}
        })
        .detach();
        match arg {
            Some(arg) => {
                let arg = std::fs::canonicalize(&arg).unwrap_or(arg);
                // the benchmark always measures the vault the note belongs to, not the last one
                let known = if std::env::var_os("TEPHRA_BENCH").is_some() { vaults::Known::default() } else { vaults::Known::load() };
                let (root, note) = vaults::arg_target(&arg, &known);
                open_vault(root, note, t0, None, cx);
            }
            // started from the application menu / by double-clicking the .exe: the last vault
            None => match vaults::Known::load().startup_vault() {
                Some(last) => open_vault(last, None, t0, None, cx),
                None => welcome::open(cx),
            },
        }
    });
}

/// Below this the note's header and the dialogs no longer fit.
pub const MIN_WINDOW: Size<Pixels> = size(px(640.), px(480.));

/// Opens the main window on a vault folder; `note` (a file named on the command line) opens on
/// top of the remembered tabs, editable even when it lies outside the vault.
/// Opens `root` in a new window; `replaces` (the welcome window) closes once it is up.
pub fn open_vault(root: PathBuf, note: Option<PathBuf>, t0: Instant, replaces: Option<AnyWindowHandle>, cx: &mut App) {
    log::info!("opening vault: {}", root.display());
    if root.is_dir() {
        vaults::record_opened(&root);
    } else {
        log::warn!("the vault folder does not exist");
    }
    // "Tephra — <vault>", the vault named after its folder
    let vault_name = root.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let title: SharedString =
        if vault_name.is_empty() { "Tephra".to_string() } else { format!("Tephra — {vault_name}") }.into();
    app_settings::AppSettings::init(cx, &root);
    plugins::PluginHost::init(cx, &root);
    hotkeys::install(cx);
    cx.set_global(embeds::VaultRoot(root.clone()));
    theme::init(cx, &root);
    theme::apply(None, cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(860.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(title), ..Default::default() }),
        app_id: Some("tephra".into()),
        window_min_size: Some(MIN_WINDOW),
        ..Default::default()
    };
    let result = gpui_kit::open_window(opts, cx, move |window, cx| {
        // follow the system's light/dark switch (when the base theme is "system")
        window.observe_window_appearance(|window, cx| theme::apply(Some(window), cx)).detach();
        touch::attach(window, cx);
        theme::apply(Some(window), cx);
        let ws = cx.new(|cx| workspace::Workspace::new(root, window, cx));
        window.on_next_frame(move |window, _| {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("READY {ms:.1}");
            let gpu = window.gpu_specs().map_or("unknown".to_string(), |g| format!("{} ({} {}){}", g.device_name, g.driver_name, g.driver_info, if g.is_software_emulated { ", software" } else { "" }));
            log::info!("window ready in {ms:.0} ms, scale {}, GPU: {gpu}", window.scale_factor());
        });
        // a file named on the command line opens on top of the remembered tabs (it may lie
        // outside the vault; it is then edited like any note, but not indexed or saved there)
        let editor = note.map(|note| ws.update(cx, |ws, cx| ws.open_path(note, true, window, cx)));
        script::start(editor.clone(), Some(ws.downgrade()), window, cx);
        if let Some(editor) = editor.filter(|_| std::env::var_os("TEPHRA_BENCH").is_some()) {
            bench::start(editor, window, cx);
        }
        ws
    });
    cx.spawn(async move |cx| {
        if let Err(e) = result.await {
            log::error!("could not open window: {e}");
            std::process::exit(1);
        }
        if let Some(old) = replaces {
            let _ = old.update(cx, |_, window, _| window.remove_window());
        }
    })
    .detach();
}
