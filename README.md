<div align="center">

# ╱╱ why

**Stop guessing. Know what runs.**

Explain a command. Find PATH conflicts. Compare the terminal that works with the one that doesn't.

[Install](#install) · [Compare environments](#compare-environments) · [CLI](#cli) · [Keyboard](#keyboard) · [Privacy](#privacy) · [Contribute](CONTRIBUTING.md)

</div>

![why inspecting a Node version mismatch, showing the winner and a compatible shadowed installation](assets/inspect.png)

Your terminal finds Node 22. Your editor finds Node 18. Both are in the same project, and both can see the same `.nvmrc`. **Which directory won, what changed, and what should you fix?**

`why` traces external commands without running them. It works natively on Linux, macOS and Windows. One Rust binary, no daemon, no telemetry, no AI, no network service. Built with Clap, Ratatui and Crossterm.

## Compare environments

```sh
# In the terminal that works
why snapshot terminal

# In the editor's terminal, in the same project
why diff terminal live --command node
```

![Compare showing a PATH priority reversal and the resulting change in Node version hints](assets/compare.png)

Both installations are still there. Their **order reversed**. Check where the editor inherits its PATH and which startup files initialize your manager. Reinstalling Node won't fix that ordering.

- **Capture once, investigate later.** A snapshot inventories discoverable executables, including your own tools. You don't need to know the suspect command in advance.
- **See causes, not just strings.** Separate changed winners, new or missing directories, priority reversals, changed link targets, altered file metadata, and changes to fallback candidates. Inserting one directory doesn't turn every shifted index into a new conflict.
- **Compare the right context.** See project pins, working directory, platform, PATH health, Windows extension order and selected environment markers. No full environment dump.

```sh
why snapshot editor               # save the second side too
why diff terminal editor          # compare two saved environments, offline
why diff terminal editor --all    # don't fold long lists of changes
why diff terminal live --share    # reduced report for an issue
why snapshots                     # list saved names
why remove editor                 # delete this snapshot
```

See the [field guide](docs/field-guide.md) for Git hooks, GUI apps, CI, and missing commands. `live` always means the current process environment, not another open terminal.

## Install

### Quick install

Install the latest stable [release](https://github.com/murtazabaanihali/why/releases) without cloning the repo or installing Rust. **Before the first release, use [Cargo](#build-from-source) instead.**

**Linux (glibc) / macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/murtazabaanihali/why/main/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/murtazabaanihali/why/main/install.ps1 | iex
```

These commands run [install.sh](install.sh) or [install.ps1](install.ps1) from `main`. The script detects x86-64 or ARM64 and verifies the archive's SHA-256 before replacing the binary. Prefer not to run downloaded code directly? Use the manual steps below.

The default install directory is `~/.local/bin` on Unix or `%LOCALAPPDATA%\Programs\why` on Windows. Add it to PATH if needed, then run `why --version`. The scripts don't edit your shell profile or PATH. See [installer options](docs/releasing.md#verify-downloads-and-installers) to pin a version or choose a different install directory.

### Manual install

1. From [GitHub Releases](https://github.com/murtazabaanihali/why/releases), download the [archive for your OS and CPU](docs/releasing.md#before-tagging) and its matching `.sha256` file.
2. [Verify the checksum](docs/releasing.md#verify-downloads-and-installers) before extracting. Checksums detect corruption, not a compromised release.
3. Extract the archive and move `why` (Windows: `why.exe`) into a directory on PATH. Run `why --version` to verify.

### Build from source

With [stable Rust](https://rustup.rs/), install directly from GitHub, even before the first release:

```sh
cargo install --locked --git https://github.com/murtazabaanihali/why
```

Already have a checkout? Run `./install.sh --source` on Linux/macOS, `.\install.ps1 -Source` on Windows, or run Cargo yourself:

```sh
cargo install --locked --path .
```

Cargo installs into its bin directory (normally `~/.cargo/bin`). Remove it with `cargo uninstall why`. To try it without installing, run `cargo run --locked -- node` or `cargo run --locked` for the TUI.

## CLI

| Question | Run |
| --- | --- |
| Which external executable wins? | `why python` |
| Which directories were searched? | `why node --all` |
| What does this specific link point to? | `why ./bin/tool` |
| Is the environment healthy? | `why doctor` |
| What about less common or private tools? | `why doctor --all` |
| Which project version was requested? | `why rustc --json` |
| What did my IDE or Git hook lose? | `why diff terminal hook` |
| Is there a real executable named `doctor`? | `why -- doctor` |
| What can I share? | `why doctor --share --json` |
| Can I browse interactively? | `why` |

A lookup starts with the selected file. For example, if `python` links to a versioned interpreter:

```text
  SELECTED     python → /usr/bin/python
  resolves to  /usr/bin/python3.14
  version      3.14 (inferred from path)
  why          No competing executable found on PATH.
```

When another executable competes, `why` shows its path and explains which one wins. Use `why python --all` for numbered candidates, the directory search order and shell checks. For unrelated PATH issues, `why doctor` groups the warnings and counts detected tools:

```text
  PATH health  3 entries need attention
  •            2 duplicate entries
  •            1 missing directory

  TOOLS        12 development tools detected
  details      Run why doctor --all for PATH details and the full inventory.
```

`doctor` looks for duplicate, missing, relative, inaccessible and world-writable PATH directories, competing installations, rejected candidates, inconsistent activation, and conflicting or unmet project pins. The default targets common development tools; `--all` expands the inventory. `--check` on `doctor` or `diff` makes findings or changes exit with status 1. Missing external commands also return 1; errors return 2. See [JSON, statuses and storage](docs/reference.md).

## Performance

A single lookup probes the requested name instead of listing every file on PATH. Snapshots enumerate each distinct readable directory and make additional targeted probes for known tools.

On one Linux x86-64 workstation with 25 PATH entries and 5,439 discoverable commands, the 2.0 MiB release binary took **0.90 ms** for `why git`, **1.95 ms** for `why doctor`, **32.82 ms** to replace a snapshot, and **33.42 ms** to compare it with `live`. These are warm-cache medians of 20 process launches after three warmups, with stdout captured. They include startup, not terminal rendering. Cold disks, network mounts, security software and directory size can change these numbers considerably.

## How much can it know?

`why` identifies the first eligible **external file** in the PATH it inherits. It distinguishes a symlink to the same target from a different installation. Unix execute access and Windows `PATHEXT` are modeled separately. It cannot see the parent shell's functions, aliases, builtins or command cache. If results disagree, use `type -a NAME` in Bash/Zsh or `Get-Command NAME -All` in PowerShell.

A path like `~/.nvm/versions/node/v22.14.0/bin/node` is evidence for **22.14.0**, not proof. A shim can dispatch elsewhere. `why` never invokes a discovered executable, even for `--version`. It reports unknowns rather than using a project request as the installed version.

Node, Python, Ruby, Go, Rust, Java and other ecosystems are supported through [installation layouts and bounded project-file checks](docs/evidence.md), including `.nvmrc`, `.python-version`, `.tool-versions`, `mise.toml`, `package.json`, `pyproject.toml`, `go.mod` and `rust-toolchain.toml`.

**Use the right tool.** [Bash](https://www.gnu.org/software/bash/manual/html_node/Command-Search-and-Execution.html) and [PowerShell](https://learn.microsoft.com/powershell/module/microsoft.powershell.core/about/about_command_precedence) know their own command precedence. [`which`](https://github.com/harryfei/which-rs) finds files. [`mise doctor`](https://mise.jdx.dev/cli/doctor.html) understands mise's configuration. [`direnv`](https://direnv.net/man/direnv.1.html) changes the environment. `why` compares the **result** across launch contexts, regardless of how each environment was assembled.

## Keyboard

**Inspect** puts commands with findings first, followed by developer tools and project requests. Press `/` to search the full inventory, or `a` to browse it. Press `p` to see the search order behind the selected file.

**Doctor** groups findings by command and PATH issue. Select a row and press `Enter` to see the affected paths and a next step. **Compare** opens the first change automatically; move through the list to see what changed on each side.

![Doctor with a duplicate PATH entry expanded and a suggested next step](assets/health.png)

| Keys | Action |
| --- | --- |
| `1` `2` `3` · `Tab` / `Shift+Tab` | Inspect, Doctor, Compare |
| `/` · `Enter` · `Esc` | Filter, inspect a match or diagnose a missing name, reset |
| `↑` `↓` or `k` `j` · `g` `G` | Navigate, jump to start/end |
| `Enter` | Expand or collapse a Doctor or Compare row |
| `a` | Toggle the full command list in Inspect or the full report in Doctor |
| `p` · `J` `K` · `PgDn` `PgUp` | Toggle PATH trace, scroll details, page through long reports |
| `s` · `r` | Save a new private snapshot, refresh live data |
| `a` `b` · `x` | In Compare, cycle the left or right side, swap direction |
| `?` · `q` or `Ctrl+C` | Help, quit |

The TUI requires interactive input and output. On narrow terminals it shows a single detail pane. Use `why --help` for noninteractive options.

## Shell completions

Generated locally by the installed binary. Pick your shell:

```sh
# Bash, current session
source <(why completions bash)
# Zsh, after compinit
source <(why completions zsh)
# Fish, current session
why completions fish | source
# Elvish: save the generated file and load it from your configuration
why completions elvish > why.elv
```

```powershell
why completions powershell | Out-String | Invoke-Expression
```

Only load completions from a binary you trust.

## Privacy

Inspection is read-only. `snapshot`, `remove` and the TUI's explicit save action manage local files. No shell profiles, PATH entries, permissions or project files are changed. No subprocess probes, plugin loading or telemetry.

**Plain reports, JSON and snapshot files are private.** They can include absolute paths, project versions and custom program names. `--share` builds a separate summary from fixed labels, counts and recognized tool names. It omits paths, versions, snapshot names, custom command names and environment values. Review even this summary before posting. [Security model and reporting](SECURITY.md).

## Contributing

Contributions are welcome, especially small reproductions of surprising resolution behavior on different systems. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Please don't attach raw snapshots.

Made by **[Murtaza Baanihali](https://dhem.io)** · [dhem.io](https://dhem.io) · [MIT License](LICENSE)
