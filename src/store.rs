//! Private local storage. The caller owns the snapshot format.
use directories::BaseDirs;
use std::{
    env,
    ffi::OsString,
    fs::{self, Metadata, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "snapshot exceeds the 16 MiB limit";
const NOT_FOUND: &str = "snapshot not found";
const EXISTS: &str = "snapshot already exists";
const UNSAFE_FILE: &str = "snapshot must be a regular file, not a link";
const READ_ERROR: &str = "cannot read snapshot";
const WRITE_ERROR: &str = "cannot save snapshot";

pub fn save(name: &str, data: &[u8], replace: bool) -> Result<(), String> {
    store()?.save(name, data, replace)
}

pub fn load(name: &str) -> Result<Vec<u8>, String> {
    store()?.load(name)
}

pub fn list() -> Result<Vec<String>, String> {
    store()?.list()
}

pub fn remove(name: &str) -> Result<(), String> {
    store()?.remove(name)
}

struct Store(PathBuf);

fn store() -> Result<Store, String> {
    Store::configured(env::var_os("WHY_SNAPSHOT_DIR"))
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        && !matches!(name, "live" | "con" | "prn" | "aux" | "nul")
        && !matches!(
            name.as_bytes(),
            [b'c', b'o', b'm', b'0'..=b'9'] | [b'l', b'p', b't', b'0'..=b'9']
        )
}

fn metadata(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err("cannot inspect snapshot storage".into()),
    }
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        // Reject all reparse points, including directory junctions.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn directory_exists(path: &Path) -> Result<bool, String> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    if !meta.is_dir() || is_link(&meta) {
        return Err("snapshot storage must be a real directory".into());
    }
    #[cfg(unix)]
    {
        // SAFETY: geteuid takes no arguments and has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if meta.uid() != uid || meta.mode() & 0o022 != 0 {
            return Err(
                "snapshot directory must be owned by you and not writable by others".into(),
            );
        }
    }
    Ok(true)
}

fn is_snapshot(meta: &Metadata) -> bool {
    #[cfg(unix)]
    if meta.nlink() > 1 {
        return false;
    }
    meta.is_file() && !is_link(meta)
}

impl Store {
    fn configured(dir: Option<OsString>) -> Result<Self, String> {
        if let Some(dir) = dir {
            let path = Path::new(&dir);
            if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
                return Err("WHY_SNAPSHOT_DIR must be an absolute path without '..'".into());
            }
            // A trailing slash would make symlink_metadata follow a directory symlink.
            return Ok(Self(path.components().collect()));
        }
        let base = BaseDirs::new()
            .filter(|base| base.data_local_dir().is_absolute())
            .ok_or("cannot determine local data directory")?;
        let app = base.data_local_dir().join("why");
        directory_exists(&app)?;
        Ok(Self(app.join("snapshots")))
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        if !valid_name(name) {
            return Err("invalid or reserved snapshot name; use 1–64 lowercase ASCII letters, digits, '-' or '_', starting with a letter or digit".into());
        }
        Ok(self.0.join(format!("{name}.json")))
    }

    fn existing(&self, name: &str) -> Result<PathBuf, String> {
        let path = self.path(name)?;
        if !directory_exists(&self.0)? {
            return Err(NOT_FOUND.into());
        }
        let meta = metadata(&path)?.ok_or(NOT_FOUND)?;
        if !is_snapshot(&meta) {
            return Err(UNSAFE_FILE.into());
        }
        Ok(path)
    }

    fn save(&self, name: &str, data: &[u8], replace: bool) -> Result<(), String> {
        let path = self.path(name)?;
        if data.len() > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        if !directory_exists(&self.0)? {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            builder.mode(0o700);
            builder
                .recursive(true)
                .create(&self.0)
                .map_err(|_| "cannot create snapshot directory")?;
            if !directory_exists(&self.0)? {
                return Err(WRITE_ERROR.into());
            }
        }
        if let Some(meta) = metadata(&path)? {
            if !is_snapshot(&meta) {
                return Err(UNSAFE_FILE.into());
            }
            if !replace {
                return Err(EXISTS.into());
            }
        }

        // Same filesystem for atomic publication; NamedTempFile creates Unix files with mode 0600.
        let mut temp = NamedTempFile::new_in(&self.0).map_err(|_| WRITE_ERROR)?;
        temp.write_all(data).map_err(|_| WRITE_ERROR)?;
        temp.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
        if replace {
            temp.persist(path).map_err(|_| WRITE_ERROR)?;
        } else {
            temp.persist_noclobber(path)
                .map_err(|e| match e.error.kind() {
                    ErrorKind::AlreadyExists => EXISTS,
                    _ => WRITE_ERROR,
                })?;
        }
        Ok(())
    }

    fn load(&self, name: &str) -> Result<Vec<u8>, String> {
        let path = self.existing(name)?;
        let mut options = OpenOptions::new();
        // The entry may have changed since inspection. Never follow a link or wait for a FIFO.
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        {
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.read(true).open(path).map_err(|_| READ_ERROR)?;
        let meta = file.metadata().map_err(|_| READ_ERROR)?;
        if !is_snapshot(&meta) {
            return Err(UNSAFE_FILE.into());
        }
        if meta.len() > MAX_BYTES as u64 {
            return Err(TOO_LARGE.into());
        }
        let mut data = Vec::with_capacity(meta.len() as usize);
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| READ_ERROR)?;
        if data.len() > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        Ok(data)
    }

    fn list(&self) -> Result<Vec<String>, String> {
        if !directory_exists(&self.0)? {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        let error = "cannot list snapshots";
        for entry in fs::read_dir(&self.0).map_err(|_| error)? {
            let entry = entry.map_err(|_| error)?;
            let filename = entry.file_name();
            if let Some(name) = filename.to_str().and_then(|f| f.strip_suffix(".json"))
                && valid_name(name)
                && metadata(&entry.path())?.as_ref().is_some_and(is_snapshot)
            {
                names.push(name.to_owned());
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        fs::remove_file(self.existing(name)?).map_err(|_| "cannot remove snapshot".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::{TempDir, tempdir};

    fn fixture() -> (TempDir, Store) {
        let dir = tempdir().unwrap();
        let root = dir.path().join("why/snapshots");
        let store = Store::configured(Some(root.into_os_string())).unwrap();
        (dir, store)
    }

    #[test]
    fn override_must_be_absolute_and_unambiguous() {
        for path in ["", ".", "snapshots", "../snapshots"] {
            assert!(Store::configured(Some(path.into())).is_err());
        }
        let (dir, store) = fixture();
        assert_eq!(store.0, dir.path().join("why/snapshots"));
        let path = dir.path().join("why/../snapshots");
        assert!(Store::configured(Some(path.into_os_string())).is_err());
    }

    #[test]
    fn portable_names_only() {
        let (_dir, store) = fixture();
        for name in ["a", "0", "db_1-2", "live-1", "com10", &"a".repeat(64)] {
            assert!(valid_name(name), "{name:?}");
        }
        for name in [
            "",
            ".",
            "..",
            "../other",
            "/other",
            r"..\other",
            r"C:\file",
            "a:b",
            "x.json",
            "a.",
            "a ",
            "a b",
            "a\0b",
            "a\nb",
            "Upper",
            "é",
            "-x",
            "_x",
            "live",
            "con",
            "aux",
            "nul",
            "prn",
            "com0",
            "com1",
            "lpt9",
            &"a".repeat(65),
        ] {
            assert!(!valid_name(name), "{name:?}");
            assert!(store.save(name, b"", true).is_err());
            assert!(store.load(name).is_err());
            assert!(store.remove(name).is_err());
        }
        assert!(!store.0.exists());
    }

    #[test]
    fn missing_storage_is_empty_and_not_created_by_reads_or_removal() {
        let (_dir, store) = fixture();
        assert!(store.list().unwrap().is_empty());
        assert_eq!(store.load("missing").unwrap_err(), NOT_FOUND);
        assert_eq!(store.remove("missing").unwrap_err(), NOT_FOUND);
        assert!(!store.0.parent().unwrap().exists());
    }

    #[test]
    fn round_trip_noclobber_replace_and_remove() {
        let (_dir, store) = fixture();
        store.save("nightly", b"old", false).unwrap();
        assert_eq!(store.save("nightly", b"new", false).unwrap_err(), EXISTS);
        assert_eq!(store.load("nightly").unwrap(), b"old");
        store.save("nightly", b"new", true).unwrap();
        assert_eq!(fs::read(store.0.join("nightly.json")).unwrap(), b"new");
        store.remove("nightly").unwrap();
        assert_eq!(store.load("nightly").unwrap_err(), NOT_FOUND);
        assert_eq!(fs::read_dir(&store.0).unwrap().count(), 0);
    }

    #[test]
    fn concurrent_creates_publish_exactly_one_complete_snapshot() {
        let (_dir, store) = fixture();
        let barrier = std::sync::Barrier::new(2);
        let write = |data: &[u8]| {
            barrier.wait();
            store.save("first", data, false)
        };
        let (one, two) = std::thread::scope(|scope| {
            let one = scope.spawn(|| write(b"one"));
            let two = write(b"two");
            (one.join().unwrap(), two)
        });
        assert_ne!(one.is_ok(), two.is_ok());
        assert_eq!(
            store.load("first").unwrap(),
            if one.is_ok() { b"one" } else { b"two" }
        );
        assert_eq!(fs::read_dir(&store.0).unwrap().count(), 1);
    }

    #[test]
    fn list_is_sorted_and_skips_foreign_entries_without_mutating_them() {
        let (_dir, store) = fixture();
        for name in ["z", "b", "a"] {
            store.save(name, b"raw", false).unwrap();
        }
        for name in [
            ".tmp",
            "live.json",
            "a.b.json",
            "Mixed.json",
            "test.JSON",
            "test.json.bak",
        ] {
            fs::write(store.0.join(name), b"foreign").unwrap();
        }
        fs::create_dir(store.0.join("dir.json")).unwrap();
        assert_eq!(store.list().unwrap(), ["a", "b", "z"]);
        assert_eq!(store.load("dir").unwrap_err(), UNSAFE_FILE);
        assert!(store.save("dir", b"", true).is_err());
        assert!(store.remove("dir").is_err());
        assert_eq!(fs::read_dir(&store.0).unwrap().count(), 10);
    }

    #[test]
    fn size_limit_applies_to_saves_and_external_files() {
        let (_dir, store) = fixture();
        let data = vec![1; MAX_BYTES + 1];
        assert_eq!(store.save("size", &data, false).unwrap_err(), TOO_LARGE);
        assert!(!store.0.exists());
        store.save("size", &data[..MAX_BYTES], false).unwrap();
        assert_eq!(store.save("size", &data, true).unwrap_err(), TOO_LARGE);
        assert_eq!(store.load("size").unwrap(), &data[..MAX_BYTES]);
        let path = store.0.join("size.json");
        OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(data.len() as u64)
            .unwrap();
        assert_eq!(store.load("size").unwrap_err(), TOO_LARGE);
        store.remove("size").unwrap();
    }

    fn assert_root_rejected(store: &Store) {
        for error in [
            store.load("item").unwrap_err(),
            store.save("item", b"", true).unwrap_err(),
            store.remove("item").unwrap_err(),
            store.list().unwrap_err(),
        ] {
            assert!(!error.contains(store.0.to_str().unwrap()));
        }
    }

    #[test]
    fn non_directory_root_errors_do_not_disclose_paths() {
        let (dir, _store) = fixture();
        let root = dir.path().join("private");
        fs::write(&root, b"untouched").unwrap();
        assert_root_rejected(&Store(root.clone()));
        assert_eq!(fs::read(root).unwrap(), b"untouched");
    }

    #[cfg(unix)]
    #[test]
    fn private_creation_and_existing_directory_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, store) = fixture();
        store.save("item", b"", false).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!(mode(&store.0), 0o700);
        assert_eq!(mode(store.0.parent().unwrap()), 0o700);
        assert_eq!(mode(&store.0.join("item.json")), 0o600);
        for permissions in [0o720, 0o702] {
            fs::set_permissions(&store.0, fs::Permissions::from_mode(permissions)).unwrap();
            assert_root_rejected(&store);
            assert_eq!(mode(&store.0), permissions);
        }
        fs::set_permissions(&store.0, fs::Permissions::from_mode(0o755)).unwrap();
        store.save("item", b"ok", true).unwrap();
        assert_eq!(mode(&store.0), 0o755);
        assert_eq!(mode(&store.0.join("item.json")), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_root_even_with_trailing_slash() {
        use std::os::unix::fs::symlink;
        let (dir, store) = fixture();
        store.save("item", b"untouched", false).unwrap();
        let alias = dir.path().join("alias");
        symlink(&store.0, &alias).unwrap();
        let via_link = Store::configured(Some(alias.join("").into_os_string())).unwrap();
        assert_root_rejected(&via_link);
        assert_eq!(store.load("item").unwrap(), b"untouched");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_and_fifos_without_following_or_blocking() {
        use std::{
            ffi::CString,
            os::unix::{ffi::OsStrExt, fs::symlink},
        };
        let (dir, store) = fixture();
        store.save("ok", b"", false).unwrap();
        let target = dir.path().join("outside");
        fs::write(&target, b"untouched").unwrap();
        symlink(&target, store.0.join("link.json")).unwrap();
        symlink(dir.path().join("absent"), store.0.join("dangling.json")).unwrap();
        fs::hard_link(&target, store.0.join("hard.json")).unwrap();
        let fifo = CString::new(store.0.join("fifo.json").as_os_str().as_bytes()).unwrap();
        // SAFETY: fifo is a live NUL-terminated path for this call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        for name in ["link", "dangling", "hard", "fifo"] {
            assert_eq!(store.load(name).unwrap_err(), UNSAFE_FILE);
            assert_eq!(store.save(name, b"", true).unwrap_err(), UNSAFE_FILE);
            assert_eq!(store.remove(name).unwrap_err(), UNSAFE_FILE);
        }
        assert_eq!(store.list().unwrap(), ["ok"]);
        assert_eq!(fs::read(target).unwrap(), b"untouched");
        assert_eq!(fs::read_dir(&store.0).unwrap().count(), 5);
    }
}
