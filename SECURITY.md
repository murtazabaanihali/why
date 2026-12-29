# Security and privacy

Report security issues privately to [Murtaza Baanihali](https://dhem.io) using [GitHub private vulnerability reporting](https://github.com/murtazabaanihali/why/security/advisories/new) when enabled. If unavailable, use the contact information at [dhem.io](https://dhem.io) to arrange a private channel. Do not disclose exploit details or private environments in public issues. Include the version, platform, impact and a minimal synthetic reproduction.

## What crosses the boundary

- **No execution of discovered programs.** No `--version` probe, command substitution, shell invocation, sourcing configuration, manager plugins, telemetry, update checks or AI calls. The binary uses local filesystem and terminal APIs. Installers and release automation are separate, networked tools.
- **No environment dump.** PATH and Windows PATHEXT determine resolution. A small [allowlist](docs/reference.md) supplies presence flags; four activation paths can be compared lexically to selected locations. Their values are not copied into the report. Home/data directories, output preferences and the snapshot-directory override are read for normal operation. An activation path already present in PATH is still a PATH entry.
- **Local reports are sensitive.** Ordinary JSON, terminal output, screenshots and snapshots can identify a user, machine architecture, project, toolchain or customer through directory names, executable names, symlink targets, pins or file metadata. Even PATH itself may contain sensitive text. Do not upload these outputs by default.
- **Share summaries are constructed separately.** `why NAME --share`, `why doctor --share` and `why diff A B --share` emit counts and fixed labels only. Supported command names and issue categories can still reveal technologies in use. Review before sharing. `--json` without `--share` is **not** anonymized.
- **Untrusted data is not markup.** Human report rendering replaces terminal control characters and selected Unicode direction controls. Raw JSON is for parsers, not for interpolation into a shell or unescaped terminal. Project discovery checks only [known formats](docs/evidence.md) and has hard read limits.

## Storage and scope

Snapshot files are **plaintext**, not signed or encrypted. Use a dedicated private local directory and a trusted account. New Unix snapshot directories are created with mode 0700 and files with 0600, subject to umask. Existing Unix storage must be owned by the current user and not writable by group or others. Windows relies on inherited ACLs; avoid shared or redirected data roots. Snapshot operations reject links/reparse points at the storage root and file, and Unix files with multiple hard links. A local administrator, an attacker with access to the same account, or a process that can replace trusted parent directories can still manipulate data.

Creation and explicit replacement use a temporary file in the same directory. Deletion is not secure erasure; backups may retain copies. Treat snapshot names as private too. Don't set `WHY_SNAPSHOT_DIR` to an unrelated directory of JSON files: `remove` and `--replace` operate on filenames, not proof of ownership by this application.

Run as an ordinary user. A lookup can touch mounted or network-backed PATH entries, ancestor directories, UNC paths and symlink targets through the OS. There is no network client in the diagnostic code, but filesystem access may cause network traffic or stall. The tool does not sandbox the filesystem, detect malicious executables, verify signatures, prove a binary is safe, or guarantee that a file will stay unchanged between inspection and launch.
