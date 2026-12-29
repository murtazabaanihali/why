//! A single presentation model for plain text, ANSI and the interactive UI.
use crate::{
    compare::Delta,
    diagnose::{self, Finding},
    evidence,
    scan::{self, Hit, Issue, Report, Resolution, State},
    share::Summary,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
use unicode_width::UnicodeWidthChar;

pub mod outline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Mint,
    Gold,
    Coral,
    Iris,
    Muted,
    Text,
}
use Tone::*;
impl Tone {
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Mint => (93, 226, 194),
            Gold => (255, 198, 107),
            Coral => (255, 135, 124),
            Iris => (176, 166, 255),
            Muted => (145, 163, 189),
            Text => (224, 233, 247),
        }
    }
}
/// Untrusted paths, command names and even hand-edited snapshots are data, never terminal markup.
pub fn clean(s: &str) -> String {
    s.chars().map(|c|if c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}'|'\u{061c}'|'\u{feff}'){'�'}else{c}).collect()
}
#[derive(Clone, Debug)]
pub struct Row {
    pub tone: Tone,
    pub label: String,
    pub body: String,
    pub heading: bool,
}
pub fn wrap_text(mut rest: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut parts = vec![];
    loop {
        let mut used = 0;
        let mut space = None;
        let mut cut = rest.len();
        for (i, c) in rest.char_indices() {
            used += c.width().unwrap_or(0);
            if used > width {
                cut = space.filter(|&s| s > i / 2).unwrap_or(i);
                break;
            }
            if c == ' ' {
                space = Some(i);
            }
        }
        parts.push(rest[..cut].to_string());
        if cut == rest.len() {
            break;
        }
        rest = rest[cut..].trim_start();
    }
    parts
}

#[derive(Default, Debug)]
pub struct Page(pub Vec<Row>);
impl Page {
    pub fn row(&mut self, tone: Tone, label: &str, body: impl AsRef<str>) {
        self.0.push(Row {
            tone,
            label: clean(label),
            body: clean(body.as_ref()),
            heading: false,
        });
    }
    pub fn section(&mut self, tone: Tone, label: &str, body: impl AsRef<str>) {
        self.row(tone, label, body);
        self.0.last_mut().unwrap().heading = true;
    }
    pub fn wrap(&self, width: usize) -> Vec<Row> {
        let width = width.saturating_sub(15).max(8);
        let mut out = Vec::new();
        for row in &self.0 {
            if row.heading && !out.is_empty() {
                out.push(Row {
                    tone: Muted,
                    body: String::new(),
                    label: String::new(),
                    heading: false,
                });
            }
            let mut r = row.clone();
            let parts = wrap_text(&r.body, width);
            for part in parts {
                r.body = part;
                out.push(r.clone());
                r.label.clear();
                r.heading = false;
            }
        }
        out
    }
    pub fn cli(&self, color: bool, width: Option<usize>) -> String {
        let rows = self.wrap(width.unwrap_or(usize::MAX));
        let mut out = String::new();
        for r in rows {
            if r.label.is_empty() && r.body.is_empty() {
                out.push('\n');
                continue;
            }
            let label = format!("  {:12} ", r.label);
            if color {
                let (red, g, b) = r.tone.rgb();
                let _ = write!(out, "\x1b[1;38;2;{red};{g};{b}m{label}\x1b[0m");
            } else {
                out.push_str(&label);
            }
            out.push_str(&r.body);
            out.push('\n');
        }
        out
    }
}
fn title(p: &mut Page, kind: &str, detail: String) {
    p.section(Mint, "╱╱ why", format!("{kind}   /   {detail}"));
}
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn rank(n: usize) -> String {
    if n == 0 {
        "direct".into()
    } else {
        format!("#{n:02}")
    }
}
// Compact only local human-facing paths. JSON and comparisons retain full paths.
fn compact(path: &str) -> String {
    static HOME: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    if let Some(home) =
        HOME.get_or_init(|| directories::BaseDirs::new().map(|d| d.home_dir().to_owned()))
        && home.parent().is_some()
        && let Ok(rest) = std::path::Path::new(path).strip_prefix(home)
    {
        return std::path::Path::new("~").join(rest).display().to_string();
    }
    path.into()
}
fn hint(h: &Hit) -> String {
    let mut parts = vec![];
    if let Some(m) = &h.manager {
        parts.push(m.clone());
    }
    if let Some(v) = &h.version {
        parts.push(format!("{v} inferred"));
    }
    parts.join("  ·  ")
}
fn candidate_path(h: &Hit) -> String {
    let mut path = compact(&h.path);
    if let Some(target) = &h.target {
        path += &format!(" → {}", compact(target));
    }
    path
}
fn candidate(h: &Hit) -> String {
    let mut line = candidate_path(h);
    let meta = hint(h);
    if !meta.is_empty() {
        line += &format!("  ·  {meta}");
    }
    line
}
fn result(h: Option<&Hit>) -> String {
    match h {
        None => "not found".into(),
        Some(h) => format!("{}  {}", rank(h.rank), candidate(h)),
    }
}
fn entry(p: &mut Page, r: &Report, i: usize) {
    let d = &r.path[i];
    let issues = d
        .issues
        .iter()
        .map(|i| i.label())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut body = compact(&d.path);
    if !issues.is_empty() {
        body += &format!("  ·  {issues}");
    }
    p.row(
        if issues.is_empty() { Muted } else { Gold },
        &rank(i + 1),
        body,
    );
}
fn priority(winner: &Hit, res: &Resolution) -> &'static str {
    if res
        .candidates
        .iter()
        .any(|h| h.state == State::Shadowed && h.rank == winner.rank)
    {
        "PATHEXT gives this extension priority in the same directory."
    } else if winner.rank == 0 {
        "You specified a path, so PATH was not searched."
    } else if res.shadows() > 0 {
        "PATH lists this directory before the alternatives."
    } else {
        "No competing executable found on PATH."
    }
}

fn alternatives(p: &mut Page, res: &Resolution) {
    for h in res.candidates.iter().filter(|h| h.state == State::Shadowed) {
        p.row(Gold, "alternative", candidate(h));
    }
}

// Don't put arbitrary filenames in suggested shell commands.
fn shell_tip(name: &str) -> String {
    if name.starts_with('-')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return "Check your shell for aliases, functions and cached paths.".into();
    }
    diagnose::shell_tip().replace("NAME", name)
}

fn search(p: &mut Page, res: &Resolution) {
    p.section(
        Iris,
        "SEARCH",
        format!(
            "{}   ·   {} shadowed",
            plural(res.candidates.len(), "candidate", "candidates"),
            res.shadows()
        ),
    );
    for h in &res.candidates {
        let tone = match h.state {
            State::Selected => Mint,
            State::SameTarget => Muted,
            State::Shadowed => Gold,
            _ => Coral,
        };
        p.row(
            tone,
            h.state.label(),
            format!("{}  {}", rank(h.rank), compact(&h.path)),
        );
        if h.state != State::Selected {
            if let Some(t) = &h.target {
                p.row(Muted, "↳", compact(t));
            }
            if !hint(h).is_empty() {
                p.row(Iris, "", hint(h));
            }
        }
    }
}

pub fn explain(r: &Report, name: &str, all: bool, tui: bool) -> Page {
    let mut p = Page::default();
    let Some(res) = r.tools.get(name) else {
        return p;
    };
    let winner = res.winner();
    if let Some(h) = winner {
        let path = compact(&h.path);
        let selected = if tui || h.rank == 0 {
            path
        } else {
            format!("{name} → {path}")
        };
        p.section(Mint, if tui { "Selected" } else { "SELECTED" }, selected);
        if let Some(t) = &h.target {
            p.row(Iris, "resolves to", compact(t));
        }
        if let Some(v) = &h.version {
            let source = h
                .manager
                .as_deref()
                .map_or(String::new(), |m| format!(" · {m}"));
            p.row(
                Iris,
                if tui { "Version" } else { "version" },
                format!("{v}{source} (inferred from path)"),
            );
        } else if let Some(manager) = &h.manager {
            p.row(
                Iris,
                if tui { "Source" } else { "source" },
                format!("{manager} (inferred from path)"),
            );
        }
        if h.version.is_none() && r.pins_for(name).next().is_some() {
            p.row(
                Muted,
                "version",
                "Unknown from the path. A shim may choose the runtime later.",
            );
        }
        if tui {
            p.section(Iris, "Why", priority(h, res));
        } else {
            p.row(Muted, "why", priority(h, res));
        }
        if !all && !tui {
            alternatives(&mut p, res);
        }
    } else {
        let subject = if scan::explicit(name) {
            compact(name)
        } else {
            format!("{name} on PATH")
        };
        p.section(Coral, "NOT FOUND", subject);
    }
    if !scan::explicit(name) {
        if r.path.is_empty() {
            p.row(
                Coral,
                "PATH",
                if r.path_set {
                    "No directories to search."
                } else {
                    "PATH is not set."
                },
            );
        } else if !all
            && r.path
                .iter()
                .any(|d| d.issues.contains(&Issue::Inaccessible))
        {
            p.row(
                Gold,
                "incomplete",
                "Some PATH directories could not be checked.",
            );
        }
    }
    for pin in r.pins_for(name) {
        let (tone, label, status) = match winner
            .and_then(|h| h.version.as_ref())
            .and_then(|v| evidence::matches(&pin.wanted, v))
        {
            Some(true) => (Mint, "PROJECT", "looks compatible"),
            Some(false) => (Coral, "CONFLICT", "does not match the inferred version"),
            None => (Gold, "PROJECT", "not verified"),
        };
        p.section(
            tone,
            label,
            format!("{} requests {} · {status}", pin.source, pin.wanted),
        );
    }
    if tui && !all {
        for h in res.candidates.iter().filter(|h| h.state == State::Shadowed) {
            let mut path = candidate_path(h);
            if let Some(version) = &h.version {
                path += &format!(" · {version} inferred");
            }
            p.row(Gold, "Alternative", path);
        }
    }
    if all && !res.candidates.is_empty() {
        search(&mut p, res);
    }
    let mut fs = Vec::new();
    diagnose::reasons(r, name, res, true, &mut fs);
    let is_shell = fs.iter().any(|f| f.kind == "shell");
    for f in &fs {
        if f.kind == "shadowed" && r.mismatched(name, res) {
            continue;
        }
        // The short selection and project rows already explain these findings.
        let summarized = matches!(f.kind, "shadowed" | "mismatch" | "missing");
        if all || !summarized {
            let (tone, label) = finding_label(f);
            p.section(tone, label, &f.explanation);
        }
        if tui {
            p.section(Mint, "Next step", advice(r, f, all));
        } else {
            p.row(Mint, "next", advice(r, f, all));
        }
    }
    if all && !scan::explicit(name) {
        p.section(
            Iris,
            "PATH",
            "Search order · duplicate directories probed once",
        );
        for i in 0..r.path.len() {
            entry(&mut p, r, i);
        }
        if !tui && !is_shell {
            p.section(Muted, "shell", shell_tip(name));
        }
    }
    p
}

fn finding_label(f: &Finding<'_>) -> (Tone, &'static str) {
    match f.kind {
        "mismatch" | "conflicting_pins" => (Coral, "CONFLICT"),
        "missing_pin" | "missing" => (Coral, "MISSING"),
        "shadowed" => (Gold, "CONFLICT"),
        "skipped" => (Gold, "SKIPPED"),
        "shell" => (Gold, "SHELL"),
        _ => (Gold, "CHECK"),
    }
}

// Short reports don't show PATH ranks, so avoid advice that relies on them.
fn advice(r: &Report, f: &Finding<'_>, all: bool) -> String {
    match f.kind {
        "shell" => shell_tip(f.command),
        "shadowed" if !all => "To use an alternative, specify its full path.".into(),
        "mismatch" if !all => {
            match r
                .tools
                .get(f.command)
                .and_then(|res| diagnose::compatible_alternative(r, f.command, res))
                .and_then(|h| h.version.as_deref())
            {
                Some(v) => format!("{v} looks compatible. Activate that toolchain and recheck."),
                None => f.fix.clone(),
            }
        }
        _ => f.fix.clone(),
    }
}

fn issue_labels(issue: &Issue) -> (&'static str, &'static str) {
    match issue {
        Issue::Duplicate(_) => ("duplicate entry", "duplicate entries"),
        Issue::Missing => ("missing directory", "missing directories"),
        Issue::Empty => ("empty entry", "empty entries"),
        Issue::Relative => ("relative entry", "relative entries"),
        Issue::NotDirectory => ("non-directory entry", "non-directory entries"),
        Issue::Inaccessible => ("inaccessible directory", "inaccessible directories"),
        Issue::WorldWritable => ("world-writable directory", "world-writable directories"),
        Issue::Unreadable => ("incomplete scan", "incomplete scans"),
    }
}

fn path_summary(p: &mut Page, r: &Report) {
    let mut counts = BTreeMap::new();
    for issue in r.path.iter().flat_map(|d| &d.issues) {
        let labels = issue_labels(issue);
        *counts.entry(labels).or_default() += 1;
    }
    for ((one, many), n) in counts {
        p.row(Gold, "•", plural(n, one, many));
    }
}

pub fn doctor(r: &Report, fs: &[Finding<'_>], all: bool) -> Page {
    let mut p = Page::default();
    if all {
        title(
            &mut p,
            "doctor",
            format!(
                "{} {}   ·   {} commands   ·   {} PATH entries",
                r.os,
                r.arch,
                r.count(),
                r.path.len()
            ),
        );
    }
    let problems = r.path_problems();
    if r.path.is_empty() {
        p.section(
            Coral,
            "NO PATH",
            "Set PATH to the trusted executable directories for this environment.",
        );
    } else if !all {
        p.section(
            if problems == 0 { Mint } else { Gold },
            "PATH health",
            if problems == 0 {
                "No issues found.".into()
            } else {
                plural(problems, "entry needs attention", "entries need attention")
            },
        );
        path_summary(&mut p, r);
    } else {
        p.section(
            Iris,
            "PATH",
            plural(problems, "entry needs attention", "entries need attention"),
        );
        let mut shown = BTreeSet::new();
        for (i, d) in r.path.iter().enumerate() {
            entry(&mut p, r, i);
            for issue in &d.issues {
                if shown.insert(issue.fix()) {
                    p.row(Mint, "next", issue.fix());
                }
            }
        }
    }
    if all && !r.markers.is_empty() {
        p.section(Iris, "MARKERS", r.markers.join("  ·  "));
    }
    if !r.pins.is_empty() {
        p.section(Iris, "PROJECT", "Requested toolchains");
        for pin in &r.pins {
            p.row(
                Text,
                &pin.command,
                format!("{}  ·  {}", pin.wanted, pin.source),
            );
        }
    }
    for f in fs {
        let res = r.tools.get(f.command);
        if f.kind == "shadowed" && res.is_some_and(|res| r.mismatched(f.command, res)) {
            continue;
        }
        let (tone, label) = finding_label(f);
        let explanation = match (all, f.kind, res) {
            (false, "shadowed", Some(res)) => res
                .winner()
                .map_or(f.explanation.as_str(), |h| priority(h, res)),
            (false, "mismatch", _) => "The inferred version differs from the project request.",
            _ => &f.explanation,
        };
        p.section(tone, label, format!("{}  ·  {explanation}", f.command));
        if let Some(res) = res
            && (all || f.kind != "skipped")
        {
            if all {
                for h in res
                    .candidates
                    .iter()
                    .filter(|h| matches!(h.state, State::Selected | State::Shadowed))
                {
                    p.row(Muted, h.state.label(), result(Some(h)));
                }
            } else if let Some(h) = res.winner() {
                p.row(Mint, "selected", candidate(h));
                alternatives(&mut p, res);
            }
        }
        p.row(Mint, "next", advice(r, f, all));
    }
    if all && fs.is_empty() && problems == 0 {
        p.section(
            Mint,
            "CLEAR",
            "No conflicts detected in the checks performed.",
        );
    }
    if !all {
        p.section(
            Iris,
            "TOOLS",
            plural(
                r.count(),
                "development tool detected",
                "development tools detected",
            ),
        );
        p.row(
            Muted,
            "details",
            "Run why doctor --all for PATH details and the full inventory.",
        );
        return p;
    }
    p.section(Iris, "TOOLS", "Full inventory");
    for (name, res) in &r.tools {
        if let Some(h) = res.winner() {
            p.row(
                Muted,
                &rank(h.rank),
                format!("{name}  ·  {}", compact(&h.path)),
            );
        }
    }
    p
}
fn command_change(p: &mut Page, c: &crate::compare::Change, tui: bool) {
    let mut versions_shown = false;
    if tui
        && let Some(before) = c.before.winner().and_then(|h| h.version.as_ref())
        && let Some(after) = c.after.winner().and_then(|h| h.version.as_ref())
        && before != after
    {
        p.row(
            Iris,
            "Version",
            format!("{before} → {after} (inferred from paths)"),
        );
        versions_shown = true;
    }
    for (label, tone, res) in [("− before", Coral, &c.before), ("+ after", Mint, &c.after)] {
        let value = match res.winner() {
            Some(h) if versions_shown => {
                let mut path = candidate_path(h);
                if let Some(manager) = &h.manager {
                    path += &format!(" · {manager}");
                }
                path
            }
            winner => result(winner),
        };
        p.row(tone, label, value);
        if c.cause == crate::compare::Cause::FileChanged
            && let Some(file) = res.winner().and_then(|h| h.file.as_ref())
        {
            p.row(
                Muted,
                "metadata",
                format!(
                    "{} bytes  ·  mtime {} (Unix ns)",
                    file.bytes,
                    file.modified_ns
                        .map(|ns| ns.to_string())
                        .unwrap_or_else(|| "unknown".into())
                ),
            );
        }
        if c.cause == crate::compare::Cause::Alternatives {
            for h in res.candidates.iter().filter(|h| h.state != State::Selected) {
                p.row(Muted, h.state.label(), result(Some(h)));
            }
        }
    }
}

fn path_changes(p: &mut Page, d: &Delta) {
    for e in &d.path {
        let pos = |v: Option<usize>| v.map(rank).unwrap_or_else(|| "  –".into());
        p.row(
            if e.after.is_none() {
                Coral
            } else if e.before.is_none() {
                Mint
            } else {
                Gold
            },
            &format!("{} → {}", pos(e.before), pos(e.after)),
            format!(
                "{}{}",
                compact(&e.path),
                if e.health_changed {
                    "  ·  health changed"
                } else {
                    ""
                }
            ),
        );
        if e.health_changed {
            for (label, issues) in [("− before", &e.issues_before), ("+ after", &e.issues_after)]
            {
                let status = if issues.is_empty() {
                    "clear".into()
                } else {
                    issues
                        .iter()
                        .map(|i| i.label())
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                p.row(Muted, label, status);
            }
        }
    }
}

pub fn delta(d: &Delta, all: bool) -> Page {
    let mut p = Page::default();
    title(&mut p, "diff", format!("{}  →  {}", d.from, d.to));
    if let Some((name, winner)) = &d.unchanged {
        p.row(
            Muted,
            "unchanged",
            format!("{name}  ·  {}", result(winner.as_ref())),
        );
    }
    if !d.changed() {
        p.section(
            Mint,
            "IDENTICAL",
            "No differences in the compared evidence.",
        );
        return p;
    }
    p.row(
        Text,
        "changes",
        format!(
            "{}   ·   {}   ·   {}",
            plural(d.commands.len(), "command", "commands"),
            plural(d.path.len(), "PATH entry", "PATH entries"),
            plural(d.context.len(), "context field", "context fields")
        ),
    );
    let mut tips = BTreeSet::new();
    for c in d.commands.iter().take(if all { usize::MAX } else { 12 }) {
        p.section(
            Gold,
            "COMMAND",
            format!("{}   ·   {}", c.name, c.cause.label()),
        );
        command_change(&mut p, c, false);
        if tips.insert(c.cause) {
            p.row(Iris, "next", c.cause.fix());
        }
    }
    if !all && d.commands.len() > 12 {
        p.section(
            Muted,
            "more",
            format!(
                "{} other command changes · use --all or --command NAME",
                d.commands.len() - 12
            ),
        );
    }
    if !d.path.is_empty() {
        p.section(Iris, "PATH", "Search order");
        path_changes(&mut p, d);
    }
    for (k, [x, y]) in &d.context {
        p.section(Iris, "CONTEXT", k);
        p.row(Coral, "− before", if x.is_empty() { "—" } else { x });
        p.row(Mint, "+ after", if y.is_empty() { "—" } else { y });
    }
    p
}
pub fn share(s: &Summary) -> Page {
    let mut p = Page::default();
    title(
        &mut p,
        "share",
        "paths, custom names and values omitted".into(),
    );
    for (label, count) in &s.counts {
        p.row(Iris, &count.to_string(), label);
    }
    for (name, issue) in &s.diagnostics {
        p.row(Gold, "•", format!("{name}  ·  {issue}"));
    }
    p
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutralizes_terminal_sequences() {
        assert_eq!(clean("a\x1b]8\r\n\u{202e}"), "a�]8���");
    }
    #[test]
    fn wraps_unicode_without_cutting_codepoints() {
        let mut p = Page::default();
        p.row(Text, "ok", "世界世界abcde");
        assert_eq!(p.wrap(23).len(), 2);
    }
}
