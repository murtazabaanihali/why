# Where version hints come from

`why` compares two kinds of **evidence**, not two measured versions. A project file can express a preference. An installation path can suggest which version a command would run. Neither proves what the program will do. The evidence layer does not run the command, source files, consult the environment, load plugins, or make network requests.

## Project files

Starting in the working directory, `why` checks up to 32 directories, including parents. **The nearest directory with a recognized value wins for each tool.** A child `.nvmrc` can replace a parent's Node pin without losing the parent's Python pin. Different files in the same directory can disagree; `why` keeps them both rather than guessing which manager is active. Only the source basename, canonical command and validated version or constraint are retained.

| Files | What counts |
| --- | --- |
| `.nvmrc`, `.node-version`, `.python-version`, `.ruby-version`, `.go-version`, `.java-version`, `.terraform-version`, `.bun-version` | First nonblank, non-comment line, ignoring `#` comments. Numeric versions, including common `v`, `ruby-` and `go` prefixes. Node also recognizes `node`, `stable`, `lts/*` and selected named LTS channels. |
| `.tool-versions` | First version in each recognized tool's entry, not the list of fallbacks. |
| `mise.toml`, `.mise.toml` | Simple string entries under `[tools]`. No evaluation, plugin loading, includes, tables or arrays of versions. |
| `go.mod` | A `toolchain go…` suggestion if present; otherwise `go 1.22` is treated as a minimum (`>=1.22`), not a demand for Go 1.22.x. |
| `rust-toolchain`, `rust-toolchain.toml` | `[toolchain].channel`, including stable, beta, nightly and dated nightly channels. The extensionless file can also be a plain channel name. |
| `package.json` | `packageManager` for npm, pnpm, Yarn or Bun (integrity hash omitted), then `volta`, then `engines`. A package's own `version` is **not** a Node pin. |
| `pyproject.toml` | `[project].requires-python`. |

At most one value per command per file is retained. Tool keys are allowlisted; for example `nodejs` maps to `node`, `golang` to `go`, and `rust` to `rustc`. Versioned Python names such as `python3.12` use Python pins; `cargo` uses the Rust toolchain pin. `pip` and `npm` do not borrow Python and Node versions.

Only the names above are opened. Pin files must be nonempty, regular UTF-8 files of at most **64 KiB**; unreadable files, links, special files, NUL-containing data and unrecognized values are skipped. Reads are capped even if a file grows. On Unix the file is opened with no-follow and nonblocking flags and checked again before reading. The working directory is expected to be a physical path. This is not a filesystem sandbox: parent directories should be stable, and files on mounted filesystems can still incur I/O. Discovery does not stop at a repository boundary. An unsupported or invalid value may leave a recognized parent pin visible.

## Installation hints and comparisons

`why` checks complete path components and the resolved symlink target supplied by the scanner. For example:

- `…/.nvm/versions/node/v20.11.1/bin/node` suggests nvm and Node `20.11.1`. The neighboring `npm` has the same manager hint but **no inferred npm version**.
- `…/.venv/bin/python` pointing to `/usr/bin/python3.12` suggests a virtual environment and Python `3.12`. That is not enough to verify `3.12.4`.
- `…/.pyenv/shims/python`, `…/.asdf/shims/node` and similar dispatchers suggest a manager, **not** the version the shim will choose. A project pin never supplies the installed version.

Recognized layouts include nvm, nvm-windows, fnm, Volta, nodenv, pyenv, pyenv-win, uv, rbenv, goenv, Go SDKs, asdf, mise, rustup, SDKMAN, common JDK directories and Homebrew's Cellar. Scoop and Chocolatey shim locations and WindowsApps aliases are hints, not evidence of runtime versions. Some directories, such as Conda environments, suggest only a manager. Custom roots, renamed binaries, wrappers, prereleases and unsupported layouts can leave either hint unknown. A number elsewhere in a checkout or parent path is not version evidence.

Comparisons use whole numeric components, not string prefixes: `20.1` matches `20.1.4`, not `20.10.0`. `20.x`, `20.*` and simple `>=` minima are also understood. A shorter observation can rule out a different major or minor but cannot prove an unseen patch. Numeric values support up to three components of one to five digits. Some short constraints (up to 64 bytes), such as `^18 || >=20` or `>=3.11,<4`, are shown but not evaluated. Symbolic channels, complex ranges and insufficient evidence mean **unknown**, not mismatch. This is not a full semver, PEP 440 or manager-specific resolver.
