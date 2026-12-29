//! A single presentation model for plain text, ANSI and the interactive UI.
use crate::{
    compare::Delta,
    diagnose::{self, Finding},
    evidence,
    scan::{self, Hit, Report, State},
    share::Summary,
};
use std::{collections::BTreeSet, fmt::Write};
use unicode_width::UnicodeWidthChar;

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
            let mut rest = r.body.as_str();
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
fn result(h: Option<&Hit>) -> String {
    match h {
        None => "not found".into(),
        Some(h) => {
            let mut line = format!("{}  {}", rank(h.rank), compact(&h.path));
            if let Some(t) = &h.target {
                line += &format!(" → {}", compact(t));
            }
            let meta = hint(h);
            if !meta.is_empty() {
                line += &format!("  ·  {meta}");
            }
            line
        }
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
pub fn explain(r: &Report, name: &str, all: bool, tui: bool) -> Page {
    let mut p = Page::default();
    let Some(res) = r.tools.get(name) else {
        return p;
    };
    let winner = res.winner();
    if !tui {
        title(
            &mut p,
            name,
            if winner.is_some() {
                "external command"
            } else {
                "not found"
            }
            .into(),
        );
    }
    if let Some(h) = winner {
        p.section(Mint, "SELECTED", compact(&h.path));
        if let Some(t) = &h.target {
            p.row(Iris, "resolves to", compact(t));
        }
        if !hint(h).is_empty() {
            p.row(Iris, "evidence", hint(h));
        }
        if h.version.is_none() && r.pins_for(name).next().is_some() {
            p.row(
                Muted,
                "version",
                "Not established from paths. A shim may choose its runtime later.",
            );
        }
        p.row(
            Muted,
            "why",
            if h.rank == 0 {
                "Explicit path bypasses PATH.".into()
            } else {
                format!(
                    "First runnable match at {} of {}.",
                    rank(h.rank),
                    plural(r.path.len(), "PATH entry", "PATH entries")
                )
            },
        );
    } else {
        p.section(Coral, "NOT FOUND", name);
    }
    for pin in r.pins_for(name) {
        let (tone, label) = match winner
            .and_then(|h| h.version.as_ref())
            .and_then(|v| evidence::matches(&pin.wanted, v))
        {
            Some(true) => (Mint, "compatible hint"),
            Some(false) => (Coral, "possible mismatch"),
            None => (Gold, "not verified"),
        };
        p.section(
            tone,
            "PROJECT",
            format!("{}  →  {}   ·   {label}", pin.source, pin.wanted),
        );
    }
    if res.candidates.len() > 1 || (winner.is_none() && !res.candidates.is_empty()) {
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
    let mut fs = Vec::new();
    diagnose::reasons(r, name, res, true, &mut fs);
    let is_shell = fs.iter().any(|f| f.kind == "shell");
    for f in fs {
        if f.kind == "shadowed" && r.mismatched(name, res) {
            continue;
        }
        p.section(
            if matches!(f.kind, "mismatch" | "conflicting_pins") {
                Coral
            } else {
                Gold
            },
            "DIAGNOSIS",
            f.explanation,
        );
        p.row(Mint, "next", f.fix);
    }
    if !scan::explicit(name) {
        if all {
            p.section(
                Iris,
                "PATH",
                "Search order · duplicate directories probed once",
            );
            for i in 0..r.path.len() {
                entry(&mut p, r, i);
            }
        } else if r.path_problems() > 0 {
            p.section(
                Gold,
                "PATH",
                format!(
                    "{}   ·   {}",
                    plural(r.path_problems(), "warning", "warnings"),
                    if tui {
                        "press 2 for Doctor"
                    } else {
                        "run why doctor for details"
                    }
                ),
            );
        }
        if !tui && !is_shell {
            p.section(Muted, "shell", diagnose::shell_tip());
        }
    }
    p
}
pub fn doctor(r: &Report, fs: &[Finding<'_>], all: bool) -> Page {
    let mut p = Page::default();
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
    if r.path.is_empty() {
        p.section(
            Coral,
            "NO PATH",
            "Set PATH to the trusted executable directories for this environment.",
        );
    } else if all || r.path_problems() > 0 {
        p.section(
            Iris,
            "PATH",
            format!("{} entries need attention", r.path_problems()),
        );
        let mut shown = BTreeSet::new();
        for (i, d) in r.path.iter().enumerate() {
            if !all && d.issues.is_empty() {
                continue;
            }
            entry(&mut p, r, i);
            for issue in &d.issues {
                if shown.insert(issue.fix()) {
                    p.row(Mint, "next", issue.fix());
                }
            }
        }
    }
    if !r.markers.is_empty() {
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
        if f.kind == "shadowed"
            && r.tools
                .get(f.command)
                .is_some_and(|res| r.mismatched(f.command, res))
        {
            continue;
        }
        p.section(
            if matches!(f.kind, "mismatch" | "missing_pin" | "conflicting_pins") {
                Coral
            } else {
                Gold
            },
            "CHECK",
            format!("{}  ·  {}", f.command, f.explanation),
        );
        if let Some(res) = r.tools.get(f.command) {
            for h in res
                .candidates
                .iter()
                .filter(|h| matches!(h.state, State::Selected | State::Shadowed))
            {
                p.row(Muted, h.state.label(), result(Some(h)));
            }
        }
        p.row(Mint, "next", &f.fix);
    }
    if fs.is_empty() && r.path_problems() == 0 {
        p.section(
            Mint,
            "CLEAR",
            "No conflicts detected in the checks performed.",
        );
    }
    p.section(
        Iris,
        "TOOLS",
        if all {
            "Full inventory"
        } else {
            "Development tools · use --all for the full inventory"
        },
    );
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
        for (label, tone, res) in [("− before", Coral, &c.before), ("+ after", Mint, &c.after)] {
            p.row(tone, label, result(res.winner()));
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
                for (label, issues) in
                    [("− before", &e.issues_before), ("+ after", &e.issues_after)]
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
