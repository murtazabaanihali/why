use super::{
    Pin, canonical,
    version::{constraint, numeric},
};
use std::{fs, io::Read, path::Path};

const MAX_BYTES: u64 = 64 * 1024;
const MAX_DIRECTORIES: usize = 32;
const SOURCES: &[&str] = &[
    ".nvmrc",
    ".node-version",
    ".python-version",
    ".ruby-version",
    ".go-version",
    ".java-version",
    ".terraform-version",
    ".bun-version",
    ".tool-versions",
    "go.mod",
    "rust-toolchain",
    "rust-toolchain.toml",
    "package.json",
    "pyproject.toml",
    "mise.toml",
    ".mise.toml",
];

fn regular(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            // FILE_ATTRIBUTE_REPARSE_POINT
            return false;
        }
    }
    metadata.is_file() && (1..=MAX_BYTES).contains(&metadata.len())
}

fn read_pin(path: &Path) -> Option<String> {
    if !regular(&fs::symlink_metadata(path).ok()?) {
        return None;
    }
    // Recheck after opening. A replacement symlink or FIFO must not redirect or
    // block the read between the initial type check and open.
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    if !regular(&file.metadata().ok()?) {
        return None;
    }
    let mut text = String::new();
    let bytes = file.take(MAX_BYTES + 1).read_to_string(&mut text).ok()?;
    (bytes <= MAX_BYTES as usize && !text.contains('\0')).then_some(text)
}

/// Per command, keep valid sources from its nearest directory only. A parent
/// can still supply other tools. Do not choose between competing managers.
pub fn discover(cwd: &Path) -> Vec<Pin> {
    let mut pins = Vec::<Pin>::new();
    // The scanner supplies the physical working directory. Reject a logical
    // path through a link rather than reading a redirected descendant first.
    if cwd.ancestors().any(Path::is_symlink) {
        return pins;
    }
    for dir in cwd.ancestors().take(MAX_DIRECTORIES) {
        if dir.as_os_str().is_empty() {
            break;
        }
        let nearer = pins.len();
        for &source in SOURCES {
            let Some(text) = read_pin(&dir.join(source)) else {
                continue;
            };
            parse(source, &text, |command, wanted| {
                if !pins[..nearer].iter().any(|p| p.command == command)
                    && !pins[nearer..]
                        .iter()
                        .any(|p| p.command == command && p.source == source)
                {
                    pins.push(Pin {
                        command: command.into(),
                        source: source.into(),
                        wanted: wanted.into(),
                    });
                }
            });
        }
    }
    pins
}

// Tool names become command lookups in the scanner. Never copy an arbitrary
// plugin/key from a project into the command set.
fn tool(key: &str) -> Option<&str> {
    match canonical(key) {
        name @ ("node" | "npm" | "pnpm" | "yarn" | "bun" | "deno" | "python" | "uv" | "ruby"
        | "go" | "java" | "rustc" | "terraform" | "php" | "perl" | "elixir" | "zig"
        | "dotnet" | "kotlin" | "gradle" | "flutter" | "dart" | "swift" | "lua") => Some(name),
        _ => None,
    }
}

fn clean(value: &str) -> Option<&str> {
    let value = value.split('#').next()?.trim();
    (!value.is_empty()).then_some(value)
}

fn pin_value<'a>(command: &str, value: &'a str) -> Option<&'a str> {
    match command {
        "node"
            if matches!(
                value,
                "lts/*"
                    | "node"
                    | "stable"
                    | "lts/hydrogen"
                    | "lts/iron"
                    | "lts/jod"
                    | "lts/krypton"
            ) =>
        {
            Some(value)
        }
        "rustc" if matches!(value, "nightly" | "beta" | "stable") => Some(value),
        "rustc" if value.starts_with("nightly-") => {
            let date = &value.as_bytes()[8..];
            (date.len() == 10
                && date.iter().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 {
                        *b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                }))
            .then_some(value)
        }
        "ruby" => numeric(value.strip_prefix("ruby-").unwrap_or(value)),
        "go" => numeric(value.strip_prefix("go").unwrap_or(value)),
        _ => numeric(value),
    }
}

fn parse(source: &str, text: &str, mut add: impl FnMut(&str, &str)) {
    match source {
        ".tool-versions" => {
            for line in text.lines().filter_map(clean) {
                let mut fields = line.split_ascii_whitespace();
                if let Some(command) = fields.next().and_then(tool)
                    && let Some(value) = fields.next().and_then(|v| pin_value(command, v))
                {
                    add(command, value);
                }
            }
        }
        "go.mod" => {
            let mut minimum = None;
            for line in text.lines() {
                let mut fields = line.split("//").next().unwrap().split_ascii_whitespace();
                match (fields.next(), fields.next(), fields.next()) {
                    (Some("toolchain"), Some(tool), None) => {
                        if let Some(v) = tool.strip_prefix("go").and_then(numeric) {
                            add("go", v);
                            return;
                        }
                    }
                    (Some("go"), Some(v), None) => minimum = numeric(v),
                    _ => {}
                }
            }
            if let Some(v) = minimum {
                add("go", &format!(">={v}"));
            }
        }
        "package.json" => package(text, add),
        "rust-toolchain.toml"
        | "rust-toolchain"
        | "pyproject.toml"
        | "mise.toml"
        | ".mise.toml" => {
            if source == "rust-toolchain"
                && let Some(v) = pin_value("rustc", text.trim())
            {
                add("rustc", v);
                return;
            }
            let Ok(doc) = text.parse::<toml::Table>() else {
                return;
            };
            match source {
                "pyproject.toml" => {
                    if let Some(v) = doc
                        .get("project")
                        .and_then(|p| p.get("requires-python"))
                        .and_then(|v| v.as_str())
                        .filter(|v| constraint(v))
                    {
                        add("python", v);
                    }
                }
                "mise.toml" | ".mise.toml" => {
                    if let Some(tools) = doc.get("tools").and_then(|t| t.as_table()) {
                        for (key, value) in tools {
                            if let Some(command) = tool(key)
                                && let Some(v) = value.as_str().and_then(|v| pin_value(command, v))
                            {
                                add(command, v);
                            }
                        }
                    }
                }
                _ => {
                    if let Some(v) = doc
                        .get("toolchain")
                        .and_then(|t| t.get("channel"))
                        .and_then(|c| c.as_str())
                        .and_then(|v| pin_value("rustc", v))
                    {
                        add("rustc", v);
                    }
                }
            }
        }
        _ => {
            let command = match source {
                ".nvmrc" | ".node-version" => "node",
                ".python-version" => "python",
                ".ruby-version" => "ruby",
                ".go-version" => "go",
                ".java-version" => "java",
                ".terraform-version" => "terraform",
                ".bun-version" => "bun",
                _ => return,
            };
            if let Some(value) = text
                .lines()
                .find_map(clean)
                .and_then(|v| pin_value(command, v))
            {
                add(command, value);
            }
        }
    }
}

// Corepack may append an integrity hash. Only report the version itself.
fn package_version(version: &str) -> Option<&str> {
    let Some((version, integrity)) = version.split_once('+') else {
        return numeric(version);
    };
    let (kind, hash) = integrity.split_once('.')?;
    let length = match kind {
        "sha224" => 56,
        "sha256" => 64,
        "sha384" => 96,
        "sha512" => 128,
        _ => return None,
    };
    numeric(version).filter(|_| hash.len() == length && hash.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn package(text: &str, mut add: impl FnMut(&str, &str)) {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    if let Some((manager @ ("npm" | "pnpm" | "yarn" | "bun"), version)) = doc["packageManager"]
        .as_str()
        .and_then(|s| s.split_once('@'))
        && let Some(v) = package_version(version)
    {
        add(manager, v);
    }
    for name in ["node", "npm", "pnpm", "yarn", "bun"] {
        if let Some(v) = doc["volta"][name]
            .as_str()
            .and_then(numeric)
            .or_else(|| doc["engines"][name].as_str().filter(|v| constraint(v)))
        {
            add(name, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(source: &str, text: &str) -> Vec<(String, String)> {
        let mut pins = vec![];
        parse(source, text, |c, v| pins.push((c.into(), v.into())));
        pins
    }

    #[test]
    fn nearest_valid_sources_per_command_win_without_hiding_other_tools() {
        let root = tempfile::tempdir().unwrap();
        let child = root.path().canonicalize().unwrap().join("sub/project");
        fs::create_dir_all(&child).unwrap();
        fs::write(
            root.path().join(".tool-versions"),
            "nodejs 16\npython 3.10.1\nruby 3.3.1\n",
        )
        .unwrap();
        fs::write(child.join(".nvmrc"), " # project\r\nv20.3.1 # preferred\n").unwrap();
        fs::write(child.join(".node-version"), "22").unwrap();
        fs::write(child.join(".python-version"), "$(invalid)").unwrap();
        fs::write(child.join(".tool-versions"), "ruby 3.3.2\nruby 3.3.1\n").unwrap();
        let pins = discover(&child);
        let pins: Vec<_> = pins
            .iter()
            .filter(|p| matches!(p.command.as_str(), "node" | "python" | "ruby"))
            .map(|p| (p.command.as_str(), p.source.as_str(), p.wanted.as_str()))
            .collect();
        assert_eq!(
            pins,
            [
                ("node", ".nvmrc", "20.3.1"),
                ("node", ".node-version", "22"),
                ("ruby", ".tool-versions", "3.3.2"),
                ("python", ".tool-versions", "3.10.1"),
            ]
        );
    }

    #[test]
    fn depth_and_read_limits_are_hard_caps_not_truncation() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(".nvmrc");
        fs::write(&path, format!("22\n{}", " ".repeat(MAX_BYTES as usize - 3))).unwrap();
        assert!(read_pin(&path).is_some());
        let child = root
            .path()
            .canonicalize()
            .unwrap()
            .join("x/".repeat(MAX_DIRECTORIES));
        fs::create_dir_all(&child).unwrap();
        assert!(discover(&child).is_empty());
        assert_eq!(discover(child.parent().unwrap())[0].wanted, "22");
        fs::write(&path, format!("22\n{}", " ".repeat(MAX_BYTES as usize))).unwrap();
        assert!(read_pin(&path).is_none());
        for bad in [&b"20\n\xff"[..], b"20\n\0", b""] {
            fs::write(&path, bad).unwrap();
            assert!(read_pin(&path).is_none());
        }
        assert!(read_pin(root.path()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn special_files_are_not_read_or_followed() {
        use std::os::unix::{fs::symlink, net::UnixListener};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(".nvmrc");
        fs::write(root.path().join("secret"), "22").unwrap();
        symlink("secret", &path).unwrap();
        assert!(read_pin(&path).is_none());
        fs::create_dir_all(root.path().join("real/child")).unwrap();
        fs::write(root.path().join("real/child/.node-version"), "18").unwrap();
        symlink("real", root.path().join("redirect")).unwrap();
        assert!(discover(&root.path().join("redirect/child")).is_empty());
        let socket = root.path().join(".node-version");
        let _listener = UnixListener::bind(&socket).unwrap();
        assert!(read_pin(&socket).is_none());
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{CWD, Mode, mkfifoat};
            let fifo = root.path().join(".python-version");
            mkfifoat(CWD, &fifo, Mode::RUSR | Mode::WUSR).unwrap();
            assert!(read_pin(&fifo).is_none());
        }
    }

    #[test]
    fn reads_known_forms_without_echoing_other_fields() {
        for (source, text, command, wanted) in [
            (".nvmrc", "lts/*\n", "node", "lts/*"),
            (".python-version", "3.12.1\n3.11.9", "python", "3.12.1"),
            (".ruby-version", "ruby-3.3.1", "ruby", "3.3.1"),
            (
                ".tool-versions",
                "# comment\nnodejs\tv20.1.4 system # fallback\n",
                "node",
                "20.1.4",
            ),
            (".tool-versions", "golang 1.23.1", "go", "1.23.1"),
            (
                "go.mod",
                "module private.example/thing\ngo 1.22 // minimum\n",
                "go",
                ">=1.22",
            ),
            ("go.mod", "go 1.22\ntoolchain go1.23.3\n", "go", "1.23.3"),
            (
                "rust-toolchain",
                "nightly-2025-10-13\n",
                "rustc",
                "nightly-2025-10-13",
            ),
            (
                "rust-toolchain",
                "[toolchain]\nchannel = 'stable'",
                "rustc",
                "stable",
            ),
            (
                "rust-toolchain.toml",
                "[toolchain]\nchannel = '1.84.0'\nprofile = 'minimal'",
                "rustc",
                "1.84.0",
            ),
            (
                "pyproject.toml",
                "[project]\nrequires-python = '>=3.10, <4'",
                "python",
                ">=3.10, <4",
            ),
            (
                "mise.toml",
                "[tools]\nrust = '1.80'\n[env]\nTOKEN = 'secret'",
                "rustc",
                "1.80",
            ),
            (
                "package.json",
                r#"{"engines":{"node":"^18 || >=20"}, "scripts":{"node":"arbitrary"}}"#,
                "node",
                "^18 || >=20",
            ),
        ] {
            assert_eq!(
                values(source, text),
                [(command.to_owned(), wanted.to_owned())],
                "{source}"
            );
        }
    }

    #[test]
    fn package_versions_and_node_versions_are_not_interchangeable() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{
          "name": "private", "version": "99.99.99",
          "packageManager": "pnpm@9.1.2+sha224.d34db33fd34db33fd34db33fd34db33fd34db33fd34db33fd34db33f",
          "engines": {"node": ">=18", "npm": ">=8", "pnpm": ">=9"},
          "volta": {"node": "20.15.1"}
        }"#,
        )
        .unwrap();
        let pins = discover(&dir.path().canonicalize().unwrap());
        let package: Vec<_> = pins
            .iter()
            .filter(|p| {
                p.source == "package.json" && matches!(p.command.as_str(), "pnpm" | "node" | "npm")
            })
            .map(|p| (p.command.as_str(), p.wanted.as_str()))
            .collect();
        assert_eq!(
            package,
            [("pnpm", "9.1.2"), ("node", "20.15.1"), ("npm", ">=8")]
        );
    }

    #[test]
    fn rejects_unknown_keys_malformed_documents_and_untrusted_values() {
        for (source, text) in [
            (".env", "20"),
            (".nvmrc", "$(cat secret)"),
            (".ruby-version", "3.1\x1b[32m"),
            (".python-version", "3.12; echo pwned"),
            (
                ".tool-versions",
                "../../bin/other 1.0\nunknown 2.0\nnodejs ref:secret\npython path:/private",
            ),
            (
                "go.mod",
                "// go 1.3\nrequire go 1.4\ntoolchain go1.21-SECRET",
            ),
            ("rust-toolchain", "nightly-1234-secret"),
            ("rust-toolchain.toml", "[toolchain]\npath = '/private'"),
            (
                "rust-toolchain.toml",
                "[toolchain]\nchannel = '1.80'\nbroken",
            ),
            (
                ".mise.toml",
                "[tools]\n'evil:private' = '1.2'\nnode = '{{shell}}'",
            ),
            ("package.json", r#"{"engines":{"node":"18"},"x":}"#),
            (
                "package.json",
                r#"{"engines":{"node":"18\nSECRET"},"packageManager":"./bad@1.0.0"}"#,
            ),
        ] {
            assert!(values(source, text).is_empty(), "{source}: {text}");
        }
    }
}
