//! The vault-wide file watcher: turns filesystem events into the vault-relative
//! paths that changed, without any window, so the workspace only decides what to reload.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use notify::event::{EventKind, ModifyKind};
use notify::Watcher as _;

/// Whether an event is a real change. Access events (open/read/close) and metadata changes are
/// not: re-indexing reads files and listing folders opens them, so reacting to those would
/// re-trigger itself forever (this caused ~1 s UI stalls every second).
pub fn is_relevant(kind: &EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) => true,
        EventKind::Modify(ModifyKind::Metadata(_)) => false,
        EventKind::Modify(_) => true,
        EventKind::Access(_) | EventKind::Other | EventKind::Any => false,
    }
}

/// The vault-relative path (with `/`) of a changed file, or `None` for paths the app ignores:
/// outside the vault, the vault itself, dot-folders (`.obsidian`, `.tephra`, `.stfolder`…)
/// and the app's own temporary save files.
pub fn vault_relative(root: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
    if rel.is_empty() || rel.split('/').any(|c| c.starts_with('.')) || rel.contains(".tephra-tmp-") {
        return None;
    }
    Some(rel)
}

/// Watches a vault recursively. Changed paths queue up until [`VaultWatcher::drain`] collects
/// them, so a burst of events (a Syncthing pull, a save's write and rename) becomes one batch.
pub struct VaultWatcher {
    root: PathBuf,
    rx: mpsc::Receiver<PathBuf>,
    _watcher: notify::RecommendedWatcher,
}

impl VaultWatcher {
    pub fn new(root: &Path) -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let ev = match res {
                Ok(ev) => ev,
                Err(e) => return log::warn!("file watcher: {e}"),
            };
            if !is_relevant(&ev.kind) {
                return;
            }
            if std::env::var_os("TEPHRA_TIMING").is_some() {
                eprintln!("EVENT {:?} {:?}", ev.kind, ev.paths.first().and_then(|p| p.file_name()));
            }
            for p in ev.paths.into_iter().filter(|p| !crate::logging::is_log(p)) {
                let _ = tx.send(p);
            }
        })?;
        w.watch(root, notify::RecursiveMode::Recursive)?;
        Ok(Self { root: root.to_path_buf(), rx, _watcher: w })
    }

    /// The vault-relative paths changed since the last call, each once, in the order first seen.
    pub fn drain(&self) -> Vec<String> {
        let mut changed: Vec<String> = Vec::new();
        while let Ok(p) = self.rx.try_recv() {
            if let Some(rel) = vault_relative(&self.root, &p) {
                if !changed.contains(&rel) {
                    changed.push(rel);
                }
            }
        }
        changed
    }
}

/// Watches single files that lie outside the vault (notes opened from the command line), so
/// changes other apps make to them reach their tabs as vault notes' changes do. Each file's
/// folder is watched non-recursively (an atomic save by another editor replaces the file, which a
/// watch on the file itself would lose); events for anything but the files themselves are dropped.
pub struct FileWatcher {
    rx: mpsc::Receiver<PathBuf>,
    watcher: std::cell::RefCell<notify::RecommendedWatcher>,
    files: std::cell::RefCell<Vec<PathBuf>>,
    dirs: std::cell::RefCell<Vec<PathBuf>>,
    /// Files whose watch has just begun. A change between reading a file and watching it raises
    /// no event, so each is reported once for its tab to compare with the disk.
    unchecked: std::cell::RefCell<Vec<PathBuf>>,
}

impl FileWatcher {
    pub fn new() -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let ev = match res {
                Ok(ev) => ev,
                Err(e) => return log::warn!("file watcher: {e}"),
            };
            if is_relevant(&ev.kind) {
                for p in ev.paths {
                    let _ = tx.send(p);
                }
            }
        })?;
        Ok(Self { rx, watcher: std::cell::RefCell::new(w), files: Default::default(), dirs: Default::default(), unchecked: Default::default() })
    }

    /// Watches exactly these files from now on (folders no longer needed are let go).
    pub fn set_files(&self, files: &[PathBuf]) {
        if *self.files.borrow() == files {
            return;
        }
        let mut dirs: Vec<PathBuf> = files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)).collect();
        dirs.sort();
        dirs.dedup();
        let mut w = self.watcher.borrow_mut();
        let mut watched = self.dirs.borrow_mut();
        for d in watched.iter().filter(|d| !dirs.contains(d)) {
            let _ = w.unwatch(d);
        }
        // a folder that can't be watched just means no live reload for that file
        watched.retain(|d| dirs.contains(d));
        for d in dirs {
            if watched.contains(&d) {
                continue;
            }
            match w.watch(&d, notify::RecursiveMode::NonRecursive) {
                Ok(()) => watched.push(d),
                Err(e) => log::warn!("could not watch {}: {e}", d.display()),
            }
        }
        let old = self.files.replace(files.to_vec());
        self.unchecked.borrow_mut().extend(files.iter().filter(|f| !old.contains(f)).cloned());
    }

    /// The watched files that changed since the last call, or may have before their watch began,
    /// each once.
    pub fn drain(&self) -> Vec<PathBuf> {
        let files = self.files.borrow();
        let mut changed = self.unchecked.take();
        changed.retain(|p| files.contains(p));
        while let Ok(p) = self.rx.try_recv() {
            if files.contains(&p) && !changed.contains(&p) {
                changed.push(p);
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode};
    use tephra_core::index::VaultIndex;
    use std::time::{Duration, Instant};

    fn vault(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ol-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        std::fs::create_dir_all(root.join("Courses/Theory")).unwrap();
        std::fs::write(root.join("A.md"), "# A\n[[B]]\n").unwrap();
        std::fs::write(root.join("Courses/Theory/Graphs.md"), "# Graphs\n").unwrap();
        root
    }

    /// Collects batches until `done` holds for everything seen so far, or fails after 5 s.
    fn wait_for(w: &VaultWatcher, done: impl Fn(&[String]) -> bool) -> Vec<String> {
        let start = Instant::now();
        let mut seen = Vec::new();
        loop {
            for r in w.drain() {
                if !seen.contains(&r) {
                    seen.push(r);
                }
            }
            if done(&seen) {
                return seen;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "watcher saw only {seen:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Lets the events of anything done so far arrive, then returns them.
    fn settle(w: &VaultWatcher) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(300));
        w.drain()
    }

    #[test]
    fn only_real_changes_are_relevant() {
        assert!(is_relevant(&EventKind::Create(CreateKind::File)));
        assert!(is_relevant(&EventKind::Remove(RemoveKind::File)));
        assert!(is_relevant(&EventKind::Modify(ModifyKind::Data(DataChange::Content))));
        assert!(is_relevant(&EventKind::Modify(ModifyKind::Name(RenameMode::Both))));
        assert!(!is_relevant(&EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime))));
        assert!(!is_relevant(&EventKind::Access(AccessKind::Read)));
        assert!(!is_relevant(&EventKind::Other));
        assert!(!is_relevant(&EventKind::Any));
    }

    #[test]
    fn paths_are_vault_relative_and_skip_hidden_and_temp_files() {
        let root = Path::new("/v/Notes");
        assert_eq!(vault_relative(root, &root.join("Courses/Graphs.md")).as_deref(), Some("Courses/Graphs.md"));
        assert_eq!(vault_relative(root, &root.join("Images/Pasted image 20250101.png")).as_deref(), Some("Images/Pasted image 20250101.png"));
        assert_eq!(vault_relative(root, &root.join("A.sync-conflict-20251010-120000-ABC.md")).as_deref(), Some("A.sync-conflict-20251010-120000-ABC.md"));
        assert_eq!(vault_relative(root, root), None);
        assert_eq!(vault_relative(root, Path::new("/v/other/A.md")), None);
        assert_eq!(vault_relative(root, &root.join(".obsidian/app.json")), None);
        assert_eq!(vault_relative(root, &root.join(".tephra/plugins/x.json")), None);
        assert_eq!(vault_relative(root, &root.join("Courses/.stversions/A.md")), None);
        assert_eq!(vault_relative(root, &root.join("Courses/.A.md.tephra-tmp-123")), None);
        assert_eq!(vault_relative(root, &root.join("Courses/A.md.tephra-tmp-123")), None, "hidden or not");
    }

    #[test]
    fn reports_creates_edits_renames_and_deletes_once_each() {
        let root = vault("ops");
        let w = VaultWatcher::new(&root).unwrap();

        std::fs::write(root.join("Courses/Theory/New.md"), "new").unwrap();
        std::fs::write(root.join("A.md"), "# A\nchanged\n").unwrap();
        std::fs::write(root.join("A.md"), "# A\nchanged twice\n").unwrap();
        let seen = wait_for(&w, |s| s.iter().any(|r| r == "A.md") && s.iter().any(|r| r == "Courses/Theory/New.md"));
        assert_eq!(seen.iter().filter(|r| *r == "A.md").count(), 1, "{seen:?}");

        std::fs::rename(root.join("Courses/Theory/Graphs.md"), root.join("Courses/Renamed.md")).unwrap();
        wait_for(&w, |s| s.iter().any(|r| r == "Courses/Theory/Graphs.md") && s.iter().any(|r| r == "Courses/Renamed.md"));

        std::fs::remove_file(root.join("Courses/Theory/New.md")).unwrap();
        wait_for(&w, |s| s.iter().any(|r| r == "Courses/Theory/New.md"));

        // A folder arriving with a file in it (Syncthing, a move into the vault): the file can
        // land before the new folder is watched, so the folder itself is reported, and
        // `refresh_batch` indexes what it contains.
        let mut idx = VaultIndex::build(&root);
        std::fs::create_dir_all(root.join("Nuovo corso")).unwrap();
        std::fs::write(root.join("Nuovo corso/Lezione 1.md"), "x").unwrap();
        let batch = wait_for(&w, |s| s.iter().any(|r| r == "Nuovo corso" || r == "Nuovo corso/Lezione 1.md"));
        idx.refresh_batch(&batch);
        assert!(idx.contains("Nuovo corso/Lezione 1.md"));
        // and the new folder is watched from then on
        settle(&w);
        std::fs::write(root.join("Nuovo corso/Lezione 2.md"), "y").unwrap();
        wait_for(&w, |s| s.iter().any(|r| r == "Nuovo corso/Lezione 2.md"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_reads_hidden_folders_and_own_temp_files() {
        let root = vault("quiet");
        let w = VaultWatcher::new(&root).unwrap();
        settle(&w);

        // reading and listing (what re-indexing does) must not re-trigger the watcher
        let _ = std::fs::read_to_string(root.join("A.md")).unwrap();
        let _ = std::fs::read_dir(root.join("Courses")).unwrap().count();
        let _ = VaultIndex::build(&root);
        // Obsidian's and the app's config, Syncthing's folders, the app's atomic-save temp file
        std::fs::write(root.join(".obsidian/workspace.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join(".stfolder")).unwrap();
        std::fs::write(root.join("Courses/.A.md.tephra-tmp-1"), "x").unwrap();
        assert_eq!(settle(&w), Vec::<String>::new());

        // still alive afterwards
        std::fs::write(root.join("A.md"), "dopo").unwrap();
        wait_for(&w, |s| s == ["A.md"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The workspace's path: watcher batches feed `refresh_batch`, which updates the index
    /// incrementally (an outside edit from Syncthing, a new note, a deleted one).
    #[test]
    fn batches_keep_the_index_current() {
        let root = vault("index");
        let mut idx = VaultIndex::build(&root);
        assert_eq!(idx.resolve("B", "A.md"), None);
        let w = VaultWatcher::new(&root).unwrap();

        std::fs::write(root.join("B.md"), "# B\n").unwrap();
        std::fs::write(root.join("A.md"), "# A\n[[B]] #new\n").unwrap();
        std::fs::remove_file(root.join("Courses/Theory/Graphs.md")).unwrap();
        let batch = wait_for(&w, |s| s.len() >= 3);
        idx.refresh_batch(&batch);

        assert_eq!(idx.resolve("B", "A.md").as_deref(), Some("B.md"));
        assert_eq!(idx.text("A.md"), Some("# A\n[[B]] #new\n"));
        assert_eq!(idx.backlinks("B.md").len(), 1);
        assert!(idx.tags().iter().any(|(t, _)| t == "new"));
        assert!(!idx.contains("Courses/Theory/Graphs.md"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_watcher_reports_only_its_files() {
        let dir = vault("outside-file");
        let (a, b) = (dir.join("a.md"), dir.join("b.md"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let w = FileWatcher::new().unwrap();
        w.set_files(&[a.clone()]);
        assert_eq!(w.drain(), vec![a.clone()], "may have changed before it was watched");
        w.set_files(&[a.clone()]);
        assert!(w.drain().is_empty(), "already watched");
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(&b, "b2").unwrap();
        // another editor's atomic save: a temp file renamed over the watched one
        std::fs::write(dir.join("a.md.tmp"), "a2").unwrap();
        std::fs::rename(dir.join("a.md.tmp"), &a).unwrap();
        let t = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(50));
            got = w.drain();
        }
        assert_eq!(got, vec![a.clone()], "only the watched file, once");
        w.set_files(&[]);
        std::fs::write(&a, "a3").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(w.drain().is_empty(), "no longer watched");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
