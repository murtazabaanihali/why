# Contributing to why

Contributions are welcome. A small, accurate counterexample is as valuable as a patch.

## Reporting a wrong result

Include the OS, shell, `why --version`, the **expected** winner, the observed winner and steps to reproduce with invented paths. Say where you ran it: login shell, interactive shell, editor terminal, task runner, CI or Git hook. Check `type -a NAME` or `Get-Command NAME -All` locally before attributing a shell alias to PATH.

Attach only reviewed `--share` output. **Do not post** your environment, a snapshot, raw JSON, startup files or a screenshot of private directories. For security issues see [SECURITY.md](SECURITY.md).

## Working on the code

1. Fork and create a branch. Use current stable Rust with Clippy and rustfmt. This is a single Cargo binary; commit lockfile changes with dependency changes.
2. Reproduce the problem with a small test. In `tests/cli.rs`, set environment variables only on a child running the built `why`; never mutate the test process environment. Create files in a temporary directory rather than depending on installed tools.
3. Keep filesystem evidence, diagnosis and rendering separate. Make an unknown result explicit rather than guessing a runtime version. New project formats must be bounded, local and **data-only**. Add negative tests for misleading filenames, malformed input and accidental disclosure.
4. Run the checks below. Describe platform-specific limitations and any tests you could not run. A new manager usually needs one layout fixture, one lookalike it must reject, and an update to [the evidence guide](docs/evidence.md).

```sh
cargo run --locked -- node
cargo test --locked --test cli
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo build --locked --release
```

For interface changes, run `cargo run --locked` in a terminal, test resizing and keyboard-only operation, and use only isolated example environments for screenshots. CLI and TUI explanations should agree. For packaging changes, see the [release checklist](docs/releasing.md); never push a test release tag.

Please keep pull requests focused. Explain what changes for a developer and why. By contributing, you agree that your contributions are licensed under the project's [MIT license](LICENSE).
