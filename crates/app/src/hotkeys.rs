//! Hotkeys: every command (the app's and the plugins') runs from its hotkey, through one
//! keystroke interceptor that sees keys before any other binding, so your hotkeys win over the
//! editor's keys. You change them in Settings → Shortcuts; they are saved in
//! `.tephra/hotkeys.json` (`{"command-id": ["ctrl-shift-k"]}`; an empty list = none).

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::plugins::picker::hotkey_label;
use crate::plugins::{run_action, PluginHost};
use crate::settings_row::Item;
use crate::settings_ui::Group;
use crate::ui::r;

/// `ctrl-shift-f` style hotkey vs a key press (modifier order doesn't matter).
pub fn matches(hotkey: &str, k: &Keystroke) -> bool {
    let parts: Vec<&str> = hotkey.split('-').collect();
    let Some((key, mods)) = parts.split_last() else { return false };
    // "ctrl--" style: the key itself is "-"
    let (key, mods) = if key.is_empty() && !mods.is_empty() { (&"-", &mods[..mods.len() - 1]) } else { (key, mods) };
    let has = |m: &str| mods.iter().any(|x| x.eq_ignore_ascii_case(m));
    let m = &k.modifiers;
    key.eq_ignore_ascii_case(&k.key) && m.control == has("ctrl") && m.alt == has("alt") && m.shift == has("shift") && m.platform == (has("cmd") || has("super"))
}

/// A key press as a hotkey string (`ctrl-shift-f`); None for a lone modifier.
pub fn of_keystroke(k: &Keystroke) -> Option<String> {
    if k.is_modifier_key() || k.key.is_empty() {
        return None;
    }
    let m = &k.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if m.platform {
        parts.push("super");
    }
    let key = k.key.to_lowercase();
    Some(if parts.is_empty() { key } else { format!("{}-{key}", parts.join("-")) })
}

/// The command whose hotkey is being recorded in Settings → Shortcuts.
#[derive(Default)]
struct Recording(Option<String>);
impl Global for Recording {}

fn recording(cx: &App) -> Option<String> {
    cx.try_global::<Recording>().and_then(|r| r.0.clone())
}

/// Runs commands from their hotkeys (and records new hotkeys). Installed once at start-up.
pub fn install(cx: &mut App) {
    cx.set_global(Recording::default());
    cx.intercept_keystrokes(|ev, window, cx| {
        if let Some(id) = recording(cx) {
            let k = &ev.keystroke;
            if k.key == "escape" && !k.modifiers.modified() {
                cx.global_mut::<Recording>().0 = None;
            } else if let Some(h) = of_keystroke(k) {
                let mut keys = cx.try_global::<PluginHost>().and_then(|p| p.reg.commands.iter().find(|(_, c)| c.id == id).map(|(_, c)| p.hotkeys_of(c))).unwrap_or_default();
                if !keys.contains(&h) {
                    keys.push(h);
                }
                cx.global_mut::<Recording>().0 = None;
                PluginHost::set_hotkeys(cx, &id, Some(keys));
            } else {
                return; // a modifier on its own: keep waiting
            }
            cx.refresh_windows();
            cx.stop_propagation();
            return;
        }
        // dialogs (settings, pickers) keep their keys
        if window.has_active_dialog(cx) {
            if look_up(&ev.keystroke, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // Esc closes a sidebar lying over the note, wherever the focus is; a menu opened from it
        // closes first
        if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() && !window.context_stack().iter().any(|c| c.contains("PopupMenu")) {
            let closed = crate::plugins::WorkspaceHandle::current(cx).is_some_and(|w| w.0.update(cx, |ws, cx| ws.close_overlay(cx)).unwrap_or(false));
            if closed {
                cx.stop_propagation();
                return;
            }
        }
        let Some(cmd) = cx.try_global::<PluginHost>().and_then(|h| h.command_for(&ev.keystroke)) else { return };
        cx.stop_propagation();
        log::debug!("command {} from its hotkey", cmd.id);
        let editor = crate::plugins::WorkspaceHandle::current(cx).and_then(|w| w.active_editor(cx));
        let run = cmd.run.clone();
        window.defer(cx, move |window, cx| run_action(&run, editor, window, cx));
    })
    .detach();
}

/// The box on the Shortcuts page where pressing a shortcut looks it up.
struct LookUp(WeakEntity<InputState>);
impl Global for LookUp {}

/// Pressing a shortcut while `input` has the focus writes the shortcut into it.
pub fn look_up_in(input: Entity<InputState>, cx: &mut App) {
    cx.set_global(LookUp(input.downgrade()));
}

/// Whether the key press is a shortcut, not one that types or edits text.
fn is_shortcut(k: &Keystroke) -> bool {
    let m = &k.modifiers;
    let edits = m.control && !m.alt && !m.shift && matches!(k.key.as_str(), "a" | "c" | "v" | "x" | "z" | "backspace" | "delete" | "left" | "right");
    let function = k.key.len() > 1 && k.key.starts_with('f') && k.key[1..].parse::<u8>().is_ok();
    (m.control || m.alt || m.platform || function) && !edits
}

fn look_up(k: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some(input) = cx.try_global::<LookUp>().and_then(|l| l.0.upgrade()) else { return false };
    if !is_shortcut(k) || !input.read(cx).focus_handle(cx).is_focused(window) {
        return false;
    }
    let Some(keys) = of_keystroke(k) else { return false };
    input.update(cx, |input, cx| input.set_value(hotkey_label(&keys), window, cx));
    true
}

/// The app's own commands about notes; its others are listed under View.
const NOTE_COMMANDS: &[&str] = &["app:new-note", "app:save", "app:rename-file", "app:delete-file", "app:reveal-file", "app:go-back", "app:go-forward", "app:create-vault", "app:open-folder-as-vault", "app:open-folder", "app:open-vault-manager"];

/// The heading a command is listed under.
fn group_of(plugin: &str, id: &str, host: &PluginHost) -> String {
    match host.plugin_name(plugin) {
        Some(_) if plugin == crate::plugins::editing_toolbar::ID => "Formatting".into(),
        Some(name) => name.into(),
        None if NOTE_COMMANDS.contains(&id) => "Notes".into(),
        None => "View".into(),
    }
}

/// Whether `find` (a part of the name, or a shortcut such as "Ctrl+E") means this command.
fn found(find: &str, name: &str, keys: &[String]) -> bool {
    let find = find.trim().to_lowercase();
    let by_key = |k: &String| {
        let label = hotkey_label(k).to_lowercase();
        label == find || (find.ends_with('+') && label.starts_with(&find)) || label.split('+').any(|part| part == find)
    };
    find.split_whitespace().all(|w| name.to_lowercase().contains(w)) || keys.iter().any(by_key)
}

/// Settings → Shortcuts: every command that `find` matches, with its shortcuts.
pub fn settings_groups(find: &str, cx: &App) -> Vec<Group> {
    let Some(host) = cx.try_global::<PluginHost>() else { return Vec::new() };
    let mut groups: Vec<(String, Vec<(String, String)>)> = ["Notes", "View", "Formatting"].map(|g| (g.to_string(), Vec::new())).to_vec();
    for (plugin, c) in &host.reg.commands {
        let group = group_of(plugin, &c.id, host);
        if !found(find, &format!("{group} {}", c.name), &host.hotkeys_of(c)) {
            continue;
        }
        let at = groups.iter().position(|g| g.0 == group).unwrap_or_else(|| {
            groups.push((group, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.push((c.id.clone(), c.name.clone()));
    }
    groups[3..].sort_by_key(|g| g.0.to_lowercase());
    let item = |group: &str, (id, name): (String, String)| {
        let words: [SharedString; 3] = [name.clone().into(), group.to_string().into(), "shortcut hotkey keys".into()];
        Item::custom(words, move |_, _, cx| row(&id, &name, cx))
    };
    groups.into_iter().filter(|g| !g.1.is_empty()).map(|(title, cmds)| Group::new(title.clone(), cmds.into_iter().map(|c| item(&title, c)).collect())).collect()
}

fn row(id: &str, name: &str, cx: &App) -> AnyElement {
    let Some(host) = cx.try_global::<PluginHost>() else { return div().into_any_element() };
    let Some(cmd) = host.reg.commands.iter().map(|(_, c)| c).find(|c| c.id == id) else { return div().into_any_element() };
    let keys = host.hotkeys_of(cmd);
    let overridden = host.hotkey_overridden(id);
    let theme = cx.theme();
    // other commands with the same shortcut
    let clashes: Vec<String> = keys
        .iter()
        .flat_map(|k| host.reg.commands.iter().filter(move |(_, c)| c.id != cmd.id && host.hotkeys_of(c).contains(k)).map(|(_, c)| c.name.clone()))
        .collect();
    let rec = recording(cx).as_deref() == Some(id);
    let id: Rc<str> = id.into();
    let small = |key: String, icon: IconName| crate::ui::icon_button(SharedString::from(key), Icon::new(icon).small()).h(r(28.));
    let chips = keys.iter().enumerate().map(|(i, k)| {
        let (id, k2) = (id.clone(), k.clone());
        let label = hotkey_label(k);
        h_flex()
            .h(r(24.))
            .pl(r(8.))
            .rounded(crate::ui::p(cx, 5.))
            .border_1()
            .border_color(theme.input)
            .text_size(r(13.))
            .text_color(theme.muted_foreground)
            .child(label.clone())
            .child(Button::new(SharedString::from(format!("rm-{id}-{i}"))).ghost().icon(Icon::new(IconName::X).xsmall()).w(r(20.)).h(r(20.)).tooltip(format!("Remove {label}")).on_click(move |_, _, cx| {
                let keys: Vec<String> = cx.global::<PluginHost>().reg.commands.iter().find(|(_, c)| *c.id == *id).map(|(_, c)| cx.global::<PluginHost>().hotkeys_of(c)).unwrap_or_default();
                PluginHost::set_hotkeys(cx, &id, Some(keys.into_iter().filter(|x| *x != k2).collect()));
            }))
    });
    let (id_rec, id_reset) = (id.clone(), id.clone());
    let add = if rec {
        div().text_size(r(13.)).text_color(theme.link).child("Press the keys, or Esc").into_any_element()
    } else {
        small(format!("rec-{id}"), IconName::Plus)
            .tooltip(format!("Add a shortcut for {name}"))
            .on_click(move |_, _, cx| {
                cx.global_mut::<Recording>().0 = Some(id_rec.to_string());
                cx.refresh_windows();
            })
            .into_any_element()
    };
    let reset = overridden.then(|| small(format!("reset-{id}"), IconName::RotateCcw).tooltip("Reset to default").on_click(move |_, _, cx| PluginHost::set_hotkeys(cx, &id_reset, None)));
    h_flex()
        .w_full()
        .py(r(5.))
        .gap(r(24.))
        .border_b_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_size(r(14.)).child(name.to_string()))
                .when(!clashes.is_empty(), |d| d.child(div().text_size(r(12.)).text_color(theme.danger).child(format!("Same shortcut as: {}", clashes.join(", "))))),
        )
        .child(
            div()
                .relative()
                .w(r(crate::settings_row::FIELD))
                .flex_none()
                .child(h_flex().w_full().flex_wrap().justify_end().gap(r(4.)).children(chips).children(reset).child(add))
                .children(crate::script::probe(move || format!("hotkeys:{id}:field"), cx)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{found, is_shortcut, matches, of_keystroke};
    use gpui_kit::Keystroke;

    #[test]
    fn hotkey_strings_round_trip() {
        for h in ["ctrl-shift-f", "f2", "ctrl-,", "alt-super-k", "ctrl-tab"] {
            let k = Keystroke::parse(h).unwrap();
            assert!(matches(h, &k), "{h}");
            let back = of_keystroke(&k).unwrap();
            assert!(matches(&back, &k), "{h} -> {back}");
        }
        assert!(matches("shift-ctrl-f", &Keystroke::parse("ctrl-shift-f").unwrap()), "order doesn't matter");
        assert!(!matches("ctrl-f", &Keystroke::parse("ctrl-shift-f").unwrap()));
        assert_eq!(of_keystroke(&Keystroke::parse("shift").unwrap()), None);
    }
    #[test]
    fn commands_are_found_by_name_or_keys() {
        let keys = vec!["ctrl-e".to_string()];
        for find in ["", "reading", "toggle view", "Ctrl+E", "ctrl+", "e"] {
            assert!(found(find, "View Toggle reading view", &keys), "{find}");
        }
        for find in ["Ctrl+Enter", "ctrl+shift+e", "writing"] {
            assert!(!found(find, "View Toggle reading view", &keys), "{find}");
        }
    }

    #[test]
    fn typing_and_editing_keys_are_not_looked_up() {
        let is = |k: &'static str| is_shortcut(&Keystroke::parse(k).unwrap());
        assert!(is("ctrl-e") && is("alt-left") && is("f11") && is("ctrl-shift-z"));
        assert!(!is("f") && !is("shift-a") && !is("ctrl-v") && !is("escape") && !is("ctrl-backspace"));
    }

    #[test]
    fn the_minus_key() {
        for h in ["-", "ctrl--", "ctrl-shift--"] {
            let k = Keystroke::parse(h).unwrap();
            assert_eq!(k.key, "-", "{h}");
            assert!(matches(h, &k), "{h}");
            assert_eq!(of_keystroke(&k).as_deref(), Some(h));
        }
        let k = Keystroke::parse("ctrl--").unwrap();
        assert!(!matches("-", &k) && !matches("ctrl-shift--", &k) && !matches("ctrl", &k) && !matches("", &k));
    }
}
