# Field guide: one command, two answers

**Start by capturing both sides before changing anything.** A restart, shell activation or package installation can destroy the evidence. Run the same trusted `why` binary in each context. If it isn't on PATH, use its absolute path. A snapshot captures only the process that invoked it; it cannot inspect an unrelated running shell.

## Terminal vs editor

1. In the working terminal, change into the project and run `why snapshot terminal`.
2. In the editor, use the **actual failing context**. A task runner may not use the integrated terminal's shell. Configure a temporary task to invoke the absolute path of `why` with arguments `snapshot`, `editor`, using the task's normal working directory.
3. Run `why diff terminal editor --command node`. Replace `node` with the failing command; omit the filter to discover other affected tools.
4. If the winning directory vanished, check the editor's launch environment. If both candidates remain but swap priority, check the order of version-manager initialization and later PATH additions. If only the project pins changed, check working directories and parent project files.
5. Restart the relevant process after making your own configuration changes. Run `why diff terminal live` there. A shell in a long-running GUI may still inherit the GUI's original environment.

## Git hook

A login shell, a Git GUI and a hook may all have different PATHs. Capture from inside a trusted hook **temporarily**, before the failing call. In a POSIX hook, use a quoted absolute path, for example:

```sh
"$HOME/.local/bin/why" snapshot hook --replace || printf '%s\n' 'why capture failed' >&2
```

This explicitly replaces the local `hook` snapshot. Do not commit a machine-specific path. Remove the temporary line afterwards. Reproduce via the same Git client, then compare:

```sh
why diff terminal hook --command node
why diff hook terminal --share
```

The direction matters: the left side is **before**. Git may set a different working directory. A noninteractive hook may never source shell startup files. Prefer explicitly configuring the trusted toolchain for that hook over sourcing an entire interactive profile.

## Two shells or CI jobs

Run `why snapshot bash` and `why snapshot zsh` inside their respective sessions, then `why diff bash zsh`. If a command still behaves differently with the same file selected, inspect functions, aliases and shell command caches. Bash's `hash -t NAME` can show a cached location; `hash -r` resets the cache if you choose to do so.

For automation on a trusted runner, set `WHY_SNAPSHOT_DIR` to a dedicated absolute private directory shared by the two steps. Capture before and after setup. Use `why diff before live --check --share --json` to log only the reduced summary and exit 1 on differences. Working directory, project pins and markers can change the status even with `--command`. Do not upload raw snapshot files as CI artifacts. Separate containers and user accounts have separate default storage.

## Command missing or wrong version

- Run `why python --all`, then `why python3`. Some installations intentionally omit the unversioned name.
- If a candidate is skipped, check whether it is a directory, lacks execute access, points to a missing target or lives on a `noexec` mount. Never grant execute permission before verifying the file.
- If you see a manager shim, the shim itself won. Its eventual choice may depend on state the scanner cannot safely evaluate. Review the pin and manager configuration in that context.
- If two entries lead to the same target, removing one is usually cleanup, not a version fix. If two different files win in different places, using a trusted absolute path can isolate the problem without changing PATH.
- A PATH hit is not proof of successful execution. Missing interpreters, runtime loaders, architectures, quarantine and policy restrictions are outside the lookup model.
