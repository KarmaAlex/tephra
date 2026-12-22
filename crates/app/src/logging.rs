//! The app's log: `logs/latest.log` in the app's per-user folder (`vaults::config_dir`), one file
//! per session. Starting the app renames the previous session's file after the time it began
//! (`2026-12-15_14-36-01.log`) and deletes the oldest past [`Config::keep`] of them. Several
//! windows are several processes: an earlier one keeps writing to its file after the rename.
//! Lines also go to stderr.
//!
//! The level and the number of past logs are per user, not per vault: logging starts before a
//! vault is open. They are saved in `settings.json` next to `logs/` and changed in
//! Settings → Advanced. `TEPHRA_LOG_LEVEL=error|warn|info|debug` overrides the level for one run;
//! `TEPHRA_LOG=<file>` writes to that file instead, without rotation. Scripted runs and the
//! benchmark write no log file unless one of `TEPHRA_LOG` and `TEPHRA_CONFIG_DIR` is set.
//!
//! What may be logged: file names and paths, command, plugin and setting names, counts, timings
//! and I/O errors. Never note text, search queries, link URLs, setting values or the messages of
//! parsers and scripts that quote their input.
//!
//! - `error`: something failed (a save, a window, a panic)
//! - `warn`: something is off but handled (a conflict, an unreadable settings file)
//! - `info`: the session and its milestones (vaults and notes opened, closed, renamed…)
//! - `debug`: what happens in between (saves, file changes, commands, timings)

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use chrono::NaiveDateTime;
use log::LevelFilter;
use serde_json::{json, Value};

const LATEST: &str = "latest.log";
/// Name of a past log (without `.log`) and the start of each line; both are 19 characters long.
const NAME_TIME: &str = "%Y-%m-%d_%H-%M-%S";
const LINE_TIME: &str = "%Y-%m-%d %H:%M:%S";
const TIME_LEN: usize = 19;

pub const MIN_KEEP: usize = 1;
pub const MAX_KEEP: usize = 30;
const DEFAULT_KEEP: usize = 5;

/// (id, label, level) of every level offered, least verbose first.
pub const LEVELS: [(&str, &str, LevelFilter); 4] = [
    ("error", "Errors", LevelFilter::Error),
    ("warn", "Warnings", LevelFilter::Warn),
    ("info", "Info", LevelFilter::Info),
    ("debug", "Debug", LevelFilter::Debug),
];
const DEFAULT_LEVEL: LevelFilter = LevelFilter::Info;

/// The saved settings.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Config {
    level: LevelFilter,
    /// How many past logs are kept besides `latest.log`.
    keep: usize,
}

impl Config {
    fn parse(v: &Value) -> Self {
        Config {
            level: v.get("logLevel").and_then(Value::as_str).and_then(parse_level).unwrap_or(DEFAULT_LEVEL),
            keep: v.get("logsKept").and_then(Value::as_u64).map_or(DEFAULT_KEEP, |n| (n as usize).clamp(MIN_KEEP, MAX_KEEP)),
        }
    }
}

fn parse_level(id: &str) -> Option<LevelFilter> {
    LEVELS.iter().find(|l| l.0.eq_ignore_ascii_case(id.trim())).map(|l| l.2)
}

fn level_id(level: LevelFilter) -> &'static str {
    LEVELS.iter().find(|l| l.2 == level).map_or("info", |l| l.0)
}

static KEEP: AtomicUsize = AtomicUsize::new(DEFAULT_KEEP);
/// The folder this session logs in (canonical).
static DIR: OnceLock<PathBuf> = OnceLock::new();

struct Logger {
    file: Option<Mutex<File>>,
}

/// Whether a message is logged at `max`. Dependencies are held to warnings, as their finer output
/// is noise here and can quote what they process (zbus prints whole D-Bus messages). Only the UI
/// and graphics crates may log info when debugging: which GPU and compositor are in use.
fn allowed(target: &str, level: log::Level, max: LevelFilter) -> bool {
    let krate = target.split("::").next().unwrap_or(target);
    let own = krate == "tephra" || krate == "tephra_core";
    let cap = if own || max < LevelFilter::Warn {
        max
    } else if max >= LevelFilter::Debug && ["gpui", "wgpu"].iter().any(|p| krate.starts_with(p)) {
        LevelFilter::Info
    } else {
        LevelFilter::Warn
    };
    level <= cap
}

fn line(level: log::Level, target: &str, message: std::fmt::Arguments) -> String {
    format!("{} {level:<5} {target}: {message}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"))
}

impl log::Log for Logger {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        allowed(meta.target(), meta.level(), log::max_level())
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = line(record.level(), record.target(), *record.args());
        // not eprint!, which panics when stderr is closed
        let _ = io::stderr().write_all(line.as_bytes());
        if let Some(Ok(mut f)) = self.file.as_ref().map(Mutex::lock) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// The logs folder (None: no log file in this run).
pub fn dir() -> Option<PathBuf> {
    crate::vaults::state_dir().map(|d| d.join("logs"))
}

/// Whether `path` is one of this app's logs. A vault can contain the logs folder, and reacting to
/// changes there would log them, changing the file again.
pub fn is_log(path: &Path) -> bool {
    DIR.get().is_some_and(|d| path.starts_with(d))
}

fn settings_file() -> Option<PathBuf> {
    crate::vaults::state_dir().map(|d| d.join("settings.json"))
}

/// The level in force.
pub fn level() -> &'static str {
    level_id(log::max_level())
}

/// Changes the level at once and saves it.
pub fn set_level(id: &str) {
    let Some(level) = parse_level(id) else { return };
    // written whatever the levels are, so the file shows where its verbosity changes
    log::set_max_level(LevelFilter::Info);
    log::info!("log level set to {}", level_id(level));
    log::set_max_level(level);
    save("logLevel", json!(level_id(level)));
}

/// How many past logs are kept.
pub fn keep() -> usize {
    KEEP.load(Ordering::Relaxed)
}

/// Changes and saves how many past logs are kept. Nothing is deleted before the next start: while
/// "12" is being typed, the value is 1 for a moment.
pub fn set_keep(n: usize) {
    let n = n.clamp(MIN_KEEP, MAX_KEEP);
    if KEEP.swap(n, Ordering::Relaxed) != n {
        save("logsKept", json!(n));
    }
}

/// Saves one setting; the file's other keys are kept.
fn save(key: &str, value: Value) {
    let Some(file) = settings_file() else { return };
    let mut all = crate::plugins::read_json(&file).filter(Value::is_object).unwrap_or_else(|| json!({}));
    all[key] = value;
    crate::plugins::write_or_log(&file, &serde_json::to_string_pretty(&all).unwrap_or_default());
}

/// When a log's session began: the time on its first line, else when it was last written.
fn started(log: &Path) -> NaiveDateTime {
    let first = || {
        let mut b = [0u8; TIME_LEN];
        File::open(log).ok()?.read_exact(&mut b).ok()?;
        NaiveDateTime::parse_from_str(std::str::from_utf8(&b).ok()?, LINE_TIME).ok()
    };
    let modified = || std::fs::metadata(log).and_then(|m| m.modified()).ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).naive_local());
    first().or_else(modified).unwrap_or_else(|| chrono::Local::now().naive_local())
}

/// Whether a file name is one this module gives to past logs (nothing else is ever deleted).
fn is_past_log(name: &str) -> bool {
    name.strip_suffix(".log").and_then(|s| s.get(..TIME_LEN)).is_some_and(|t| NaiveDateTime::parse_from_str(t, NAME_TIME).is_ok())
}

/// Renames `latest.log` after the time its session began.
fn archive(dir: &Path) -> io::Result<()> {
    let latest = dir.join(LATEST);
    if !latest.exists() {
        return Ok(());
    }
    let base = started(&latest).format(NAME_TIME).to_string();
    // sessions that began in the same second get a suffix
    let name = (0..).map(|n| if n == 0 { format!("{base}.log") } else { format!("{base}-{n}.log") }).find(|n| !dir.join(n).exists()).unwrap_or_default();
    match std::fs::rename(&latest, dir.join(name)) {
        // another window starting at the same time renamed it first
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Deletes the oldest past logs beyond `keep`.
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut past: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_past_log(n)).collect();
    // by name without the extension, so that "…-01" sorts before "…-01-1"
    past.sort_by(|a, b| a.trim_end_matches(".log").cmp(b.trim_end_matches(".log")));
    for name in past.iter().take(past.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Starts a fresh `latest.log` in `dir`.
fn rotate(dir: &Path, keep: usize) -> io::Result<File> {
    std::fs::create_dir_all(dir)?;
    let mut tries = 0;
    let file = loop {
        archive(dir)?;
        match OpenOptions::new().append(true).create_new(true).open(dir.join(LATEST)) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 10 => tries += 1,
            r => break r?,
        }
    };
    prune(dir, keep);
    Ok(file)
}

/// The system's name and version.
fn system() -> String {
    let mut s = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    if let Some(name) = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")) {
        s.push_str(&format!(", {}", name.trim_matches('"')));
    }
    for k in ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"] {
        if let Ok(v) = std::env::var(k) {
            s.push_str(&format!(", {v}"));
        }
    }
    s
}

/// The first lines of a log, the same at every level.
fn header(config: &Config) -> String {
    let mut vars: Vec<String> = std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()).filter(|k| k.starts_with("TEPHRA_")).collect();
    vars.sort();
    let build = if cfg!(debug_assertions) { "debug" } else { "release" };
    let mut lines = vec![
        format!("Tephra {} ({build} build), process {}", env!("CARGO_PKG_VERSION"), std::process::id()),
        format!("system: {}", system()),
        format!("log level: {}, past logs kept: {}", level_id(config.level), config.keep),
    ];
    if !vars.is_empty() {
        lines.push(format!("environment variables set: {}", vars.join(", ")));
    }
    lines.iter().map(|l| line(log::Level::Info, "tephra", format_args!("{l}"))).collect()
}

/// A panic message without what it may quote of a note: slicing panics print the character
/// (or the whole string) they were slicing, `unwrap` the error's value and `assert_eq!` both operands.
fn redact(message: &str) -> String {
    let mut s = message;
    let mut cut = false;
    for end in [" of `", "\n"] {
        if let Some(i) = s.find(end) {
            s = &s[..i];
            cut = true;
        }
    }
    let mut out = match (s.find('"'), s.rfind('"')) {
        (Some(a), Some(b)) if a < b => format!("{}\"…\"{}", &s[..a], &s[b + 1..]),
        (Some(a), _) => format!("{}\"…", &s[..a]),
        _ => s.to_string(),
    };
    // "it is inside 'è' (bytes 2..4)"
    if let (Some(a), Some(b)) = (out.find(" inside '"), out.rfind("' (bytes")) {
        if a < b {
            out.replace_range(a + " inside '".len()..b, "…");
        }
    }
    if cut {
        out.push_str(" …");
    }
    out
}

/// Installs the logger and a panic hook that logs the panic before the default report.
pub fn init() {
    let mut config = Config::parse(&settings_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null));
    KEEP.store(config.keep, Ordering::Relaxed);
    if let Ok(v) = std::env::var("TEPHRA_LOG_LEVEL") {
        // "trace" is as verbose as it gets here
        let env = if v.eq_ignore_ascii_case("trace") { Some(LevelFilter::Debug) } else { parse_level(&v) };
        config.level = env.unwrap_or(config.level);
    }
    let opened = match (std::env::var_os("TEPHRA_LOG").map(PathBuf::from), dir()) {
        (Some(p), _) => Some(p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| File::create(&p))),
        (None, Some(d)) => {
            let file = rotate(&d, config.keep);
            let _ = DIR.set(std::fs::canonicalize(&d).unwrap_or(d));
            Some(file)
        }
        (None, None) => None,
    };
    let (file, failed) = match opened {
        Some(Ok(mut f)) => {
            let _ = f.write_all(header(&config).as_bytes());
            (Some(Mutex::new(f)), None)
        }
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    if log::set_boxed_logger(Box::new(Logger { file })).is_ok() {
        log::set_max_level(config.level);
    }
    if let Some(e) = failed {
        log::warn!("no log file: {e}");
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str)).unwrap_or("(no message)");
        let at = info.location().map(|l| l.to_string()).unwrap_or_default();
        log::error!("panic at {at}: {}\n{}", redact(message), std::backtrace::Backtrace::force_capture());
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tephra-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn rotation_names_logs_by_start_and_keeps_the_newest() {
        let dir = tmpdir("rotate");
        for day in 1..=8 {
            let mut f = rotate(&dir, 5).unwrap();
            writeln!(f, "2026-01-{day:02} 10:00:00.000 INFO  tephra: x").unwrap();
        }
        assert_eq!(
            names(&dir),
            ["2026-01-03_10-00-00.log", "2026-01-04_10-00-00.log", "2026-01-05_10-00-00.log", "2026-01-06_10-00-00.log", "2026-01-07_10-00-00.log", "latest.log"]
        );
        assert!(std::fs::read_to_string(dir.join(LATEST)).unwrap().starts_with("2026-01-08"));
        // a lower number takes effect at the next start
        rotate(&dir, 1).unwrap();
        assert_eq!(names(&dir), ["2026-01-08_10-00-00.log", "latest.log"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_keeps_same_second_sessions_and_foreign_files() {
        let dir = tmpdir("same");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.log"), "mine").unwrap();
        for i in 0..4 {
            let mut f = rotate(&dir, 2).unwrap();
            writeln!(f, "2026-01-01 10:00:00.000 INFO  tephra: {i}").unwrap();
        }
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!(read("notes.log"), "mine");
        assert_eq!(names(&dir).len(), 4, "{:?}", names(&dir));
        assert!(read(LATEST).ends_with("3\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_open_log_survives_the_rename() {
        let dir = tmpdir("open");
        let mut first = rotate(&dir, 5).unwrap();
        writeln!(first, "2026-01-01 10:00:00.000 a").unwrap();
        rotate(&dir, 5).unwrap();
        writeln!(first, "b").unwrap();
        assert!(std::fs::read_to_string(dir.join("2026-01-01_10-00-00.log")).unwrap().ends_with("b\n"));
        assert_eq!(std::fs::read_to_string(dir.join(LATEST)).unwrap(), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_parse_with_defaults_and_bounds() {
        let c = |v: Value| Config::parse(&v);
        assert_eq!(c(Value::Null), Config { level: LevelFilter::Info, keep: 5 });
        assert_eq!(c(json!({ "logLevel": "debug", "logsKept": 12 })), Config { level: LevelFilter::Debug, keep: 12 });
        assert_eq!(c(json!({ "logLevel": "loud", "logsKept": 0 })), Config { level: LevelFilter::Info, keep: MIN_KEEP });
        assert_eq!(c(json!({ "logsKept": 99 })).keep, MAX_KEEP);
    }

    #[test]
    fn dependencies_are_quieter() {
        assert!(allowed("tephra::workspace", Level::Debug, LevelFilter::Debug));
        assert!(!allowed("tephra::workspace", Level::Debug, LevelFilter::Info));
        assert!(allowed("gpui::window", Level::Warn, LevelFilter::Info));
        assert!(!allowed("gpui::window", Level::Info, LevelFilter::Info));
        assert!(allowed("gpui::window", Level::Info, LevelFilter::Debug));
        assert!(!allowed("gpui::window", Level::Debug, LevelFilter::Debug));
        assert!(!allowed("zbus::connection", Level::Info, LevelFilter::Debug));
        assert!(!allowed("gpui::window", Level::Warn, LevelFilter::Error));
    }

    #[test]
    fn panic_messages_lose_quoted_text() {
        let panic_of = |f: fn()| *std::panic::catch_unwind(f).unwrap_err().downcast::<String>().unwrap();
        let sliced = panic_of(|| {
            let s = String::from("sècret\nnote");
            let _ = &s[..std::hint::black_box(2)];
        });
        let r = redact(&sliced);
        assert!(r.contains("byte index 2") && !r.contains("cret") && !r.contains('è'), "{r}");
        assert_eq!(redact("range end index 9 out of bounds of `a `secret`\nnote`"), "range end index 9 out of bounds …");
        let unwrapped = panic_of(|| Err::<(), _>("secret \"note\"".to_string()).unwrap());
        assert!(!redact(&unwrapped).contains("secret") && !redact(&unwrapped).contains("note"));
        let compared = panic_of(|| assert_eq!("secret", "note"));
        assert!(!redact(&compared).contains("secret"));
        assert_eq!(redact("index out of bounds: the len is 3 but the index is 5"), "index out of bounds: the len is 3 but the index is 5");
    }
}
