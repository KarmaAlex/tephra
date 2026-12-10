//! Core (non-plugin) settings, saved in `<vault>/.tephra/app.json`. Unknown keys are kept.

use std::path::PathBuf;

use gpui_kit::*;
use serde_json::{Map, Value};

pub struct AppSettings {
    values: Map<String, Value>,
    path: Option<PathBuf>,
}

impl Global for AppSettings {}

/// (key, label, description, default) of every boolean core setting.
pub const TOGGLES: &[(&str, &str, &str, bool)] = &[
    ("autoPairBrackets", "Auto-pair brackets", "Typing ( [ { \" or ` also types the closing half, with the caret in between.", true),
    ("centerDisplayMath", "Centre display math", "Draw $$…$$ formulas centred, as Obsidian does (off: aligned left).", false),
];

impl AppSettings {
    pub fn init(cx: &mut App, vault_root: &std::path::Path) {
        let path = vault_root.join(".tephra/app.json");
        let values = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        cx.set_global(AppSettings { values, path: Some(path) });
    }

    pub fn flag(cx: &App, key: &str) -> bool {
        let default = TOGGLES.iter().find(|t| t.0 == key).is_some_and(|t| t.3);
        cx.try_global::<AppSettings>().and_then(|s| s.values.get(key)).and_then(Value::as_bool).unwrap_or(default)
    }

    /// A stored value (None: not set).
    pub fn value(cx: &App, key: &str) -> Option<Value> {
        cx.try_global::<AppSettings>().and_then(|s| s.values.get(key)).cloned()
    }

    pub fn set(cx: &mut App, key: &str, value: Value) {
        let s = cx.global_mut::<AppSettings>();
        s.values.insert(key.to_string(), value);
        if let Some(p) = &s.path {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let tmp = p.with_extension("json.tephra-tmp");
            if std::fs::write(&tmp, serde_json::to_string_pretty(&s.values).unwrap_or_default()).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
        cx.refresh_windows();
    }
}

/// Key of the app's attachment folder setting (Obsidian's `attachmentFolderPath` syntax). Unset:
/// the vault's `.obsidian/app.json` value applies.
pub const ATTACHMENT_FOLDER: &str = "attachmentFolderPath";

pub fn attachment_folder(cx: &App) -> Option<String> {
    AppSettings::value(cx, ATTACHMENT_FOLDER).and_then(|v| v.as_str().map(str::to_string))
}

/// Where new attachments go, as the settings page offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentMode {
    VaultFolder,
    NoteFolder,
    Folder,
    Subfolder,
}

impl AttachmentMode {
    pub const ALL: [(AttachmentMode, &'static str, &'static str); 4] = [
        (AttachmentMode::VaultFolder, "vault", "Vault folder"),
        (AttachmentMode::NoteFolder, "note", "Same folder as current file"),
        (AttachmentMode::Folder, "folder", "In the folder specified below"),
        (AttachmentMode::Subfolder, "subfolder", "In subfolder under current folder"),
    ];

    /// The mode and folder name of a setting value.
    pub fn parse(v: &str) -> (AttachmentMode, String) {
        let v = v.trim();
        match v {
            "" | "/" => (AttachmentMode::VaultFolder, String::new()),
            "." | "./" => (AttachmentMode::NoteFolder, String::new()),
            _ => match v.strip_prefix("./") {
                Some(sub) => (AttachmentMode::Subfolder, sub.trim_matches('/').to_string()),
                None => (AttachmentMode::Folder, v.trim_matches('/').to_string()),
            },
        }
    }

    /// The setting value for a mode and folder name.
    pub fn value(self, folder: &str) -> String {
        let folder = folder.trim().trim_matches('/');
        let folder = if folder.is_empty() { "attachments" } else { folder };
        match self {
            AttachmentMode::VaultFolder => "/".into(),
            AttachmentMode::NoteFolder => "./".into(),
            AttachmentMode::Folder => folder.into(),
            AttachmentMode::Subfolder => format!("./{folder}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AttachmentMode as M;

    #[test]
    fn attachment_setting_round_trips() {
        for v in ["/", "./", "Images", "./assets", "a/b"] {
            let (m, f) = M::parse(v);
            assert_eq!(m.value(&f), v, "{v}");
        }
        assert_eq!(M::parse(""), (M::VaultFolder, String::new()));
        assert_eq!(M::Folder.value(""), "attachments", "a folder mode always names a folder");
        assert_eq!(M::Subfolder.value("/x/"), "./x");
    }
}
