# Reference · schema 1

## Installation

The [quick install](../README.md#quick-install) commands execute the installer from `main`. To review it first, download the script from a trusted commit and run `sh ./install.sh` or `.\install.ps1` locally.

From a trusted checkout, `./install.sh --source` or `.\install.ps1 -Source` runs `cargo install --locked --path . --bin why` in the repository root. Use `CARGO_INSTALL_ROOT` to change Cargo's install prefix; the executable goes in its `bin` subdirectory.

With no arguments, the scripts install a [prebuilt release](releasing.md#verify-downloads-and-installers). Only this mode accepts `WHY_VERSION` and `WHY_INSTALL_DIR`. A failed download or checksum never triggers a source build.

## Lookup model

`why NAME` walks the inherited PATH in order. Indexes are **one-based**; `rank: 0` denotes an explicit path such as `./tool`. Use `why -- NAME` for a name that collides with a subcommand or starts with a hyphen. The process must be started in the relevant working directory. An unset PATH is reported as unset; no platform or shell fallback path is invented.

- **Linux and macOS:** a regular file must pass the OS execute-access check. Empty PATH components search the working directory. Relative entries are resolved against it. Canonically identical directories are probed once, keeping the earliest rank. A distinct path to the same canonical target or the same Unix device/inode as the winner is `same_target`, not a competing install. Unix world-write flags are advisory, not an ACL audit.
- **Windows:** use PATH directory order, then the order of supported `PATHEXT` entries in each directory. Recognized explicit extensions are probed directly. Extensions are case-folded, deduplicated and limited to `.` plus ASCII alphanumerics; default `.COM;.EXE;.BAT;.CMD` if none are usable. Bare names are normalized to ASCII lowercase, and inventory names omit the extension. Empty directories are skipped. This is an external PATH model, not `cmd.exe`'s implicit current-directory search, PowerShell script/alias policy, App Paths, or a simulation of `CreateProcess`. Case-sensitive Windows directories and non-ASCII case folding may differ.
- **All systems:** eligible means discoverable, not guaranteed to run. The first eligible candidate is `selected`. A different later file is `shadowed`. Symlink targets are resolved through the OS, not followed by launching a program. A broken link may show its immediate, unresolved target. A loop or access error may be `inaccessible`. Directory links and normalization can also change a displayed target. No shell state is imported.

The default human report starts with the selected path or `NOT FOUND`. It shows resolved targets, labels inferred versions and sources, and lists competing executables without counting links to the winner as alternatives. Rejected files, project conflicts and relevant shell warnings remain visible. An explicit path does not imply that other PATH locations were checked.

`why NAME --all` adds numbered candidates (including same-target matches), the whole PATH search order and shell guidance for name lookups. Human paths inside the local home directory are abbreviated with `~`. JSON retains the paths. [Project and manager evidence](evidence.md) is separate from selection; no pin can change which file wins.

## Doctor and inventories

The default human `doctor` report groups PATH issues by type, shows actionable findings and counts detected tools. The headline counts affected entries once; an entry can appear in several issue groups. `why doctor --all` shows individual entries, fixes, activation markers and the full tool list. The concise presentation does not filter JSON or change `--check`.

`doctor` checks PATH entries and probes common runtimes, package managers, compilers, shells, VCS, cloud and build tools plus recognized pinned names. Missing optional tools aren't failures. `doctor --all`, snapshots and interactive mode also enumerate readable PATH directories, retaining eligible custom commands. Rejected candidates are kept for individually probed names, not for every arbitrary non-executable file in a directory. A diagnostic lookup can therefore find more detail than a saved inventory.

A directory may permit lookup but not enumeration. Scans mark incomplete directory reads and skip unrepresentable filenames; path display uses lossy Unicode conversion where needed. Very large or network-mounted directories can make full scans expensive. Inventories are observations over a time interval, not a filesystem transaction.

Presence markers are limited to `VIRTUAL_ENV`, `CONDA_PREFIX`, `PYENV_VERSION`, `NVM_BIN`, `FNM_MULTISHELL_PATH`, `RUSTUP_TOOLCHAIN`, `JAVA_HOME`, `ASDF_DIR`, `MISE_SHELL`, `VSCODE_PID`, `TERM_PROGRAM`, `GIT_INDEX_FILE`, `CI` and `SSH_TTY`. They indicate a nonempty variable, **not** a verified shell, IDE, virtual environment or hook. For absolute `VIRTUAL_ENV`, `CONDA_PREFIX`, `NVM_BIN` and `JAVA_HOME` values, `why` can also flag selected tools outside the expected activation directory. This is a lexical hint, not a probe of that variable's path. A venv takes priority over Conda for this check. Shims, symlinks and custom layouts can explain a discrepancy.

## Interactive reports

Run `why` in a terminal. Use `1`, `2`, `3` or Tab to switch tabs and `?` for shortcuts.

- **Inspect:** Commands with findings appear first, then common development tools and project requests. If none are present, the list falls back to the full inventory. `a` toggles the full list; `/` searches every command even in the focused list. `p` toggles the PATH trace.
- **Doctor:** The badge counts distinct commands with findings plus affected PATH entries (an absent search path counts once). One entry can belong to several issue groups. A command with several findings has one heading. The summary covers the interactive inventory, which can include more commands than plain `why doctor`. Press `a` for the full report, including markers, pins and the tool list.
- **Compare:** The first change opens automatically. `a` and `b` cycle the comparison sides and `x` swaps them. Version changes are path-based hints, not runtime checks.

In Doctor and Compare, use ↑/↓ to select a group and Enter to toggle its details. With details open, moving the selection opens the new group instead. Scroll long details with `J`/`K` or Page Down/Up. No suggested change is applied automatically.

## Snapshots

| Platform | Default local storage |
| --- | --- |
| Linux | `$XDG_DATA_HOME/why/snapshots` or `~/.local/share/why/snapshots` |
| macOS | `~/Library/Application Support/why/snapshots` |
| Windows | `%LOCALAPPDATA%\why\snapshots` |

`WHY_SNAPSHOT_DIR` overrides the **entire** snapshot directory. It must be absolute, with no `..` components. Use a dedicated private directory under trusted parents. See [storage safeguards](../SECURITY.md).

- `why snapshot NAME` creates `NAME.json`. It refuses collisions. `--replace` explicitly permits replacement. `why snapshots` lists names; `why remove NAME` deletes one without a prompt. No automatic expiry.
- Names are 1–64 lowercase ASCII letters, digits, `_` or `-`, starting with a letter or digit. `live`, `con`, `aux`, `prn`, `nul`, and `com0`–`com9` or `lpt0`–`lpt9` are reserved.
- Maximum snapshot size: 16 MiB. Files are private metadata, not copies or hashes of the programs. They include only evidence available to the scanner. An incompatible or malformed snapshot must be recaptured.
- `why diff A B` compares saved evidence without probing historical paths. Either side can be `live` to scan now. In the TUI, live means the latest inventory; press `r` to refresh. `--command NAME` limits only command changes, **not** PATH and other context. Use the bare inventory key, e.g. `node` rather than `node.exe` on Windows.
- PATH entries are paired by occurrence. Additions and removals don't by themselves count as moves for the remaining entries. Candidate comparisons ignore rank-only shifts. Reordering is inferred when both winning files are eligible on both sides but change priority. The human view shows 12 command changes by default; `--all` or JSON shows all. A changed size or modification timestamp indicates possible replacement, not proof of changed contents. Identical metadata can mask a change. Capture time alone is ignored.

## JSON and status codes

`--json` writes one JSON document on stdout, even for a missing external command or a failed `--check`. Operational errors with `--json` go to stderr as `{"error":"…"}`. Clap syntax errors, help, version and generated completion scripts are not a JSON protocol. `NO_COLOR` disables color in human CLI reports; redirected reports are plain text. The interactive UI uses terminal color and needs a TTY for both stdin and stdout.

| Status | Meaning |
| --- | --- |
| `0` | Success, including ordinary doctor findings and diffs unless `--check` is requested |
| `1` | No external winner; `doctor --check` found a warning/finding; or `diff --check` detected a change |
| `2` | Usage, terminal, I/O, snapshot or format error |

```sh
why node --json | jq '.tools.node.candidates[] | select(.state == "selected")'
why doctor --json | jq '.findings[] | {command, kind, fix}'
why diff terminal live --json | jq '.commands[] | {name, cause}'
```

Use your shell's pipeline status handling if the exit code matters. Treat JSON as data; do not evaluate returned strings as commands.

- **Inspection and doctor:** `schema`, `captured_at` (Unix seconds), `os`, `arch`, `cwd`, `path_set`, `path`, `extensions`, `markers`, `activation`, `pins`, `tools` and `findings`. Snapshot files keep the same evidence without the derived findings. Each tool contains ordered `candidates` with `rank`, `path`, `state` and optional `manager`, `version`, `target`, `file` (`bytes`, `modified_ns`, the latter nullable). Numeric timestamps may exceed JavaScript's safe integer precision.
- **Diff:** `schema`, `from`, `to`, `path`, `context` (before/after pairs), `commands` with `name`, `cause`, `before` and `after`; `unchanged` can contain the requested unchanged name and its current winner or `null` when absent. Possible causes: `reordered`, `directory_removed`, `directory_added`, `candidate_changed`, `retargeted`, `file_changed`, `evidence_changed`, `lost`, `gained`, `alternatives`.
- **Share:** `schema`, `share: true`, `kind`, `counts`, `diagnostics` (fixed label pairs). No unrestricted fields from saved files. `--share` is not supported for save, list, removal or completions.
- **Storage acknowledgements:** `saved` plus `commands`, `path_warnings`, `captured_at`; `snapshots` (names); or `removed` (name). These are not share reports.

Consumers should ignore additional fields and handle unknown enum values. Check `schema` before interpreting a report. There is no compatibility guarantee for manually edited snapshots.
