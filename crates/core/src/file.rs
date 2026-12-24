//! Loading and saving notes without ever clobbering a newer file on disk.
//!
//! The rule: a save only goes through if the bytes currently on disk are exactly the
//! bytes we loaded (or last saved). Otherwise the file changed underneath us (Syncthing,
//! another editor) and the caller gets [`SaveOutcome::Conflict`] instead.
//!
//! A byte order mark at the start of a file is not part of the note's text: reading takes it
//! off and saving puts it back. Everything that reads a note does it through [`load`] or
//! [`read_text`], so that byte offsets mean the same everywhere.

use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::Path;

use crate::links::composed;

const BOM: &str = "\u{feff}";

/// Fingerprint of a file's content as we last saw it.
#[derive(Clone, Copy, Debug)]
pub struct DiskState {
    pub len: u64,
    pub hash: u64,
    /// The file starts with a byte order mark that the note's text was given without.
    bom: bool,
}

/// Two states are equal when the bytes on disk are.
impl PartialEq for DiskState {
    fn eq(&self, other: &Self) -> bool {
        (self.len, self.hash) == (other.len, other.hash)
    }
}

impl Eq for DiskState {}

impl DiskState {
    pub fn of(bytes: &[u8]) -> Self {
        let mut h = DefaultHasher::new();
        bytes.hash(&mut h);
        Self { len: bytes.len() as u64, hash: h.finish(), bom: bytes.starts_with(BOM.as_bytes()) }
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub text: String,
    pub disk: DiskState,
}

/// Reads a note. Non-UTF-8 files are an `InvalidData` error (the caller opens them read-only).
pub fn load(path: &Path) -> io::Result<Loaded> {
    let bytes = fs::read(path)?;
    let disk = DiskState::of(&bytes);
    let text = String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Loaded { text: without_bom(text), disk })
}

/// A note's text, as [`load`] gives it.
pub fn read_text(path: &Path) -> io::Result<String> {
    fs::read_to_string(path).map(without_bom)
}

/// The vault path `rel` as the files and folders on disk are named: a part of it that isn't there
/// becomes the one that differs only in how accents are written, if there is one.
pub fn as_on_disk(root: &Path, rel: &str) -> String {
    let mut dir = root.to_path_buf();
    let mut out: Vec<String> = Vec::new();
    for part in rel.split('/') {
        let mut name = part.to_string();
        if !part.is_ascii() && !dir.join(part).exists() {
            let mut names = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
            if let Some(there) = names.find(|n| composed(n) == composed(part)) {
                name = there;
            }
        }
        dir.push(&name);
        out.push(name);
    }
    out.join("/")
}

fn without_bom(mut text: String) -> String {
    if text.starts_with(BOM) {
        text.drain(..BOM.len());
    }
    text
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Written; the new fingerprint to compare against next time.
    Saved(DiskState),
    /// Nothing changed on disk and the text is identical: no write was needed.
    Unchanged(DiskState),
    /// The file on disk is not what we loaded. Nothing was written.
    Conflict { on_disk: Option<DiskState> },
}

/// The name of the file a save writes before it takes the place of `name`: hidden, and no longer
/// than file systems allow.
fn tmp_name(name: &str) -> String {
    let end = (0..=name.len().min(200)).rev().find(|&i| name.is_char_boundary(i)).unwrap_or(0);
    format!(".{}.tephra-tmp-{}", &name[..end], std::process::id())
}

/// Atomically writes `text` to `path` if the disk still matches `expected`.
/// `expected = None` means "the file must not exist yet" (new note).
pub fn save(path: &Path, text: &str, expected: Option<DiskState>) -> io::Result<SaveOutcome> {
    let current = match fs::read(path) {
        Ok(b) => Some(DiskState::of(&b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if current != expected {
        return Ok(SaveOutcome::Conflict { on_disk: current });
    }
    let bom = expected.is_some_and(|d| d.bom);
    let bytes: Cow<[u8]> = if bom { [BOM, text].concat().into_bytes().into() } else { text.as_bytes().into() };
    let new = DiskState { bom, ..DiskState::of(&bytes) };
    if current == Some(new) {
        return Ok(SaveOutcome::Unchanged(new));
    }
    // the file a symbolic link points to is written, not the link
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = real.as_path();
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = dir.join(tmp_name(&name.to_string_lossy()));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(SaveOutcome::Saved(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tephra-test-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn save_roundtrip_and_conflict() {
        let d = tmpdir("save");
        let p = d.join("Nota è.md");
        fs::write(&p, "ciao\r\n").unwrap();
        let l = load(&p).unwrap();
        assert_eq!(l.text, "ciao\r\n");
        // unchanged text: no write
        assert_eq!(save(&p, &l.text, Some(l.disk)).unwrap(), SaveOutcome::Unchanged(l.disk));
        // normal save
        let SaveOutcome::Saved(s1) = save(&p, "ciao mondo\r\n", Some(l.disk)).unwrap() else { panic!() };
        assert_eq!(fs::read_to_string(&p).unwrap(), "ciao mondo\r\n");
        // someone else writes: our next save must not clobber it
        fs::write(&p, "from phone").unwrap();
        let r = save(&p, "mine", Some(s1)).unwrap();
        assert!(matches!(r, SaveOutcome::Conflict { on_disk: Some(_) }));
        assert_eq!(fs::read_to_string(&p).unwrap(), "from phone");
        // new file must not exist yet
        let q = d.join("new.md");
        assert!(matches!(save(&q, "x", None).unwrap(), SaveOutcome::Saved(_)));
        assert!(matches!(save(&q, "y", None).unwrap(), SaveOutcome::Conflict { .. }));
        // no temp files left behind
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn non_utf8_is_invalid_data() {
        let d = tmpdir("utf8");
        let p = d.join("bin.md");
        fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(load(&p).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(unix)]
    fn saving_through_a_link_writes_the_file_it_points_to() {
        let d = tmpdir("symlink");
        fs::create_dir(d.join("real")).unwrap();
        fs::write(d.join("real/n.md"), "old").unwrap();
        let link = d.join("n.md");
        std::os::unix::fs::symlink("real/n.md", &link).unwrap();
        let l = load(&link).unwrap();
        assert!(matches!(save(&link, "new", Some(l.disk)).unwrap(), SaveOutcome::Saved(_)));
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(fs::read_to_string(d.join("real/n.md")).unwrap(), "new");
        assert_eq!(fs::read_dir(d.join("real")).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_as_long_as_the_file_system_allows() {
        let d = tmpdir("long");
        for name in [format!("{}.md", "a".repeat(252)), format!("{}.md", "è".repeat(126))] {
            assert_eq!(name.len(), 255);
            let p = d.join(&name);
            let SaveOutcome::Saved(s) = save(&p, "one", None).unwrap() else { panic!() };
            assert!(matches!(save(&p, "two", Some(s)).unwrap(), SaveOutcome::Saved(_)));
            assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(unix)]
    fn permissions_survive_a_save() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("mode");
        let p = d.join("n.md");
        fs::write(&p, "a").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        let l = load(&p).unwrap();
        save(&p, "b", Some(l.disk)).unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_note_deleted_elsewhere_is_a_conflict_not_a_new_file() {
        let d = tmpdir("gone");
        let p = d.join("n.md");
        fs::write(&p, "a").unwrap();
        let l = load(&p).unwrap();
        fs::remove_file(&p).unwrap();
        assert_eq!(save(&p, "b", Some(l.disk)).unwrap(), SaveOutcome::Conflict { on_disk: None });
        assert!(!p.exists());
        // emptied by a sync tool, with the same text typed here meanwhile
        fs::write(&p, "").unwrap();
        assert!(matches!(save(&p, "", Some(l.disk)).unwrap(), SaveOutcome::Conflict { on_disk: Some(s) } if s.len == 0));
        // the folder went too: an error, and nothing is created
        assert!(save(&d.join("no/n.md"), "x", None).is_err());
        assert!(!d.join("no").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_byte_order_mark_stays_in_the_file_and_out_of_the_text() {
        let d = tmpdir("bom");
        let p = d.join("n.md");
        fs::write(&p, "\u{feff}# Title\r\n").unwrap();
        let l = load(&p).unwrap();
        assert_eq!(l.text, "# Title\r\n");
        assert_eq!(save(&p, &l.text, Some(l.disk)).unwrap(), SaveOutcome::Unchanged(l.disk));
        assert_eq!(fs::read(&p).unwrap(), "\u{feff}# Title\r\n".as_bytes());
        // every save writes it back, once
        let mut disk = l.disk;
        for text in ["# One", "# Two", ""] {
            let SaveOutcome::Saved(s) = save(&p, text, Some(disk)).unwrap() else { panic!() };
            assert_eq!(fs::read_to_string(&p).unwrap(), format!("\u{feff}{text}"));
            let l = load(&p).unwrap();
            assert_eq!((l.text.as_str(), l.disk), (text, s));
            disk = s;
        }
        // the mark taken off by another app is a change like any other
        fs::write(&p, "").unwrap();
        assert!(matches!(save(&p, "x", Some(disk)).unwrap(), SaveOutcome::Conflict { .. }));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_path_is_found_however_its_accents_are_written() {
        let d = tmpdir("accents");
        let (nfc, nfd) = ("Caff\u{e8}", "Caffe\u{300}");
        fs::create_dir(d.join(nfd)).unwrap();
        fs::write(d.join(nfd).join(format!("{nfd}.md")), "").unwrap();
        // where the file system finds both spellings, the path is right as it is
        let there = if d.join(nfc).exists() { nfc } else { nfd };
        assert_eq!(as_on_disk(&d, &format!("{nfc}/{nfc}.md")), format!("{there}/{there}.md"));
        assert_eq!(as_on_disk(&d, &format!("{nfc}/New \u{e8}.md")), format!("{there}/New \u{e8}.md"));
        assert_eq!(as_on_disk(&d, &format!("{nfd}/{nfd}.md")), format!("{nfd}/{nfd}.md"));
        assert_eq!(as_on_disk(&d, "No/such \u{e8}.md"), "No/such \u{e8}.md");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_mark_in_the_text_itself_does_not_multiply() {
        let d = tmpdir("bom-typed");
        let p = d.join("n.md");
        fs::write(&p, "a").unwrap();
        let mut disk = load(&p).unwrap().disk;
        for text in ["\u{feff}ab", "\u{feff}abc"] {
            let SaveOutcome::Saved(s) = save(&p, text, Some(disk)).unwrap() else { panic!() };
            assert_eq!(fs::read_to_string(&p).unwrap(), text);
            disk = s;
        }
        // a file with two marks keeps both
        fs::write(&p, "\u{feff}\u{feff}a").unwrap();
        let l = load(&p).unwrap();
        assert_eq!(save(&p, &l.text, Some(l.disk)).unwrap(), SaveOutcome::Unchanged(l.disk));
        let _ = fs::remove_dir_all(&d);
    }
}
