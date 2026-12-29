//! Offline hints only. No executable, shell, or version manager is invoked.

mod install;
mod pins;
mod version;

pub use install::infer;
pub use pins::discover;
pub use version::matches;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pin {
    pub command: String,
    pub source: String,
    pub wanted: String,
}

/// Name of the toolchain for pin lookup. Package managers have their own versions.
pub fn canonical(command: &str) -> &str {
    let command = command.strip_suffix(".exe").unwrap_or(command);
    match command {
        "nodejs" => "node",
        "golang" => "go",
        "cargo" | "rust" => "rustc",
        "javac" => "java",
        name if python_suffix(name).is_some() => "python",
        _ => command,
    }
}

fn python_suffix(name: &str) -> Option<&str> {
    let suffix = name.strip_prefix("python")?;
    if !matches!(suffix.split('.').next()?, "2" | "3") || suffix.matches('.').count() > 1 {
        return None;
    }
    version::numeric(suffix)
}

pub fn advice(command: &str) -> &'static str {
    match canonical(command) {
        "node" | "npm" | "npx" => {
            "Check your Node.js installation and put its bin directory or version-manager shims on PATH."
        }
        "pnpm" | "yarn" => {
            "Check the project's packageManager setting and whether the package manager or its Corepack shim is on PATH."
        }
        "bun" => "Check the Bun installation and its .bun/bin directory on PATH.",
        "deno" => "Check the Deno installation and its .deno/bin directory on PATH.",
        "python" | "pip" | "pip3" => {
            "Check for python3, activate the project's virtual environment, or check your Python manager's shims on PATH."
        }
        "ruby" | "gem" | "bundle" | "bundler" => {
            "Check the project's Ruby version and put the matching Ruby bin directory or manager shims on PATH."
        }
        "go" | "gofmt" => {
            "Check the Go installation's bin directory on PATH; go install tools use GOBIN or GOPATH/bin."
        }
        "rustc" | "rustup" | "rustfmt" => {
            "Check the rustup toolchain and the Cargo bin directory (usually .cargo/bin) on PATH."
        }
        "java" | "jar" | "javadoc" => {
            "Check that a JDK is installed and its JAVA_HOME/bin directory is on PATH."
        }
        _ => {
            "Check the command spelling, installation, and whether its executable directory is on PATH."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_toolchain_specific() {
        for alias in ["python2", "python3", "python3.12", "python3.exe"] {
            assert_eq!(canonical(alias), "python");
        }
        assert_eq!(canonical("nodejs"), "node");
        assert_eq!(canonical("golang"), "go");
        assert_eq!(canonical("cargo"), "rustc");
        assert_eq!(canonical("javac"), "java");
        for other in [
            "python-config",
            "python3-next",
            "python3.1.2",
            "pip",
            "npm",
            "node-env",
        ] {
            assert_eq!(canonical(other), other);
        }
    }

    #[test]
    fn advice_is_static_and_specific() {
        assert!(advice("python3").contains("virtual environment"));
        assert!(advice("cargo").contains("rustup"));
        assert!(advice("nodejs").contains("Node.js"));
        assert_eq!(advice("arbitrary\ntext"), advice("unknown"));
    }
}
