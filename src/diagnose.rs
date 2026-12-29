//! Keep interpretation separate from filesystem evidence and presentation.
use crate::{
    evidence,
    scan::{self, Hit, Report, Resolution, State},
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Finding<'a> {
    pub command: &'a str,
    pub kind: &'static str,
    pub explanation: String,
    pub fix: String,
}

pub fn findings<'a>(report: &'a Report, single: bool) -> Vec<Finding<'a>> {
    let mut all = Vec::new();
    if !single {
        for pin in &report.pins {
            if report.tools.iter().any(|(name, res)| {
                evidence::canonical(name) == pin.command && res.winner().is_some()
            }) {
                continue;
            }
            all.push(Finding {
                command: &pin.command,
                kind: "missing_pin",
                explanation: format!(
                    "{} asks for {} but no matching command name was found.",
                    pin.source, pin.wanted
                ),
                fix: evidence::advice(&pin.command).into(),
            });
        }
    }
    for (name, res) in &report.tools {
        reasons(report, name, res, single, &mut all);
    }
    all
}
/// Only suggest a fallback when its version hint agrees with every project pin.
pub fn compatible_alternative<'a>(
    report: &Report,
    name: &str,
    res: &'a Resolution,
) -> Option<&'a Hit> {
    res.candidates.iter().find(|h| {
        h.state == State::Shadowed
            && h.version.as_ref().is_some_and(|v| {
                report
                    .pins_for(name)
                    .all(|p| evidence::matches(&p.wanted, v) == Some(true))
            })
    })
}

pub fn reasons<'a>(
    report: &Report,
    name: &'a str,
    res: &Resolution,
    single: bool,
    out: &mut Vec<Finding<'a>>,
) {
    let mut add = |kind, explanation: String, fix: String| {
        out.push(Finding {
            command: name,
            kind,
            explanation,
            fix,
        })
    };
    let shell_name = if cfg!(windows) {
        matches!(name, "cd" | "dir" | "ls" | "echo" | "pwd" | "exit" | "set")
    } else {
        matches!(
            name,
            "cd" | "alias"
                | "export"
                | "source"
                | "echo"
                | "pwd"
                | "type"
                | "exit"
                | "set"
                | "history"
                | "test"
                | "printf"
                | "command"
                | "time"
                | "read"
        )
    };
    if single && shell_name {
        add(
            "shell",
            "This name is often resolved by the shell before PATH.".into(),
            shell_tip().into(),
        );
    }
    // Only disjoint numeric prefixes are strong enough to flag. A symbolic
    // channel or a range can overlap even if its spelling is very different.
    let numeric_pins = report
        .pins_for(name)
        .filter(|p| p.wanted.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        .collect::<Vec<_>>();
    let conflict = numeric_pins.iter().enumerate().find_map(|(i, p)| {
        numeric_pins[i + 1..]
            .iter()
            .find(|q| evidence::matches(&p.wanted, &q.wanted) == Some(false))
            .map(|q| (*p, *q))
    });
    if let Some((a, b)) = conflict {
        add(
            "conflicting_pins",
            format!(
                "{} asks for {}, but {} asks for {}.",
                a.source, a.wanted, b.source, b.wanted
            ),
            "Align the project version files before changing PATH.".into(),
        );
    }
    if let Some(winner) = res.winner() {
        if winner.manager.as_deref() == Some("Windows app alias") {
            add("alias","The WindowsApps directory may contain an app execution alias, not an installed runtime.".into(),"Review App execution aliases in Windows Settings or put the intended runtime earlier on PATH.".into());
        }
        if let Some(marker) = report.activation.get(name) {
            add("activation",format!("{marker} is set, but the selected path is outside its expected directory."),"Check for shims or linked directories. Reactivate the intended environment in this terminal if necessary.".into());
        }
        if conflict.is_none() && report.mismatched(name, res) {
            let fix = match compatible_alternative(report, name, res) {
                Some(alt) => format!(
                    "PATH #{:02} looks compatible. Activate that toolchain before #{:02}, then recheck.",
                    alt.rank, winner.rank
                ),
                None => {
                    "Activate the pinned toolchain in this project and recheck the selected path."
                        .into()
                }
            };
            add(
                "mismatch",
                "The selected version hint conflicts with a project pin.".into(),
                fix,
            );
        }
        if conflict.is_none()
            && let Some(other) = res.candidates.iter().find(|h| h.state == State::Shadowed)
        {
            let why = if winner.rank == other.rank {
                format!(
                    "PATHEXT gives {} priority in #{:02}.",
                    winner.path, winner.rank
                )
            } else {
                format!("#{:02} precedes #{:02} on PATH.", winner.rank, other.rank)
            };
            let fix = if winner.rank == other.rank {
                "Use the intended extension explicitly or review PATHEXT.".into()
            } else {
                format!(
                    "To select #{:02}, move its directory before #{:02} or use its full path.",
                    other.rank, winner.rank
                )
            };
            add("shadowed", why, fix);
        }
    } else if single {
        if scan::explicit(name) {
            add(
                "missing",
                "No runnable file at this explicit path.".into(),
                "Check the path, file type and execute permissions. PATH was not searched.".into(),
            );
        } else if !shell_name {
            add(
                "missing",
                format!("No runnable match in {} PATH entries.", report.path.len()),
                evidence::advice(name).into(),
            );
        }
    }
    for h in &res.candidates {
        let fix = match h.state {
            State::BrokenLink => {
                "Repair the link or reinstall its target using the original manager."
            }
            State::NotExecutable => {
                "Check execute permissions and noexec mounts. Verify the file before granting access."
            }
            State::Inaccessible => "Review path access and check for a symlink loop.",
            State::NotFile if single => {
                "This is not a regular executable file. Check the containing directory."
            }
            _ => continue,
        };
        add(
            "skipped",
            format!("{}: {}.", h.path, h.state.label()),
            fix.into(),
        );
    }
}
pub fn shell_tip() -> &'static str {
    if cfg!(windows) {
        "Inspect aliases and functions with Get-Command NAME -All in PowerShell."
    } else {
        "Check type -a NAME for aliases and functions. In Bash, hash -t NAME shows cached paths."
    }
}
