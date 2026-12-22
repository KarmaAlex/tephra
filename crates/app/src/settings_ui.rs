//! The settings window (Ctrl+, or Settings in the left sidebar): a Plugins page with on/off toggles, then one
//! page per enabled plugin, generated from its manifest's settings schema plus any custom
//! sections it registered, and the Logging and About pages last. Changes apply immediately and
//! are saved in `.tephra/`, except for logging's, which are the same for every vault.
//!
//! Every row is built by [`crate::settings_row`], so a title, its description and its control sit
//! in the same two columns on every page.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage, Settings};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::*;
use serde_json::Value;

use crate::plugins::{PluginHost, SettingKind};
use crate::settings_row;

pub fn open(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, window, cx| {
        let (w, h) = size(window, cx);
        dialog
            .title("Settings")
            .w(w)
            .child(div().h(h).child(Settings::new("tephra-settings").pages(pages(cx).into_iter().map(|(_, p)| p))))
    });
}

/// Opens Settings at the page titled `title` (a plugin's name), or the first page.
pub fn open_at(title: &str, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::setting::SelectIndex;
    let page_ix = pages(cx).iter().position(|(t, _)| t == title).unwrap_or(0);
    // a fresh id: the settings' state (and so the page shown) starts anew
    static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    window.open_dialog(cx, move |dialog, window, cx| {
        let (w, h) = size(window, cx);
        let settings = Settings::new(SharedString::from(format!("tephra-settings-{n}")))
            .pages(pages(cx).into_iter().map(|(_, p)| p))
            .default_selected_index(SelectIndex { page_ix, group_ix: None });
        dialog.title("Settings").w(w).child(div().h(h).child(settings))
    });
}

/// The dialog's size: 880×580 at 100% UI scale, shrunk to fit a smaller window (it used to run off
/// the bottom and the right side of the window).
fn size(window: &Window, cx: &App) -> (Pixels, Pixels) {
    let viewport = window.viewport_size();
    let margin = crate::ui::p(cx, 48.);
    let w = crate::ui::p(cx, 880.).min((viewport.width - margin).max(crate::ui::p(cx, 360.)));
    let h = crate::ui::p(cx, 580.).min((viewport.height - margin * 2.).max(crate::ui::p(cx, 280.)));
    (w, h)
}

/// The pages with their titles.
fn pages(cx: &App) -> Vec<(String, SettingPage)> {
    let Some(host) = cx.try_global::<PluginHost>() else { return Vec::new() };
    let manifests = host.manifests();
    let toggles: Vec<SettingItem> = manifests
        .iter()
        .map(|m| {
            let id = m.id;
            settings_row::item(
                m.name,
                m.description,
                vec![SharedString::from(m.id)],
                settings_row::switch(move |cx: &App| cx.global::<PluginHost>().is_enabled(id), move |on: bool, cx: &mut App| PluginHost::set_enabled(cx, id, on)),
            )
        })
        .collect();
    let editor: Vec<SettingItem> = crate::app_settings::TOGGLES
        .iter()
        .map(|(key, label, desc, _)| {
            let key: &'static str = key;
            settings_row::item(
                *label,
                *desc,
                vec![(*key).into()],
                settings_row::switch(
                    move |cx: &App| crate::app_settings::AppSettings::flag(cx, key),
                    move |on: bool, cx: &mut App| crate::app_settings::AppSettings::set(cx, key, Value::Bool(on)),
                ),
            )
        })
        .collect();
    let mut editor = editor;
    editor.extend(attachment_items());
    let mut pages = vec![
        ("Editor".to_string(), SettingPage::new("Editor").group(SettingGroup::new().items(editor))),
        ("Appearance".to_string(), appearance_page(cx)),
        ("Plugins".to_string(), SettingPage::new("Plugins").description("Bundled plugins. Turning one off removes everything it added; no restart needed.").group(SettingGroup::new().items(toggles))),
        ("Hotkeys".to_string(), crate::hotkeys::settings_page(cx)),
    ];
    for m in manifests.iter().filter(|m| host.is_enabled(m.id)) {
        let id = m.id;
        let mut items: Vec<SettingItem> = Vec::new();
        for spec in m.settings.iter().filter(|s| !matches!(s.kind, SettingKind::Hidden)) {
            let key = spec.key;
            let get = move |cx: &App| cx.global::<PluginHost>().setting(id, key);
            let keywords = vec![SharedString::from(key)];
            items.push(match &spec.kind {
                SettingKind::Toggle => settings_row::item(
                    spec.label,
                    spec.description,
                    keywords,
                    settings_row::switch(
                        move |cx: &App| get(cx).as_bool().unwrap_or(false),
                        move |on: bool, cx: &mut App| PluginHost::set_setting(cx, id, key, Value::Bool(on)),
                    ),
                ),
                SettingKind::Number => settings_row::item(
                    spec.label,
                    spec.description,
                    keywords,
                    settings_row::number(
                        move |cx: &App| get(cx).as_f64().unwrap_or(0.0),
                        move |v: f64, cx: &mut App| PluginHost::set_setting(cx, id, key, serde_json::json!(v)),
                    ),
                ),
                SettingKind::Choice(opts) => settings_row::item(
                    spec.label,
                    spec.description,
                    keywords,
                    settings_row::dropdown(
                        opts.iter().map(|(v, l)| (SharedString::from(*v), SharedString::from(*l))).collect(),
                        move |cx: &App| SharedString::from(get(cx).as_str().unwrap_or("").to_string()),
                        move |v: SharedString, cx: &mut App| PluginHost::set_setting(cx, id, key, Value::from(v.to_string())),
                    ),
                ),
                SettingKind::Text => settings_row::item(
                    spec.label,
                    spec.description,
                    keywords,
                    settings_row::input(
                        move |cx: &App| SharedString::from(get(cx).as_str().unwrap_or("").to_string()),
                        move |v: SharedString, cx: &mut App| {
                            // reload only when the value really changed (typing fires per keystroke)
                            if cx.global::<PluginHost>().setting(id, key).as_str() != Some(v.as_ref()) {
                                PluginHost::set_setting(cx, id, key, Value::from(v.to_string()));
                            }
                        },
                    ),
                ),
                SettingKind::Hidden => continue,
            });
        }
        for (_, tab) in host.reg.settings_tabs.iter().filter(|(p, _)| *p == id) {
            let render = tab.render.clone();
            items.push(SettingItem::render(move |_, window, cx| render(window, cx)).keywords([tab.title.clone()]));
        }
        if !items.is_empty() {
            pages.push((m.name.to_string(), SettingPage::new(m.name).description(m.description).group(SettingGroup::new().items(items))));
        }
    }
    pages.push(("Logging".to_string(), logging_page()));
    pages.push(("About".to_string(), about_page()));
    pages
}

/// A path as shown in descriptions: `~/.config/tephra/themes` rather than the whole home path.
fn home_relative(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from);
    match home.and_then(|h| path.strip_prefix(&h).ok().map(|p| p.to_path_buf())) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Settings → Logging: how much is logged, and how many past logs are kept (see `logging.rs`).
fn logging_page() -> SettingPage {
    use crate::logging;
    let place = logging::dir().map_or("the app's global settings folder, in logs/".to_string(), |d| home_relative(&d));
    let items = vec![
        settings_row::item(
            "Logging level",
            "Errors: only what failed. Warnings: also conflicts and other problems the app worked around. Info: also vaults and notes being opened, closed, created, renamed or deleted. Debug: everything, including saves, commands and timings. Other open windows keep their level until they are reopened.",
            vec!["logLevel".into(), "verbosity".into(), "debug".into()],
            settings_row::dropdown(
                logging::LEVELS.iter().map(|(id, label, _)| (SharedString::from(*id), SharedString::from(*label))).collect(),
                |_: &App| SharedString::from(logging::level()),
                |id: SharedString, cx: &mut App| {
                    logging::set_level(&id);
                    cx.refresh_windows();
                },
            ),
        ),
        settings_row::item(
            "Past logs to keep",
            format!("From {} to {}, besides the current one. Older logs are deleted when the app starts.", logging::MIN_KEEP, logging::MAX_KEEP),
            vec!["logsKept".into(), "logging".into()],
            settings_row::number(
                |_: &App| logging::keep() as f64,
                |n: f64, cx: &mut App| {
                    logging::set_keep(n.round() as usize);
                    cx.refresh_windows();
                },
            ),
        ),
    ];
    SettingPage::new("Logging")
        .description(format!("Logs help to find the cause of a problem. They are saved in {place}, the current one as latest.log, and contain file names and paths but never the text of your notes. These settings apply to every vault."))
        .group(SettingGroup::new().items(items))
}

const REPOSITORY: &str = "https://github.com/KarmaAlex/tephra";

/// Name, link and role of the main works Tephra builds on; the README has the full list.
const ATTRIBUTIONS: &[(&str, &str, &str)] = &[
    ("GPUI", "https://gpui.rs", "UI framework, by Zed"),
    ("RaTeX", "https://crates.io/crates/ratex-parser", "Math typesetting, a Rust port of KaTeX"),
    ("MathJax", "https://www.mathjax.org", "Math typesetting for formulas RaTeX can't draw, and in PDF export"),
    ("Typst", "https://typst.app", "PDF export"),
    ("CodeMirror", "https://codemirror.net", "Source-mode editing engine"),
    ("Spellbook", "https://crates.io/crates/spellbook", "Spell checking with Hunspell dictionaries"),
    ("Catppuccin", "https://catppuccin.com", "Colours of the Catppuccin Macchiato theme, MIT license"),
    ("IBM Plex Sans", "https://github.com/IBM/plex", "Interface font, SIL Open Font License 1.1"),
    ("DejaVu", "https://dejavu-fonts.github.io", "Interface font, Bitstream Vera license"),
];

/// Settings → About: the version, the author, the repository and the attributions.
fn about_page() -> SettingPage {
    let mut keywords: Vec<SharedString> = ["about", "version", "Tephra", "KarmaAlex", "GitHub", "license", "attributions"].map(SharedString::from).to_vec();
    keywords.extend(ATTRIBUTIONS.iter().map(|(name, _, _)| SharedString::from(*name)));
    let item = SettingItem::render(|_, _, cx| {
        use crate::ui::r;
        let muted = cx.theme().muted_foreground;
        let link = |name: &'static str, label: &'static str, url: &'static str| Button::new(name).label(label).link().p_0().h_auto().on_click(move |_, _, cx| cx.open_url(url));
        v_flex()
            .w_full()
            .gap(r(20.))
            .child(
                v_flex()
                    .relative()
                    .items_center()
                    .gap_1()
                    .child(img(crate::icons::LOGO).w(r(72.)).h(r(72.)))
                    .child(div().text_size(r(26.)).font_weight(FontWeight::SEMIBOLD).child("Tephra"))
                    .child(div().text_sm().text_color(muted).child(concat!("Version ", env!("CARGO_PKG_VERSION"))))
                    .child(div().text_sm().child("By KarmaAlex"))
                    .child(link("about-repository", "github.com/KarmaAlex/tephra", REPOSITORY))
                    .child(div().text_sm().text_color(muted).child("MIT license"))
                    .children(crate::script::probe(|| "about:app".into(), cx)),
            )
            .child(
                v_flex()
                    .relative()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Built with"))
                    .children(ATTRIBUTIONS.iter().map(|(name, url, role)| {
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(r(16.))
                            .child(h_flex().w(r(120.)).flex_none().child(link(name, name, url)))
                            .child(div().flex_1().min_w_0().text_sm().text_color(muted).child(*role))
                    }))
                    .children(crate::script::probe(|| "about:attributions".into(), cx)),
            )
            .into_any_element()
    })
    .keywords(keywords);
    SettingPage::new("About").resettable(false).group(SettingGroup::new().item(item))
}

/// The themes as small previews, in the light or dark colours in use; clicking one applies it.
/// `installed_in`: where the user puts themes of their own.
fn theme_picker(installed_in: String) -> SettingItem {
    use crate::ui::r;
    use gpui_kit::component::{Icon, IconName, Selectable as _, Sizable as _};
    let mut keywords: Vec<SharedString> = ["Theme", "cssTheme", "Default", "colours", "colors"].map(SharedString::from).to_vec();
    keywords.extend(crate::theme::BUILTIN_THEMES.iter().map(|(n, _)| SharedString::from(*n)));
    SettingItem::render(move |_, _, cx| {
        let theme = cx.theme();
        let (muted, accent) = (theme.muted_foreground, theme.primary);
        let root = cx.try_global::<crate::theme::ThemeCss>().map(|t| t.root.clone()).unwrap_or_default();
        let current = crate::theme::css_theme(cx, &root);
        let cards = crate::theme::swatches(cx);
        v_flex()
            .w_full()
            .gap(r(8.))
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().text_sm().child("Theme"))
                    .child(div().text_sm().text_color(muted).child(format!("Obsidian themes in this vault and in {installed_in} are listed too."))),
            )
            .child(div().grid().grid_cols(3).gap(r(10.)).children(cards.iter().enumerate().map(|(i, s)| {
                let on = s.theme == current;
                let name = if s.theme.is_empty() { SharedString::from("Default") } else { SharedString::from(s.theme.clone()) };
                let bar = |w: f32, c: Hsla| div().w(r(w)).h(r(5.)).rounded(r(3.)).bg(c);
                let (value, key) = (s.theme.clone(), settings_row::slug(&name));
                // the outline keeps its width when the card is chosen, so nothing shifts
                Button::new(("theme", i))
                    .ghost()
                    .selected(on)
                    .accessibility_label(name.clone())
                    .tooltip(name.clone())
                    .h_auto()
                    .p_0()
                    .rounded(crate::ui::p(cx, 10.))
                    .border_2()
                    .border_color(if on { accent } else { s.edge })
                    .bg(s.page)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .relative()
                            .w_full()
                            .child(h_flex().h(r(22.)).px(r(9.)).gap(r(5.)).bg(s.side).child(bar(24., s.accent)).child(bar(16., s.edge)))
                            .child(
                                v_flex()
                                    .px(r(9.))
                                    .py(r(8.))
                                    .gap(r(2.))
                                    .items_start()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_1()
                                            .child(div().flex_1().min_w_0().truncate().text_size(r(13.)).font_weight(FontWeight::SEMIBOLD).text_color(s.text).child(name))
                                            .children(on.then(|| Icon::new(IconName::Check).small().text_color(s.link))),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .text_size(r(12.))
                                            .text_color(s.text)
                                            .child(div().text_color(s.link).underline().child("Link"))
                                            .child("and text"),
                                    ),
                            )
                            .children(crate::script::probe(move || format!("theme:{key}"), cx)),
                    )
                    .on_click(move |_, _, cx| {
                        crate::app_settings::AppSettings::set(cx, "cssTheme", Value::from(value.clone()));
                        crate::theme::reload(cx);
                    })
            })))
            .into_any_element()
    })
    .keywords(keywords)
}

/// Settings → Appearance: light/dark, the Obsidian theme, CSS snippets, and what each file
/// contributed (GPUI has no CSS engine: only variables apply; see `theme.rs`).
fn appearance_page(cx: &App) -> SettingPage {
    use gpui_kit::component::Sizable as _;
    let Some(t) = cx.try_global::<crate::theme::ThemeCss>() else { return SettingPage::new("Appearance") };
    let set_and_reload = |key: &'static str, v: Value, cx: &mut App| {
        crate::app_settings::AppSettings::set(cx, key, v);
        crate::theme::reload(cx);
    };
    let installed_in = crate::theme::themes_dir()
        .map(|d| home_relative(&d))
        .unwrap_or_else(|| "the app's global settings folder, in themes/".to_string());
    let mut items = vec![
        settings_row::item(
            "Base color scheme",
            "Light or dark colours, or follow the system.",
            vec!["baseTheme".into()],
            settings_row::dropdown(
                vec![("system".into(), "Adapt to system".into()), ("light".into(), "Light".into()), ("dark".into(), "Dark".into())],
                |cx: &App| SharedString::from(crate::theme::base_theme(cx)),
                move |v: SharedString, cx: &mut App| set_and_reload("baseTheme", Value::from(v.to_string()), cx),
            ),
        ),
        theme_picker(installed_in),
        settings_row::item(
            "Interface scale",
            "Size of everything: text, icons, panels, images. 100% matches Obsidian's default sizes.",
            vec!["uiScale".into()],
            settings_row::dropdown(
                [75, 80, 90, 100, 110, 125, 150, 175, 200].iter().map(|p| (SharedString::from(format!("{}", *p as f32 / 100.0)), SharedString::from(format!("{p}%")))).collect(),
                |cx: &App| SharedString::from(format!("{}", (crate::theme::ui_scale(cx) * 100.0).round() / 100.0)),
                |v: SharedString, cx: &mut App| {
                    if let Ok(f) = v.parse::<f64>() {
                        crate::app_settings::AppSettings::set(cx, "uiScale", Value::from(f));
                        crate::theme::apply(None, cx);
                    }
                },
            ),
        ),
    ];
    for r in t.reports.iter().filter(|r| !r.is_theme) {
        let name = r.name.clone();
        let mut desc = Vec::new();
        if r.global_vars > 0 {
            desc.push(format!("{} global variable(s){}", r.global_vars, if r.enabled { "" } else { ", applied when on" }));
        }
        if !r.classes.is_empty() {
            desc.push(format!("{} variable(s) for notes with cssclasses: {} (always on)", r.class_vars, r.classes.join(", ")));
        }
        if r.callouts > 0 {
            desc.push(format!("{} callout colour(s)", r.callouts));
        }
        if r.ignored > 0 {
            desc.push(format!("{} rule(s) ignored", r.ignored));
        }
        let n1 = name.clone();
        items.push(settings_row::item(
            SharedString::from(format!("Snippet: {name}")),
            SharedString::from(desc.join(" · ")),
            vec![SharedString::from(name.clone())],
            settings_row::switch(
                move |cx: &App| cx.try_global::<crate::theme::ThemeCss>().is_some_and(|t| t.reports.iter().any(|r| r.name == n1 && r.enabled && !r.is_theme)),
                move |on: bool, cx: &mut App| {
                    let root = cx.try_global::<crate::theme::ThemeCss>().map(|t| t.root.clone()).unwrap_or_default();
                    let mut list = crate::theme::enabled_snippets(cx, &root);
                    list.retain(|n| *n != name);
                    if on {
                        list.push(name.clone());
                    }
                    set_and_reload("enabledCssSnippets", Value::from(list), cx);
                },
            ),
        ));
    }
    // what each file contributed, with examples of ignored rules
    let reports = t.reports.clone();
    items.push(SettingItem::render(move |_, _, cx| {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_2()
            .w_full()
            .child(div().text_xs().text_color(muted).child("Only CSS variables apply here: rules that style elements directly (h1 { … }, table td { … }), @media and @font-face are ignored. Snippets are read from .obsidian/snippets; class-scoped variables (e.g. .Plain) apply to notes listing the class in cssclasses, even when the snippet is off."))
            .children(reports.iter().filter(|r| r.ignored > 0).map(|r| {
                v_flex()
                    .gap_0p5()
                    .child(div().text_sm().child(format!("{} {}: {} rule(s) ignored, e.g.", if r.is_theme { "Theme" } else { "Snippet" }, r.name, r.ignored)))
                    .children(r.examples.iter().map(|e| div().pl_3().text_xs().text_color(muted).font_family(cx.theme().mono_font_family.clone()).child(e.clone())))
            }))
            .child(Button::new("reload-css").label("Reload themes and snippets").small().outline().on_click(|_, _, cx| crate::theme::reload(cx)))
            .into_any_element()
    }));
    SettingPage::new("Appearance").description("Light and dark colours, Obsidian themes and CSS snippets.").group(SettingGroup::new().items(items))
}

/// "Files and links": where pasted and dropped images are saved.
fn attachment_items() -> Vec<SettingItem> {
    use crate::app_settings::{attachment_folder, AppSettings, AttachmentMode, ATTACHMENT_FOLDER};
    // the vault's own setting applies until one is chosen here
    let current = |cx: &App| -> String {
        let vault = cx.try_global::<crate::embeds::VaultRoot>().map(|r| crate::embeds::Vault::obsidian_attachment_setting(&r.0));
        attachment_folder(cx).or(vault.flatten()).unwrap_or_else(|| "/".into())
    };
    vec![
        settings_row::item(
            "Default location for new attachments",
            "Where pasted and dropped images are saved.",
            vec!["attachment".into(), "image".into(), "paste".into()],
            settings_row::dropdown(
                AttachmentMode::ALL.iter().map(|(_, id, label)| (SharedString::from(*id), SharedString::from(*label))).collect(),
                move |cx: &App| {
                    let (m, _) = AttachmentMode::parse(&current(cx));
                    SharedString::from(AttachmentMode::ALL.iter().find(|a| a.0 == m).map_or("vault", |a| a.1))
                },
                move |id: SharedString, cx: &mut App| {
                    let Some((m, _, _)) = AttachmentMode::ALL.iter().find(|a| a.1 == id.as_ref()) else { return };
                    let (_, folder) = AttachmentMode::parse(&current(cx));
                    AppSettings::set(cx, ATTACHMENT_FOLDER, Value::from(m.value(&folder)));
                },
            ),
        ),
        settings_row::item(
            "Attachment folder path",
            "The folder for the last two choices above: a folder of the vault, or a subfolder of the note's folder.",
            vec!["attachment".into(), "folder".into()],
            settings_row::input(
                move |cx: &App| SharedString::from(AttachmentMode::parse(&current(cx)).1),
                move |v: SharedString, cx: &mut App| {
                    let (m, folder) = AttachmentMode::parse(&current(cx));
                    if folder == v.as_ref() || matches!(m, AttachmentMode::VaultFolder | AttachmentMode::NoteFolder) {
                        return;
                    }
                    AppSettings::set(cx, ATTACHMENT_FOLDER, Value::from(m.value(&v)));
                },
            ),
        ),
    ]
}
