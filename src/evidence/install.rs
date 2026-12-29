use super::{canonical, python_suffix, version::numeric};
use std::path::Path;

type Hint<'a> = (Option<&'static str>, Option<&'a str>);

/// Use only the supplied path and resolved target, never executable contents.
pub fn infer(
    command: &str,
    path: &Path,
    target: Option<&Path>,
) -> (Option<String>, Option<String>) {
    let name = Path::new(command)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(command);
    let command = canonical(name);
    let source = tail(path);
    let resolved = target.map(tail);
    if let Some(manager) = shim(&source).or_else(|| resolved.as_ref().and_then(shim)) {
        return (Some(manager.into()), None);
    }
    let (origin, source_version) = installation(command, &source);
    let (manager, version) = match resolved {
        Some(link) => {
            let (dest, v) = installation(command, &link);
            // A virtual environment often links to an interpreter outside it.
            // Keep its identity but take the version from the resolved file.
            (origin.or(dest), v)
        }
        None => (origin, source_version),
    };
    (manager.map(str::to_owned), version.map(str::to_owned))
}

// Match complete components anchored at the executable, not arbitrary substrings
// in the user's home, checkout name or directory names elsewhere on PATH.
fn tail(path: &Path) -> [&str; 7] {
    let mut parts = [""; 7];
    for (slot, part) in parts.iter_mut().rev().zip(path.iter().rev()) {
        *slot = part.to_str().unwrap_or("");
    }
    parts[6] = parts[6].strip_suffix(".exe").unwrap_or(parts[6]);
    parts
}

fn shim(parts: &[&str; 7]) -> Option<&'static str> {
    match *parts {
        [.., ".pyenv" | "pyenv" | "pyenv-win", "shims", _] => Some("pyenv"),
        [.., "scoop", "shims", _] => Some("Scoop"),
        [.., "chocolatey", "bin", _] => Some("Chocolatey"),
        [.., "Microsoft", "WindowsApps", _] => Some("Windows app alias"),
        [.., ".nodenv" | "nodenv", "shims", _] => Some("nodenv"),
        [.., ".rbenv" | "rbenv", "shims", _] => Some("rbenv"),
        [.., ".goenv" | "goenv", "shims", _] => Some("goenv"),
        [.., ".asdf" | "asdf", "shims", _] => Some("asdf"),
        [.., ".mise" | "mise", "shims", _] => Some("mise"),
        [.., ".volta" | "Volta", "bin", _] => Some("volta"),
        [
            ..,
            ".cargo",
            "bin",
            "rustc" | "cargo" | "rustfmt" | "rustup" | "rustdoc",
        ] => Some("rustup"),
        _ => None,
    }
}

fn installation<'a>(command: &str, parts: &[&'a str; 7]) -> Hint<'a> {
    let file = parts[6];
    let same_tool = canonical(file) == command;
    let for_tool =
        |name: &str, v: &'a str| numeric(v).filter(|_| same_tool && canonical(name) == command);
    let (manager, version) = match *parts {
        [.., ".nvm" | "nvm", "versions", "node", v, "bin", _] => ("nvm", for_tool("node", v)),
        [.., "nvm", v, _] if v.starts_with('v') && numeric(v).is_some() => {
            ("nvm-windows", for_tool("node", v))
        }
        [.., "pyenv-win", "versions", v, _] => ("pyenv", for_tool("python", v)),
        [.., "fnm", "node-versions", v, "installation", _] => ("fnm", for_tool("node", v)),
        [.., "Java", jdk, "bin", _] if jdk.starts_with("jdk-") => {
            ("JDK", for_tool("java", &jdk[4..]))
        }
        [
            ..,
            "JavaVirtualMachines",
            bundle,
            "Contents",
            "Home",
            "bin",
            _,
        ] => {
            let v = bundle
                .strip_prefix("jdk-")
                .and_then(|s| s.strip_suffix(".jdk"))
                .and_then(|v| for_tool("java", v));
            ("JDK", v)
        }
        [
            ..,
            ".fnm" | "fnm",
            "node-versions",
            v,
            "installation",
            "bin",
            _,
        ] => ("fnm", for_tool("node", v)),
        [.., ".volta", "tools", "image", tool, v, "bin", _] => ("volta", for_tool(tool, v)),
        [.., ".nodenv" | "nodenv", "versions", v, "bin", _] => ("nodenv", for_tool("node", v)),
        [.., ".pyenv" | "pyenv", "versions", v, "bin", _] => ("pyenv", for_tool("python", v)),
        [.., ".rbenv" | "rbenv", "versions", v, "bin", _] => ("rbenv", for_tool("ruby", v)),
        [.., ".goenv" | "goenv", "versions", v, "bin", _] => ("goenv", for_tool("go", v)),
        [.., ".asdf" | "asdf", "installs", tool, v, "bin", _] => ("asdf", for_tool(tool, v)),
        [
            ..,
            ".asdf" | "asdf",
            "installs",
            "golang",
            v,
            "go",
            "bin",
            _,
        ] => ("asdf", for_tool("go", v)),
        [.., ".mise" | "mise", "installs", tool, v, "bin", _] => ("mise", for_tool(tool, v)),
        [.., ".rustup", "toolchains", channel, "bin", _] => {
            let v = match channel.split_once('-') {
                Some((v, host))
                    if host.starts_with("x86_64-")
                        || host.starts_with("aarch64-")
                        || host.starts_with("i686-") =>
                {
                    v
                }
                _ => channel,
            };
            ("rustup", for_tool("rustc", v))
        }
        [.., ".sdkman", "candidates", tool, v, "bin", _] => {
            let v = match (tool, v.split_once('-')) {
                (
                    "java",
                    Some((
                        version,
                        "tem" | "amzn" | "zulu" | "librca" | "open" | "oracle" | "graalce",
                    )),
                ) => version,
                _ => v,
            };
            ("SDKMAN", for_tool(tool, v))
        }
        [.., "uv", "python", runtime, "bin", _] => {
            let version = runtime
                .strip_prefix("cpython-")
                .and_then(|tag| tag.split_once('-'))
                .and_then(|(v, _)| for_tool("python", v));
            ("uv", version)
        }
        [.., "Cellar", formula, release, "bin" | "sbin", _]
        | [.., "Cellar", formula, release, "libexec", "bin", _] => {
            let tool = formula
                .split_once('@')
                .filter(|(_, v)| numeric(v).is_some())
                .map_or(formula, |(name, _)| name);
            let v = release
                .split_once('_')
                .filter(|(_, n)| numeric(n).is_some())
                .map_or(release, |(v, _)| v);
            ("Homebrew", for_tool(tool, v))
        }
        [.., "opt", "homebrew", "bin" | "sbin", _] | [.., ".linuxbrew", "bin" | "sbin", _] => {
            ("Homebrew", None)
        }
        [.., ".venv" | "venv", "bin" | "Scripts", _] => ("venv", None),
        [.., "anaconda3" | "miniconda3" | "miniforge3", "bin", _]
        | [
            ..,
            "anaconda3" | "miniconda3" | "miniforge3" | ".conda",
            "envs",
            _,
            "bin",
            _,
        ] => ("conda", None),
        [.., "sdk", v, "bin", _] if v.strip_prefix("go").and_then(numeric).is_some() => {
            ("Go SDK", for_tool("go", &v[2..]))
        }
        [.., ".cargo", "bin", _] => ("cargo", None),
        [.., ".bun", "bin", _] => ("bun", None),
        [.., ".deno", "bin", _] => ("deno", None),
        [.., "node_modules", ".bin", _] => ("node_modules", None),
        _ => ("", None),
    };
    let filename_version = match command {
        "python" => python_suffix(file).filter(|v| v.contains('.')),
        _ => None,
    };
    (
        (!manager.is_empty()).then_some(manager),
        version.or(filename_version),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_manager_layouts() {
        for (name, p, manager, v) in [
            (
                "node",
                "nvm/v20.11.1/node.exe",
                "nvm-windows",
                Some("20.11.1"),
            ),
            (
                "python",
                "pyenv-win/versions/3.12.5/python.exe",
                "pyenv",
                Some("3.12.5"),
            ),
            (
                "python",
                "Microsoft/WindowsApps/python.exe",
                "Windows app alias",
                None,
            ),
            ("java", "Java/jdk-21/bin/java.exe", "JDK", Some("21")),
            (
                "java",
                "JavaVirtualMachines/jdk-17.0.1.jdk/Contents/Home/bin/java",
                "JDK",
                Some("17.0.1"),
            ),
        ] {
            let hint = infer(name, Path::new(p), None);
            assert_eq!(hint.0.as_deref(), Some(manager));
            assert_eq!(hint.1.as_deref(), v);
        }
    }

    #[test]
    fn versions_are_anchored_to_matching_install_layouts() {
        for (name, path, manager, version) in [
            (
                "python3",
                "/u/.local/share/uv/python/cpython-3.12.2-linux-x86_64-gnu/bin/python3.12",
                "uv",
                "3.12.2",
            ),
            (
                "node",
                "/home/u/.nvm/versions/node/v20.17.0/bin/node",
                "nvm",
                "20.17.0",
            ),
            (
                "node",
                "/u/.fnm/node-versions/v18.1.2/installation/bin/node",
                "fnm",
                "18.1.2",
            ),
            (
                "node",
                "/u/.volta/tools/image/node/22.1.0/bin/node",
                "volta",
                "22.1.0",
            ),
            (
                "python3",
                "/u/.pyenv/versions/3.12.3/bin/python3",
                "pyenv",
                "3.12.3",
            ),
            (
                "ruby",
                "/u/.rbenv/versions/3.3.0/bin/ruby",
                "rbenv",
                "3.3.0",
            ),
            (
                "go",
                "/u/.asdf/installs/golang/1.23.1/go/bin/go",
                "asdf",
                "1.23.1",
            ),
            (
                "node",
                "/u/.asdf/installs/nodejs/22.1.2/bin/node",
                "asdf",
                "22.1.2",
            ),
            (
                "python",
                "/u/.local/share/mise/installs/python/3.13.0/bin/python",
                "mise",
                "3.13.0",
            ),
            (
                "cargo",
                "/u/.rustup/toolchains/1.78.0-x86_64-unknown-linux-gnu/bin/cargo",
                "rustup",
                "1.78.0",
            ),
            (
                "java",
                "/u/.sdkman/candidates/java/21.0.1-tem/bin/java",
                "SDKMAN",
                "21.0.1",
            ),
            ("go", "/u/sdk/go1.22.7/bin/go", "Go SDK", "1.22.7"),
            (
                "python3",
                "/opt/homebrew/Cellar/python@3.12/3.12.1_2/bin/python3.12",
                "Homebrew",
                "3.12.1",
            ),
        ] {
            assert_eq!(
                infer(name, Path::new(path), None),
                (Some(manager.into()), Some(version.into())),
                "{path}"
            );
        }
    }

    #[test]
    fn symlinks_can_give_stronger_evidence_than_the_lookup_name() {
        for (name, path, target, manager, version) in [
            (
                "python3",
                "/usr/bin/python3",
                "/usr/bin/python3.12",
                None,
                "3.12",
            ),
            (
                "python",
                "/repo/.venv/bin/python",
                "/usr/bin/python3.11",
                Some("venv"),
                "3.11",
            ),
            (
                "/usr/local/bin/node",
                "/usr/local/bin/node",
                "/opt/homebrew/Cellar/node@20/20.6.2/bin/node",
                Some("Homebrew"),
                "20.6.2",
            ),
            (
                "node",
                "/u/.nvm/versions/node/v18/bin/node",
                "/u/.nvm/versions/node/v20/bin/node",
                Some("nvm"),
                "20",
            ),
        ] {
            assert_eq!(
                infer(name, Path::new(path), Some(Path::new(target))),
                (manager.map(str::to_owned), Some(version.into())),
                "{path}"
            );
        }
    }

    #[test]
    fn never_infers_a_version_from_a_shim_or_sibling_runtime() {
        for (command, path, manager) in [
            ("python3.12", "/u/.pyenv/shims/python3.12", "pyenv"),
            ("node", "/u/.asdf/shims/node", "asdf"),
            ("go", "/u/.local/share/mise/shims/go", "mise"),
            ("cargo", "/u/.cargo/bin/cargo", "rustup"),
            ("node", "/u/.volta/bin/node", "volta"),
            ("npm", "/u/.nvm/versions/node/v22.0.0/bin/npm", "nvm"),
            ("pip", "/u/.pyenv/versions/3.12.4/bin/pip", "pyenv"),
            ("gem", "/u/.rbenv/versions/3.3.2/bin/gem", "rbenv"),
            ("npm", "/usr/local/Cellar/node/20.6.0/bin/npm", "Homebrew"),
            ("ruby", "/u/.asdf/installs/nodejs/20/bin/ruby", "asdf"),
            (
                "rustc",
                "/u/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc",
                "rustup",
            ),
            (
                "node",
                "/u/.nvm/versions/node/v18.1.2-custom/bin/node",
                "nvm",
            ),
        ] {
            assert_eq!(
                infer(command, Path::new(path), None),
                (Some(manager.into()), None),
                "{path}"
            );
        }
        for (source, target) in [
            ("/u/.pyenv/shims/python", "/usr/bin/python3.12"),
            ("/usr/bin/python3.12", "/u/.pyenv/shims/python"),
        ] {
            assert_eq!(
                infer("python", Path::new(source), Some(Path::new(target))),
                (Some("pyenv".into()), None)
            );
        }
    }

    #[test]
    fn unrelated_numbers_and_substrings_are_not_evidence() {
        for path in [
            "/tmp/build-3.10.7/bin/node",
            "/repo/versions/node/v18/bin/node",
            "/repo/my-nvm/versions/node/v18/bin/node",
            "/repo/.nvm/versions/node/v18/checkout/bin/node",
            "/opt/20.11.1/bin/node",
            "/tmp/.pyenv-backup/shims/node",
            "/usr/bin/node",
        ] {
            assert_eq!(infer("node", Path::new(path), None), (None, None), "{path}");
        }
        assert_eq!(
            infer(
                "node",
                Path::new("/usr/bin/node"),
                Some(Path::new("/usr/bin/python3.12"))
            ),
            (None, None)
        );
    }
}
