# why — agent instructions

`why` explains external executable selection and compares process environments. Prefer a precise unknown over a speculative diagnosis. Keep one native, offline Rust binary.

## Work from the repository root

- Create a feature branch before making changes. Do not commit directly to the default branch. Do not push, tag, change visibility or publish without explicit approval. A `v*` tag push can publish a GitHub release.
- Use current stable Rust (edition 2024), Cargo and the checked-in `Cargo.lock`. No JS build step. If auxiliary JS/TS is necessary, use `bun`/`bunx`, not `npm`/`npx`.
- CLI: `cargo run --locked -- node --all`, `cargo run --locked -- doctor --json`. Interactive: `cargo run --locked` in a real TTY. Don't paste private output into reviews.
- Fast checks: `cargo test --locked evidence::`, `cargo test --locked tui::`, `cargo test --locked --test cli snapshot_lifecycle_and_semantic_diff`.
- Before handoff: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo test --locked --all-features`, `cargo build --locked --release`. Report skipped checks and distinguish cross-checking from executing native tests.

## Follow the evidence pipeline

- `src/main.rs`: Clap dispatch, completion generation, JSON envelope, TTY gating and exit status. Preserve `why -- doctor` and global flags on both sides of subcommands. See `docs/reference.md` for public behavior.
- `src/scan.rs`: PATH and PATHEXT, candidate eligibility, activation markers and inventory. Keep single-command probes proportional to PATH length, not directory size. Full inventories enumerate once per distinct directory plus focused probes for supported names. Rank is one-based; zero means explicit path. Don't collapse two distinct candidates just because their basenames match.
- `src/evidence/`: bounded pin reads and conservative, anchored path inference. Add source-specific fixtures and lookalikes, then update `docs/evidence.md`. A project request is **never** an installed version. Preserve unknown shim dispatch and incomplete version evidence.
- `src/diagnose.rs`: actionable findings. `src/compare.rs`: pure comparisons of captured facts; never re-probe saved paths. Preserve duplicate occurrence pairing and suppress rank-only drift. For schema changes, decide whether to support old data or bump `SCHEMA`, test the decision, and document it.
- `src/view.rs`: common row model for CLI and TUI. `src/tui.rs`: state, key handling, layout, terminal lifecycle. Keep untrusted strings out of raw terminal markup, restore terminal state on errors and avoid polling idle sessions. Test narrow and wide frames with Ratatui's TestBackend.
- `src/share.rs`: separate allowlisted summary. Never redact by replacing substrings in serialized private data. Do not copy paths, custom names, versions, snapshot contents or free-form messages into shared output.
- `src/store.rs`: the only runtime persistence boundary. Keep private atomic writes, size limits, portable names, no-clobber default and link checks. Save only on explicit request. Never touch real user snapshots in tests.

## Non-negotiable checks

- Never run discovered binaries, managers, hooks, shell commands or project configuration, not even `--version`. No telemetry, network clients, automatic fixes, startup-file edits, environment dumps or AI services. Treat manifests, filenames, links and saved JSON as untrusted. Review `SECURITY.md` before changing any boundary.
- Use isolated temporary directories and synthetic fixtures. In `tests/cli.rs` spawn only the compiled `why` via `CARGO_BIN_EXE_why`; pass PATH and `WHY_SNAPSHOT_DIR` on the child, never change process-global environment or cwd. Test marker non-disclosure, ANSI injection and `--share` for new report fields.
- Keep Unix and Windows behavior separate where required. Test both single lookup and saved inventories for resolution changes. Don't rely on the developer's filesystem, shell startup behavior or an installed version manager.
- Update README, reference and relevant tests together. Generate shell completions at runtime; don't check in generated scripts. Capture new screenshots only from the running binary with isolated example paths, never a user's environment.
- Packaging: `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `install.sh`, `install.ps1` and `docs/releasing.md` must agree on archive names, targets, hashes and tag format. Use local installer fixtures, not live releases. Keep write permissions confined to the release job.
