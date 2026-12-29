//! One environment per executable. A portable archive contains the executable,
//! a marker and assets. A backup contains only the replaceable personal data.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use tempfile::{NamedTempFile, TempDir};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const CONFIG: [&str; 7] = [
    "smallest_guitar.cfg",
    "keys_guitar.cfg",
    "board_guitar.cfg",
    "source_guitar.cfg",
    "chords_guitar.cfg",
    "rhythm_guitar.cfg",
    "presets_guitar.cfg",
];
const FLAG: &str = "portable.flag";
const BACKUP: &str = "SmallestGuitar.backup";
const VERSION: &str = "SmallestGuitar/1";
const LIMIT: u64 = 8 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 50_000;

pub struct Home {
    pub root: PathBuf,
}

pub fn config_path(name: impl AsRef<Path>) -> Option<PathBuf> {
    Some(Home::current().ok()?.config().join(name))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Archive {
    Backup,
    Personal,
    Clean,
}

impl Home {
    pub fn current() -> io::Result<Self> {
        let mut root = std::env::current_exe()?;
        root.pop();
        Ok(Self { root })
    }

    pub fn portable(&self) -> bool {
        self.root.join(FLAG).is_file()
    }

    fn config(&self) -> PathBuf {
        if self.portable() {
            self.root.join("config")
        } else {
            self.root.clone()
        }
    }

    /// Only fall back to project assets inside an actual Cargo build tree.
    pub fn assets(&self, name: &str) -> PathBuf {
        let local = self.root.join(name);
        if !local.exists() {
            if let Some(target) = self.root.parent().filter(|p| p.ends_with("target")) {
                if let Some(project) = target.parent().filter(|p| p.join("Cargo.toml").is_file()) {
                    return project.join(name);
                }
            }
        }
        local
    }

    pub fn prepare(&self, enable: bool) -> io::Result<()> {
        let folder = self.root.join("config");
        if self.portable() {
            fs::create_dir_all(folder)?;
        } else if enable {
            fs::create_dir_all(&folder)?;
            for name in CONFIG {
                let src = self.root.join(name);
                let dst = folder.join(name);
                if src.try_exists()? && !dst.try_exists()? {
                    fs::copy(src, dst)?;
                }
            }
            fs::write(self.root.join(FLAG), VERSION)?;
        }
        Ok(())
    }

    /// Set once before the GUI, plugin loader and audio threads start.
    /// sfizz on Windows may abort on a non-ASCII absolute path. Its
    /// relative paths resolve against the process working directory.
    pub fn enter_player(&self) -> io::Result<()> {
        if self.portable() {
            let plugins = self.assets("plugins");
            std::env::set_current_dir(plugins.parent().unwrap())?;
        }
        Ok(())
    }

    /// Prefer this copy even when the old installation still exists.
    pub fn relocated(&self, path: &str) -> Option<PathBuf> {
        let normalized = path.replace('\\', "/");
        let lower = normalized.to_ascii_lowercase();
        let start = if lower.starts_with("plugins/") {
            "plugins/".len()
        } else {
            lower.rfind("/plugins/")? + "/plugins/".len()
        };
        let tail = &normalized[start..];
        if !valid_path(tail) {
            return None;
        }
        let local = self.assets("plugins").join(tail);
        (self.portable() || local.exists()).then_some(local)
    }

    /// Create a new ZIP atomically. Never include the project, system VST
    /// folders, an earlier backup or unrelated files from the executable dir.
    pub fn export(&self, dest: &Path, kind: Archive) -> io::Result<()> {
        if dest.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                dest.display().to_string(),
            ));
        }
        let mut files = Vec::new();
        if kind != Archive::Clean {
            for name in CONFIG {
                let p = self.config().join(name);
                if p.try_exists()? {
                    normal_file(&p)?;
                    files.push((format!("config/{name}"), p));
                }
            }
            collect(&self.assets("plugins"), "plugins", &mut files)?;
        }
        if kind != Archive::Backup {
            let scores = self.assets("scores");
            if kind == Archive::Clean {
                for name in [
                    "ode_to_joy.musicxml",
                    "mountain_king.musicxml",
                    "turkish_march.musicxml",
                ] {
                    let path = scores.join(name);
                    if path.try_exists()? {
                        normal_file(&path)?;
                        files.push((format!("scores/{name}"), path));
                    }
                }
            } else {
                collect(&scores, "scores", &mut files)?;
            }
            let exe = std::env::current_exe()?;
            files.push((exe.file_name().unwrap().to_string_lossy().into_owned(), exe));
        }
        if files.len() > MAX_FILES {
            return Err(invalid("Too many files"));
        }
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut tmp = NamedTempFile::new_in(parent)?;
        let mut zip = ZipWriter::new(tmp.as_file_mut());
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let marker = if kind == Archive::Backup {
            BACKUP
        } else {
            FLAG
        };
        zip.start_file(marker, opts)?;
        writeln!(zip, "{VERSION} {}", files.len())?;
        let mut total = 0;
        for (name, path) in files {
            let mut file = File::open(&path)?;
            let size = file.metadata()?.len();
            check_size(&name, size, &mut total)?;
            zip.start_file(name, opts.large_file(size >= u32::MAX as u64))?;
            if io::copy(&mut file, &mut zip)? != size {
                return Err(invalid("File changed during export"));
            }
        }
        zip.finish()?.sync_all()?;
        tmp.persist_noclobber(dest).map_err(|e| e.error)?;
        Ok(())
    }

    /// Extract into fresh directories before touching an existing environment.
    /// No live plugin modules may hold files open at the time of the swap.
    pub fn restore(&self, source: &Path) -> io::Result<PathBuf> {
        let local = self.root.join("config");
        // Do not discard unrelated data in a pre-existing directory.
        if local.try_exists()? {
            normal_file(&local)?;
            for entry in fs::read_dir(&local)? {
                let path = entry?.path();
                if !self.portable()
                    || !normal_file(&path)?.is_file()
                    || !CONFIG.contains(&path.file_name().unwrap().to_str().unwrap_or(""))
                {
                    return Err(invalid("Unmanaged files in config/"));
                }
            }
        }
        let stage = TempDir::new_in(&self.root)?;
        unpack(source, stage.path())?;
        let backups = self.root.join("backups");
        fs::create_dir_all(&backups)?;
        let previous = backups.join(format!(
            "before-restore-{}.zip",
            stage
                .path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .trim_start_matches(".tmp")
        ));
        self.export(&previous, Archive::Backup)?;
        let old = TempDir::new_in(&self.root)?;
        let mut moves = Vec::new();
        for name in ["config", "plugins"] {
            let path = self.root.join(name);
            if path.try_exists()? {
                moves.push((path.clone(), old.path().join(name)));
            }
            moves.push((stage.path().join(name), path));
        }
        if !self.portable() {
            fs::write(stage.path().join(FLAG), VERSION)?;
            moves.push((stage.path().join(FLAG), self.root.join(FLAG)));
        }
        for (idx, (from, to)) in moves.iter().enumerate() {
            if let Err(err) = fs::rename(from, to) {
                let mut failed = false;
                for (a, b) in moves[..idx].iter().rev() {
                    if fs::rename(b, a).is_err() {
                        failed = true;
                    }
                }
                if failed {
                    let saved = old.keep();
                    return Err(io::Error::other(format!(
                        "{err}; recovery: {}, {}",
                        previous.display(),
                        saved.display()
                    )));
                }
                return Err(err);
            }
        }
        Ok(previous)
    }
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn check_size(name: &str, size: u64, total: &mut u64) -> io::Result<()> {
    if size > LIMIT - *total || (name.starts_with("config/") && size > 64 * 1024 * 1024) {
        return Err(invalid("Archive too large"));
    }
    *total += size;
    Ok(())
}

// Paths use ZIP separators even on Windows. Reject aliases, device names,
// drive paths, alternate data streams, parent components and junctions.
fn valid_path(name: &str) -> bool {
    name.split('/').all(|part| {
        let base = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        !part.is_empty()
            && !part.ends_with([' ', '.'])
            && !part.contains([':', '\\', '\0', '<', '>', '"', '|', '?', '*'])
            && !matches!(
                base.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            && !["COM", "LPT"].iter().any(|s| {
                base.strip_prefix(s)
                    .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
            })
    })
}

fn normal_file(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(invalid("Reparse point in environment"));
        }
    }
    if !meta.is_dir() && !meta.is_file() {
        return Err(invalid("Unsupported file type"));
    }
    Ok(meta)
}

fn collect(dir: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    normal_file(dir)?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let leaf = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Invalid filename"))?;
        let name = format!("{prefix}/{leaf}");
        if !valid_path(&name) || files.len() >= MAX_FILES || name.matches('/').count() > 64 {
            return Err(invalid("Invalid or oversized environment"));
        }
        if normal_file(&path)?.is_dir() {
            collect(&path, &name, files)?;
        } else if !prefix.starts_with("scores")
            || crate::playbar::SCORE_EXTS
                .iter()
                .any(|ext| leaf.to_ascii_lowercase().ends_with(&format!(".{ext}")))
        {
            files.push((name, path));
        }
    }
    Ok(())
}

fn unpack(source: &Path, dir: &Path) -> io::Result<()> {
    let mut zip = ZipArchive::new(File::open(source)?)?;
    let count = zip.len();
    if count == 0 || count > MAX_FILES + 1 {
        return Err(invalid("Invalid archive size"));
    }
    let mut header = String::new();
    zip.by_name(BACKUP)?.take(100).read_to_string(&mut header)?;
    if header != format!("{VERSION} {}\n", count - 1) {
        return Err(invalid("Unknown backup version or incomplete backup"));
    }
    fs::create_dir(dir.join("config"))?;
    fs::create_dir(dir.join("plugins"))?;
    let mut total = 0;
    for i in 0..count {
        let mut entry = zip.by_index(i)?;
        let decoded = entry.name()?;
        let name = decoded.as_ref();
        if name == BACKUP {
            continue;
        }
        let cfg = name
            .strip_prefix("config/")
            .is_some_and(|n| CONFIG.contains(&n));
        if !valid_path(name)
            || !(cfg || name.starts_with("plugins/"))
            || !entry.is_file()
            || entry.is_symlink()
        {
            return Err(invalid("Unexpected backup entry"));
        }
        let path = dir.join(name);
        let size = entry.size();
        check_size(name, size, &mut total)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let mut out = File::create_new(&path)?;
        if io::copy(&mut entry.by_ref().take(size + 1), &mut out)? != size {
            return Err(invalid("Invalid file size"));
        }
        if cfg {
            fs::read_to_string(path)?;
        }
    }
    Ok(())
}

/// sfizz stores a version (u64), a NUL-terminated UTF-8 path prefixed
/// with its byte length (i32), then plugin-specific settings. Preserve the
/// version and suffix exactly. Do not rewrite arbitrary VST state chunks.
pub fn relocate_sfizz(home: &Home, data: &mut Vec<u8>) -> io::Result<()> {
    let Some(raw) = data.get(8..12) else {
        return Ok(());
    };
    let length = u32::from_le_bytes(raw.try_into().unwrap()) as usize;
    let Some(old) = data
        .get(12..)
        .and_then(|s| s.get(..length))
        .and_then(|s| s.strip_suffix(&[0]))
        .and_then(|s| std::str::from_utf8(s).ok())
    else {
        return Ok(());
    };
    if !old.to_ascii_lowercase().ends_with(".sfz") {
        return Ok(());
    }
    let Some(new) = home.relocated(old) else {
        return Ok(());
    };
    if !new.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Missing SFZ: {}", new.display()),
        ));
    }
    let relative = home.assets("plugins");
    let path = if home.portable() {
        new.strip_prefix(relative.parent().unwrap())
            .map_err(|_| invalid("SFZ outside portable folder"))?
    } else {
        new.as_path()
    };
    let name = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) && !name.is_ascii() {
        return Err(invalid("sfizz requires ASCII file names under plugins/sfz"));
    }
    let mut path = ((name.len() + 1) as i32).to_le_bytes().to_vec();
    path.extend_from_slice(name.as_bytes());
    path.push(0);
    data.splice(8..12 + length, path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (TempDir, Home) {
        let tmp = TempDir::new().unwrap();
        let home = Home {
            root: tmp.path().join("테스트 folder"),
        };
        fs::create_dir(&home.root).unwrap();
        (tmp, home)
    }

    #[test]
    fn opt_in_preserves_legacy_and_never_resets_portable_changes() {
        let (_tmp, home) = fixture();
        for name in CONFIG {
            fs::write(home.root.join(name), "legacy").unwrap();
        }
        home.prepare(false).unwrap();
        assert_eq!(home.config(), home.root);
        home.prepare(true).unwrap();
        for name in CONFIG {
            assert_eq!(
                fs::read_to_string(home.config().join(name)).unwrap(),
                "legacy"
            );
        }
        fs::write(home.config().join(CONFIG[0]), "edited").unwrap();
        home.prepare(true).unwrap();
        assert_eq!(
            fs::read_to_string(home.config().join(CONFIG[0])).unwrap(),
            "edited"
        );
        assert_eq!(
            fs::read_to_string(home.root.join(CONFIG[0])).unwrap(),
            "legacy"
        );
    }

    #[test]
    fn restore_replaces_snapshot_and_can_be_undone() {
        let (tmp, home) = fixture();
        let zip = tmp.path().join("내 백업.zip");
        fs::write(home.root.join(CONFIG[0]), "lang=ko").unwrap();
        fs::create_dir_all(home.root.join("plugins/악기")).unwrap();
        fs::write(home.root.join("plugins/악기/a.sfz"), "sample").unwrap();
        fs::write(home.root.join("private.txt"), "outside").unwrap();
        home.export(&zip, Archive::Backup).unwrap();
        assert!(home.export(&zip, Archive::Backup).is_err());
        assert_eq!(ZipArchive::new(File::open(&zip).unwrap()).unwrap().len(), 3);
        fs::write(home.root.join(CONFIG[0]), "lang=en").unwrap();
        fs::write(home.root.join("plugins/other"), "previous").unwrap();
        let previous = home.restore(&zip).unwrap();
        assert!(home.portable());
        assert_eq!(
            fs::read_to_string(home.config().join(CONFIG[0])).unwrap(),
            "lang=ko"
        );
        assert!(!home.root.join("plugins/other").exists());
        assert!(home.root.join("plugins/악기/a.sfz").exists());
        home.restore(&previous).unwrap();
        assert_eq!(
            fs::read_to_string(home.config().join(CONFIG[0])).unwrap(),
            "lang=en"
        );
        assert!(home.root.join("plugins/other").exists());
        assert!(home.root.join("private.txt").exists());
    }

    #[test]
    fn clean_package_excludes_settings_extra_scores_and_plugins() {
        let (tmp, home) = fixture();
        fs::create_dir(home.root.join("scores")).unwrap();
        fs::create_dir(home.root.join("plugins")).unwrap();
        for name in [
            "scores/ode_to_joy.musicxml",
            "scores/personal.xml",
            "plugins/example.vst3",
            CONFIG[0],
        ] {
            fs::write(home.root.join(name), "fixture").unwrap();
        }
        let clean = tmp.path().join("clean.zip");
        home.export(&clean, Archive::Clean).unwrap();
        let mut zip = ZipArchive::new(File::open(clean).unwrap()).unwrap();
        assert_eq!(zip.len(), 3);
        assert!(zip.by_name("scores/ode_to_joy.musicxml").is_ok());
        assert!(zip.by_name(FLAG).is_ok());
    }

    #[test]
    fn invalid_zip_never_changes_existing_environment() {
        let (tmp, home) = fixture();
        home.prepare(true).unwrap();
        let original = home.config().join(CONFIG[0]);
        fs::write(&original, "lang=en").unwrap();
        let bad = tmp.path().join("bad.zip");
        for name in [
            "plugins/../escape",
            "plugins/a\\..\\outside",
            "plugins/c:/drive",
            "config/other.cfg",
            "smallest_guitar.exe",
            "plugins/nul.txt",
            "plugins/foo.",
        ] {
            let mut zip = ZipWriter::new(File::create(&bad).unwrap());
            zip.start_file(BACKUP, SimpleFileOptions::default())
                .unwrap();
            writeln!(zip, "{VERSION} 1").unwrap();
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"bad").unwrap();
            drop(zip.finish().unwrap());
            assert!(home.restore(&bad).is_err(), "{name}");
            assert_eq!(fs::read_to_string(&original).unwrap(), "lang=en");
        }
        fs::write(&bad, b"not a zip").unwrap();
        assert!(home.restore(&bad).is_err());
        assert!(!home.root.join("backups").exists());
    }

    #[test]
    fn remap_changes_byte_length_preserves_plugin_state_and_prefers_local() {
        let (tmp, home) = fixture();
        home.prepare(true).unwrap();
        let old = tmp.path().join("plugins/sfz/sample.sfz");
        let new = home.root.join("plugins/sfz/sample.sfz");
        for path in [&old, &new] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "a").unwrap();
        }
        let path = old.to_str().unwrap();
        let mut data = 5u64.to_le_bytes().to_vec();
        data.extend(((path.len() + 1) as i32).to_le_bytes());
        data.extend(path.as_bytes());
        data.extend(b"\0suffix");
        relocate_sfizz(&home, &mut data).unwrap();
        let len = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        assert_eq!(&data[12..11 + len], b"plugins/sfz/sample.sfz");
        assert_eq!(&data[11 + len..], b"\0suffix");
        let once = data.clone();
        relocate_sfizz(&home, &mut data).unwrap();
        assert_eq!(once, data);
        assert_eq!(home.relocated("plugins/sfz/sample.sfz").unwrap(), new);
        assert!(home.relocated("Z:/plugins/../../other").is_none());
        assert!(home.relocated("Z:/external/other").is_none());
    }
}
