mod compare;
mod diagnose;
mod evidence;
mod scan;
mod share;
mod store;
mod tui;
mod view;

use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use scan::{Report, Scanner};
use serde::Serialize;
use serde_json::json;
use share::Summary;
use std::{
    io::{self, IsTerminal, Write},
    process::ExitCode,
};
use view::{Page, Tone};

#[derive(Parser)]
#[command(
    name = "why",
    version,
    about = "Stop guessing. Know what runs.",
    override_usage = "why [OPTIONS] [EXECUTABLE]\n       why <COMMAND> [OPTIONS]",
    subcommand_precedence_over_arg = true,
    after_help = "No arguments opens the interactive inspector. Use -- before a reserved name.\n\nExamples:\n  why node --all\n  why -- doctor\n  why snapshot terminal\n  why diff terminal live --command node\n  why doctor --share --json\n\nMade by Murtaza Baanihali · https://dhem.io"
)]
struct Cli {
    /// External command or explicit path to inspect
    #[arg(value_name = "EXECUTABLE", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    name: Option<String>,
    #[command(subcommand)]
    action: Option<Action>,
    /// Emit machine-readable JSON instead of terminal output
    #[arg(long, global = true)]
    json: bool,
    /// Share a reduced report without paths, versions or custom names
    #[arg(long, global = true)]
    share: bool,
    /// Trace every directory, audit all executables, or show every change
    #[arg(short, long, global = true)]
    all: bool,
}
#[derive(Subcommand)]
enum Action {
    /// Audit PATH health, development tools and project pins
    Doctor {
        /// Exit 1 on findings or PATH warnings
        #[arg(long)]
        check: bool,
    },
    /// Save a private inventory of the current environment
    Snapshot {
        name: String,
        /// Atomically replace an existing snapshot
        #[arg(long)]
        replace: bool,
    },
    /// List saved snapshots
    Snapshots,
    /// Delete one saved snapshot
    Remove { name: String },
    /// Compare two snapshots (use live for the current environment)
    Diff {
        a: String,
        b: String,
        /// Restrict command changes to this name (still show context and PATH)
        #[arg(short, long)]
        command: Option<String>,
        /// Exit 1 if the compared evidence differs
        #[arg(long)]
        check: bool,
    },
    /// Generate shell completions on stdout
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}
fn output(bytes: &[u8]) -> Result<(), String> {
    match io::stdout().lock().write_all(bytes) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(_) => Err("Cannot write to stdout.".into()),
    }
}
fn emit<T: Serialize>(json: bool, data: &T, page: impl FnOnce() -> Page) -> Result<(), String> {
    if json {
        let mut bytes = serde_json::to_vec_pretty(data).map_err(|_| "Cannot serialize report.")?;
        bytes.push(b'\n');
        output(&bytes)
    } else {
        let tty = io::stdout().is_terminal();
        let color = tty
            && std::env::var_os("NO_COLOR").is_none()
            && std::env::var("TERM").as_deref() != Ok("dumb");
        let width = if tty {
            crossterm::terminal::size().ok().map(|(w, _)| w as usize)
        } else {
            None
        };
        output(page().cli(color, width).as_bytes())
    }
}
fn shared(json: bool, s: Summary) -> Result<(), String> {
    emit(json, &s, || view::share(&s))
}
fn load(name: &str) -> Result<Report, String> {
    if name == "live" {
        Ok(Scanner::current()?.inventory(true))
    } else {
        compare::read(name)
    }
}
fn run(cli: Cli) -> Result<bool, String> {
    let Cli {
        name,
        action,
        json,
        share,
        all,
    } = cli;
    if name.is_some() && action.is_some() {
        return Err("Inspect one command at a time. Use -- before a reserved name.".into());
    }
    if share
        && !matches!(
            action,
            Some(Action::Doctor { .. } | Action::Diff { .. }) | None
        )
    {
        return Err("--share is only for explanations, doctor and diff.".into());
    }
    match action {
        Some(Action::Completions { shell }) => {
            if json {
                return Err("Completions are shell scripts, not JSON.".into());
            }
            let mut bytes = vec![];
            clap_complete::generate(shell, &mut Cli::command(), "why", &mut bytes);
            output(&bytes)?;
        }
        Some(Action::Snapshot { name, replace }) => {
            let r = Scanner::current()?.inventory(true);
            compare::save(&name, &r, replace)?;
            emit(
                json,
                &json!({"saved":name,"commands":r.count(),"path_warnings":r.path_problems(),"captured_at":r.captured_at}),
                || {
                    let mut p = Page::default();
                    p.section(
                        Tone::Mint,
                        "SAVED",
                        format!(
                            "{name}   ·   {} commands   ·   {} PATH warnings",
                            r.count(),
                            r.path_problems()
                        ),
                    );
                    p.row(Tone::Iris, "compare", format!("why diff {name} live"));
                    p.row(Tone::Muted,"private","Local snapshot contains paths and program names. Share a diff with --share instead.");
                    p
                },
            )?;
        }
        Some(Action::Snapshots) => {
            let names = store::list()?;
            emit(json, &json!({"snapshots":names}), || {
                let mut p = Page::default();
                p.section(Tone::Mint, "SNAPSHOTS", format!("{} saved", names.len()));
                for n in &names {
                    p.row(Tone::Text, "•", n);
                }
                p.row(Tone::Muted, "save", "why snapshot NAME");
                p
            })?;
        }
        Some(Action::Remove { name }) => {
            store::remove(&name)?;
            emit(json, &json!({"removed":name}), || {
                let mut p = Page::default();
                p.row(Tone::Mint, "REMOVED", name);
                p
            })?;
        }
        Some(Action::Diff {
            a,
            b,
            command,
            check,
        }) => {
            let left = load(&a)?;
            let right = if a == b { left.clone() } else { load(&b)? };
            let filter = command.as_deref().map(scan::key);
            let d = compare::diff(&a, &b, &left, &right, filter.as_deref());
            if share {
                shared(json, Summary::diff(&d))?;
            } else {
                emit(json, &d, || view::delta(&d, all))?;
            }
            return Ok(check && d.changed());
        }
        Some(Action::Doctor { check }) => {
            let report = Scanner::current()?.inventory(all);
            let findings = diagnose::findings(&report, false);
            if share {
                shared(json, Summary::report(&report, &findings, false))?;
            } else {
                emit(
                    json,
                    &Diagnostic {
                        report: &report,
                        findings: &findings,
                    },
                    || view::doctor(&report, &findings, all),
                )?;
            }
            return Ok(check && (!findings.is_empty() || report.path_problems() > 0));
        }
        None => {
            if let Some(name) = name {
                let name = scan::key(&name);
                let r = Scanner::current()?.one(&name);
                let fs = diagnose::findings(&r, true);
                if share {
                    shared(json, Summary::report(&r, &fs, true))?;
                } else {
                    emit(
                        json,
                        &Diagnostic {
                            report: &r,
                            findings: &fs,
                        },
                        || view::explain(&r, &name, all, false),
                    )?;
                }
                return Ok(r.tools[&name].winner().is_none());
            } else {
                if json || share || all {
                    return Err("Specify a command, doctor or diff for report options.".into());
                }
                if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
                    return Err(
                        "Interactive mode needs a terminal. Try why doctor or why --help.".into(),
                    );
                }
                tui::run()?;
            }
        }
    }
    Ok(false)
}
#[derive(Serialize)]
struct Diagnostic<'a> {
    #[serde(flatten)]
    report: &'a Report,
    findings: &'a [diagnose::Finding<'a>],
}
fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::FAILURE,
        Err(e) => {
            let _ = if json {
                writeln!(io::stderr(), "{}", json!({"error":e}))
            } else {
                writeln!(io::stderr(), "why: {}", view::clean(&e))
            };
            ExitCode::from(2)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_is_valid() {
        Cli::command().debug_assert();
    }
    #[test]
    fn reserved_names() {
        assert_eq!(
            Cli::try_parse_from(["why", "--", "doctor"])
                .unwrap()
                .name
                .as_deref(),
            Some("doctor")
        );
    }
}
