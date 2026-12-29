//! The filesystem model. No shell, process execution, or reads of executable contents.
use crate::evidence::{self, Pin};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const COMMON: &[&str] = &[
    "node",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "corepack",
    "python",
    "python3",
    "pip",
    "pip3",
    "uv",
    "poetry",
    "conda",
    "pyenv",
    "ruby",
    "gem",
    "bundle",
    "rbenv",
    "go",
    "gofmt",
    "rustc",
    "cargo",
    "rustup",
    "java",
    "javac",
    "gradle",
    "mvn",
    "kotlin",
    "dotnet",
    "php",
    "composer",
    "swift",
    "dart",
    "flutter",
    "lua",
    "perl",
    "elixir",
    "zig",
    "gcc",
    "clang",
    "cmake",
    "make",
    "git",
    "gh",
    "ssh",
    "curl",
    "docker",
    "kubectl",
    "terraform",
    "brew",
    "mise",
    "asdf",
    "bash",
    "zsh",
    "fish",
    "pwsh",
    "code",
    "why",
];
pub const SCHEMA: u8 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Empty,
    Relative,
    Missing,
    NotDirectory,
    Inaccessible,
    WorldWritable,
    Duplicate(usize),
    Unreadable,
}
impl Issue {
    pub fn label(&self) -> String {
        match self {
            Self::Empty => "empty · searches working directory",
            Self::Relative => "relative · changes with working directory",
            Self::Missing => "directory missing",
            Self::NotDirectory => "not a directory",
            Self::Inaccessible => "cannot access directory",
            Self::WorldWritable => "world-writable directory",
            Self::Duplicate(n) => return format!("same directory as #{n:02}"),
            Self::Unreadable => "incomplete directory scan",
        }
        .into()
    }
    pub fn fix(&self) -> &'static str {
        match self {
            Self::Empty | Self::Relative => {
                "Remove this entry or use an absolute path to a trusted directory."
            }
            Self::Missing | Self::NotDirectory => {
                "Correct the directory or remove its entry from PATH."
            }
            Self::Inaccessible | Self::Unreadable => {
                "Check directory permissions and mounted filesystems."
            }
            Self::WorldWritable => {
                "Move shared writable directories off PATH; review ownership and permissions."
            }
            Self::Duplicate(_) => "Keep only the first occurrence in your PATH configuration.",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub issues: Vec<Issue>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Selected,
    Shadowed,
    SameTarget,
    BrokenLink,
    NotExecutable,
    NotFile,
    Inaccessible,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Selected => "selected",
            Self::Shadowed => "shadowed",
            Self::SameTarget => "same target",
            Self::BrokenLink => "broken link",
            Self::NotExecutable => "not executable",
            Self::NotFile => "not a file",
            Self::Inaccessible => "inaccessible",
        }
    }
    pub fn runs(self) -> bool {
        matches!(self, Self::Selected | Self::Shadowed | Self::SameTarget)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hit {
    /// One-based PATH index. Zero indicates an explicit path.
    pub rank: usize,
    pub path: String,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manager: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileStamp>,
    // Used only for hard-link deduplication during the scan; never persisted.
    #[serde(skip)]
    identity: Option<(u64, u64)>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileStamp {
    pub bytes: u64,
    pub modified_ns: Option<u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Resolution {
    pub candidates: Vec<Hit>,
}
impl Resolution {
    pub fn winner(&self) -> Option<&Hit> {
        self.candidates.iter().find(|h| h.state == State::Selected)
    }
    pub fn shadows(&self) -> usize {
        self.candidates
            .iter()
            .filter(|h| h.state == State::Shadowed)
            .count()
    }
    fn push(&mut self, mut hit: Hit) {
        if hit.state == State::Selected
            && let Some(first) = self.winner()
        {
            hit.state = if (hit.identity.is_some() && hit.identity == first.identity)
                || first.target.as_ref().unwrap_or(&first.path)
                    == hit.target.as_ref().unwrap_or(&hit.path)
            {
                State::SameTarget
            } else {
                State::Shadowed
            };
        }
        self.candidates.push(hit);
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub schema: u8,
    pub captured_at: u64,
    pub os: String,
    pub arch: String,
    pub cwd: String,
    pub path_set: bool,
    pub path: Vec<Entry>,
    pub extensions: Vec<String>,
    pub markers: Vec<String>,
    /// Only mismatched marker names are retained. Never their values.
    pub activation: BTreeMap<String, String>,
    pub pins: Vec<Pin>,
    pub tools: BTreeMap<String, Resolution>,
}
impl Report {
    pub fn pins_for<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a Pin> {
        let key = pin_key(name);
        self.pins.iter().filter(move |p| p.command == key)
    }
    pub fn mismatched(&self, name: &str, res: &Resolution) -> bool {
        res.winner()
            .and_then(|h| h.version.as_ref())
            .is_some_and(|v| {
                self.pins_for(name)
                    .any(|p| evidence::matches(&p.wanted, v) == Some(false))
            })
    }
    pub fn count(&self) -> usize {
        self.tools.values().filter(|r| r.winner().is_some()).count()
    }
    pub fn path_problems(&self) -> usize {
        self.path.iter().filter(|e| !e.issues.is_empty()).count()
            + usize::from(self.path.is_empty())
    }
}
fn pin_key(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|b| b.to_str())
        .unwrap_or(name);
    #[cfg(windows)]
    let base = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".cmd"))
        .or_else(|| base.strip_suffix(".bat"))
        .unwrap_or(base);
    evidence::canonical(base).to_owned()
}
pub fn explicit(name: &str) -> bool {
    name.contains(std::path::is_separator) || (cfg!(windows) && name.contains(':'))
}
pub fn key(name: &str) -> String {
    if cfg!(windows) && !explicit(name) {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    }
}
fn display(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
fn real(p: &Path) -> Option<PathBuf> {
    fs::canonicalize(p).ok()
}
fn as_target(p: &Path) -> Option<String> {
    let full = display(&real(p)?);
    #[cfg(windows)]
    let full = if let Some(unc) = full.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        full.trim_start_matches(r"\\?\").into()
    };
    #[cfg(windows)]
    if full.eq_ignore_ascii_case(&display(p)) {
        return None;
    }
    (full != display(p)).then_some(full)
}
fn hit(name: &str, full: &Path, rank: usize) -> Option<Hit> {
    let meta = fs::metadata(full);
    #[cfg(unix)]
    let identity = meta.as_ref().ok().map(|m| {
        use std::os::unix::fs::MetadataExt;
        (m.dev(), m.ino())
    });
    #[cfg(windows)]
    let identity = None;
    let file = meta
        .as_ref()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| FileStamp {
            bytes: m.len(),
            modified_ns: m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .and_then(|d| d.as_nanos().try_into().ok()),
        });
    let state = match meta {
        Ok(m) if !m.is_file() => State::NotFile,
        Ok(_) => {
            #[cfg(unix)]
            {
                use rustix::fs::{Access, AtFlags, CWD, accessat};
                if accessat(CWD, full, Access::EXEC_OK, AtFlags::empty()).is_err() {
                    State::NotExecutable
                } else {
                    State::Selected
                }
            }
            #[cfg(windows)]
            {
                State::Selected
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if full.is_symlink() {
                State::BrokenLink
            } else {
                return None;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotADirectory => return None,
        Err(_) => State::Inaccessible,
    };
    let target = if state == State::BrokenLink {
        fs::read_link(full).ok().map(|p| display(&p))
    } else {
        as_target(full)
    };
    let (manager, version) = if state.runs() {
        evidence::infer(name, full, target.as_deref().map(Path::new))
    } else {
        (None, None)
    };
    Some(Hit {
        rank,
        path: display(full),
        state,
        target,
        manager,
        version,
        file,
        identity,
    })
}

#[cfg(any(windows, test))]
fn extensions(raw: &str) -> Vec<String> {
    let mut result = Vec::new();
    for part in raw.split(';') {
        let ext = part.trim().to_ascii_lowercase();
        if let Some(s) = ext.strip_prefix('.')
            && !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_alphanumeric())
            && !result.contains(&ext)
        {
            result.push(ext);
        }
    }
    if result.is_empty() {
        return extensions(".COM;.EXE;.BAT;.CMD");
    }
    result
}

pub struct Scanner {
    pub report: Report,
    dirs: Vec<PathBuf>,
}
impl Scanner {
    pub fn current() -> Result<Self, String> {
        let cwd = env::current_dir()
            .map_err(|_| "Cannot read the current directory. Change to an accessible directory.")?;
        let path = env::var_os("PATH");
        #[cfg(unix)]
        let exts = Vec::new();
        #[cfg(windows)]
        let exts = extensions(&env::var("PATHEXT").unwrap_or_default());
        let mut scan = Self::new(&cwd, path.as_deref(), exts);
        scan.report.markers = [
            "VIRTUAL_ENV",
            "CONDA_PREFIX",
            "PYENV_VERSION",
            "NVM_BIN",
            "FNM_MULTISHELL_PATH",
            "RUSTUP_TOOLCHAIN",
            "JAVA_HOME",
            "ASDF_DIR",
            "MISE_SHELL",
            "VSCODE_PID",
            "TERM_PROGRAM",
            "GIT_INDEX_FILE",
            "CI",
            "SSH_TTY",
        ]
        .into_iter()
        .filter(|k| env::var_os(k).is_some_and(|v| !v.is_empty()))
        .map(String::from)
        .collect();
        Ok(scan)
    }
    fn new(cwd: &Path, path: Option<&std::ffi::OsStr>, exts: Vec<String>) -> Self {
        let mut entries = Vec::new();
        let mut dirs = Vec::new();
        let mut seen = HashMap::new();
        for raw in path.into_iter().flat_map(env::split_paths) {
            #[cfg(windows)]
            if raw.as_os_str().is_empty() {
                continue;
            }
            let mut issues = Vec::new();
            let dir = if raw.as_os_str().is_empty() {
                issues.push(Issue::Empty);
                cwd.to_path_buf()
            } else {
                if raw.is_relative() {
                    issues.push(Issue::Relative);
                }
                cwd.join(&raw)
            };
            let normalized = real(&dir).unwrap_or_else(|| dir.clone());
            if let Some(&first) = seen.get(&normalized) {
                issues.push(Issue::Duplicate(first));
            } else {
                seen.insert(normalized, entries.len() + 1);
            }
            match fs::metadata(&dir) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => issues.push(Issue::Missing),
                Err(_) => issues.push(Issue::Inaccessible),
                Ok(m) if !m.is_dir() => issues.push(Issue::NotDirectory),
                Ok(m) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if m.permissions().mode() & 0o002 != 0 {
                            issues.push(Issue::WorldWritable);
                        }
                    }
                    #[cfg(windows)]
                    let _ = m;
                }
            }
            entries.push(Entry {
                path: display(&dir),
                issues,
            });
            dirs.push(dir);
        }
        Self {
            report: Report {
                schema: SCHEMA,
                captured_at: SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                os: env::consts::OS.into(),
                arch: env::consts::ARCH.into(),
                cwd: display(cwd),
                path_set: path.is_some(),
                path: entries,
                extensions: exts,
                markers: vec![],
                activation: BTreeMap::new(),
                pins: evidence::discover(cwd),
                tools: BTreeMap::new(),
            },
            dirs,
        }
    }
    fn searchable(&self, index: usize) -> bool {
        !self.report.path[index].issues.iter().any(|i| {
            matches!(
                i,
                Issue::Duplicate(_) | Issue::Missing | Issue::NotDirectory | Issue::Inaccessible
            )
        })
    }
    pub fn resolve(&self, name: &str) -> Resolution {
        let mut out = Resolution::default();
        let mut probe = |p: PathBuf, rank| {
            let exts = &self.report.extensions;
            if exts.is_empty()
                || p.extension()
                    .is_some_and(|s| exts.iter().any(|ext| s.eq_ignore_ascii_case(&ext[1..])))
            {
                if let Some(h) = hit(name, &p, rank) {
                    out.push(h);
                }
            } else {
                for ext in exts {
                    let mut file = p.clone().into_os_string();
                    file.push(ext);
                    if let Some(h) = hit(name, Path::new(&file), rank) {
                        out.push(h);
                    }
                }
            }
        };
        if explicit(name) {
            probe(Path::new(&self.report.cwd).join(name), 0);
        } else {
            for (i, dir) in self.dirs.iter().enumerate() {
                if self.searchable(i) {
                    probe(dir.join(name), i + 1);
                }
            }
        }
        out
    }
    fn finish(mut self) -> Report {
        // Purely lexical: don't probe paths supplied by activation variables.
        let venv = if cfg!(windows) { "Scripts" } else { "bin" };
        let conda = if cfg!(windows) { "" } else { "bin" };
        for (marker, dir, commands) in [
            (
                "VIRTUAL_ENV",
                venv,
                &["python", "python3", "pip", "pip3"][..],
            ),
            ("CONDA_PREFIX", conda, &["python", "python3"]),
            ("NVM_BIN", "", &["node"]),
            ("JAVA_HOME", "bin", &["java", "javac"]),
        ] {
            if marker == "CONDA_PREFIX" && self.report.markers.iter().any(|k| k == "VIRTUAL_ENV") {
                continue;
            }
            let Some(root) = env::var_os(marker)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            else {
                continue;
            };
            let expected = root.join(dir);
            for &name in commands {
                let Some(winner) = self.report.tools.get(name).and_then(Resolution::winner) else {
                    continue;
                };
                let matches = |s: &str| {
                    Path::new(s).parent().is_some_and(|d| {
                        d == expected
                            || (cfg!(windows)
                                && display(d).trim_end_matches('\\').eq_ignore_ascii_case(
                                    display(&expected).trim_end_matches('\\'),
                                ))
                    })
                };
                if !matches(&winner.path) && !winner.target.as_deref().is_some_and(matches) {
                    self.report.activation.insert(name.into(), marker.into());
                }
            }
        }
        self.report
    }
    pub fn one(mut self, name: &str) -> Report {
        let name = key(name);
        let resolved = self.resolve(&name);
        self.report.tools.insert(name, resolved);
        self.finish()
    }
    /// Scan directories once, not `number of programs × PATH length` probes.
    pub fn inventory(mut self, all: bool) -> Report {
        if all {
            for (i, dir) in self.dirs.iter().enumerate() {
                if !self.searchable(i) {
                    continue;
                }
                let Ok(iter) = fs::read_dir(dir) else {
                    self.report.path[i].issues.push(Issue::Unreadable);
                    continue;
                };
                let mut files = Vec::new();
                let mut partial = false;
                for entry in iter {
                    let Ok(entry) = entry else {
                        partial = true;
                        continue;
                    };
                    let Ok(name) = entry.file_name().into_string() else {
                        partial = true;
                        continue;
                    };
                    let mut name = key(&name);
                    let mut order = 0;
                    if !self.report.extensions.is_empty() {
                        let Some((n, ext)) = self
                            .report
                            .extensions
                            .iter()
                            .enumerate()
                            .find(|(_, ext)| name.ends_with(ext.as_str()))
                        else {
                            continue;
                        };
                        name.truncate(name.len() - ext.len());
                        order = n;
                    }
                    if !name.is_empty() {
                        files.push((order, name, entry.path()));
                    }
                }
                if partial {
                    self.report.path[i].issues.push(Issue::Unreadable);
                }
                if !self.report.extensions.is_empty() {
                    files.sort_unstable();
                }
                for (_, name, p) in files {
                    if let Some(h) = hit(&name, &p, i + 1)
                        && h.state.runs()
                    {
                        self.report.tools.entry(name).or_default().push(h);
                    }
                }
            }
        }
        // Keep rejected candidates for supported tools, including execute-only directories.
        for name in COMMON
            .iter()
            .copied()
            .chain(self.report.pins.iter().map(|p| p.command.as_str()))
        {
            let res = self.resolve(name);
            if !res.candidates.is_empty() || self.report.pins.iter().any(|p| p.command == name) {
                self.report.tools.insert(name.to_owned(), res);
            }
        }
        self.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pathext_preserves_order_and_sanitizes() {
        assert_eq!(extensions(".CMD;.exe;.Cmd;.;.e/xe"), [".cmd", ".exe"]);
        assert_eq!(extensions("").len(), 4);
    }
    #[test]
    fn unset_differs_from_empty() {
        let cwd = tempfile::tempdir().unwrap();
        let s = Scanner::new(cwd.path(), None, vec![]);
        assert!(!s.report.path_set);
        assert!(s.report.path.is_empty());
    }
    #[cfg(unix)]
    #[test]
    fn empty_relative_and_duplicate() {
        let cwd = tempfile::tempdir().unwrap();
        let s = Scanner::new(cwd.path(), Some(":.:missing".as_ref()), vec![]);
        assert!(s.report.path[0].issues.contains(&Issue::Empty));
        assert!(s.report.path[1].issues.contains(&Issue::Duplicate(1)));
        assert!(s.report.path[2].issues.contains(&Issue::Missing));
    }
}
