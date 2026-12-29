//! Browsable summaries of the same captured evidence as the full reports.
use super::*;
use crate::compare::Cause;

pub struct Item {
    pub title: String,
    pub tone: Tone,
    pub details: Page,
}

#[derive(Default)]
pub struct Outline {
    pub summary: String,
    pub note: Option<String>,
    pub items: Vec<Item>,
}

impl Outline {
    fn push(&mut self, tone: Tone, title: String, details: Page) {
        self.items.push(Item {
            tone,
            title: clean(&title),
            details,
        });
    }
}

fn issue(f: &Finding<'_>) -> (Tone, &'static str) {
    match f.kind {
        "mismatch" => (Coral, "Version conflict"),
        "conflicting_pins" => (Coral, "Conflicting project requests"),
        "missing_pin" => (Coral, "Requested command not found"),
        "activation" => (Coral, "Outside the expected environment"),
        "shadowed" => (Gold, "Multiple executables"),
        "alias" => (Gold, "Possible app execution alias"),
        "skipped" => (Gold, "Skipped file"),
        _ => (Gold, "Check selection"),
    }
}

/// Index each affected command once, even when several findings explain it.
#[derive(Default)]
pub struct Health {
    pub alerts: BTreeMap<String, Tone>,
    pub outline: Outline,
    pub count: usize,
}

pub fn health(r: &Report) -> Health {
    let mut health = Health::default();
    let mut commands = BTreeMap::new();
    for f in diagnose::findings(r, false) {
        commands.entry(f.command).or_insert_with(Vec::new).push(f);
    }
    let mut tools = commands.into_iter().collect::<Vec<_>>();
    for (_, findings) in &mut tools {
        findings.sort_by_key(|f| issue(f).0 != Coral);
    }
    tools.sort_by_key(|(name, fs)| (issue(&fs[0]).0 != Coral, !scan::COMMON.contains(name)));
    let out = &mut health.outline;
    health.count = tools.len() + r.path_problems();
    let mut summary = Vec::new();
    if !tools.is_empty() {
        summary.push(format!(
            "{} to review",
            plural(tools.len(), "command", "commands")
        ));
    }
    if r.path.is_empty() {
        summary.push("No search path".into());
    } else if r.path_problems() > 0 {
        summary.push(format!(
            "{} with issues",
            plural(r.path_problems(), "PATH entry", "PATH entries")
        ));
    }
    out.summary = if summary.is_empty() {
        format!(
            "No issues found · {} detected",
            plural(r.count(), "command", "commands")
        )
    } else {
        summary.join(" · ")
    };
    for (name, fs) in tools {
        let (tone, reason) = issue(&fs[0]);
        health.alerts.insert(name.into(), tone);
        let mut details = explain(r, name, false, true);
        // The pin can refer to a canonical name without an inventory entry.
        if details.0.is_empty() {
            for f in fs {
                details.row(tone, "Check", f.explanation);
                details.row(Mint, "Next step", f.fix);
            }
        }
        out.push(tone, format!("{name}  ·  {reason}"), details);
    }
    let clear = scan::COMMON
        .iter()
        .filter(|&&name| {
            !health.alerts.contains_key(name)
                && r.tools.get(name).and_then(Resolution::winner).is_some()
        })
        .count();
    if clear > 0 && health.count > 0 {
        out.note = Some(format!(
            "✓ {} without findings",
            plural(clear, "development tool", "development tools")
        ));
    }
    if r.path.is_empty() {
        let mut details = Page::default();
        details.row(
            Mint,
            "Next step",
            "Set PATH to trusted executable directories for this environment.",
        );
        out.push(Coral, "No PATH directories to search".into(), details);
    }
    let mut groups = BTreeMap::new();
    for (i, dir) in r.path.iter().enumerate() {
        for issue in &dir.issues {
            groups
                .entry(issue_labels(issue))
                .or_insert_with(Vec::new)
                .push((i, issue));
        }
    }
    for ((one, many), entries) in groups {
        let mut details = Page::default();
        details.row(Mint, "Next step", entries[0].1.fix());
        for &(i, issue) in &entries {
            let mut path = compact(&r.path[i].path);
            if let Issue::Duplicate(original) = issue {
                path += &format!("  ·  same as {}", rank(*original));
            }
            details.row(Muted, &rank(i + 1), path);
        }
        out.push(Gold, plural(entries.len(), one, many), details);
    }
    health
}

pub fn changes(d: &Delta) -> Outline {
    let mut out = Outline::default();
    if !d.changed() {
        out.summary = "No differences in the compared evidence.".into();
        return out;
    }
    let counts = [
        (d.commands.len(), "command", "commands"),
        (d.path.len(), "PATH entry", "PATH entries"),
        (d.context.len(), "context field", "context fields"),
    ];
    let parts = counts
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| plural(n, one, many))
        .collect::<Vec<_>>();
    out.summary = format!("Changes: {}", parts.join(" · "));
    for c in &d.commands {
        let tone = match c.cause {
            Cause::Lost => Coral,
            Cause::Gained => Mint,
            _ => Gold,
        };
        let mut details = Page::default();
        command_change(&mut details, c, true);
        details.row(Mint, "Next step", c.cause.fix());
        let reason = match c.cause {
            Cause::Reordered => "The order of the matches reversed",
            Cause::Alternatives => "Fallbacks changed, not the selected file",
            Cause::FileChanged => "The file may have changed in place",
            _ => c.cause.label(),
        };
        out.push(tone, format!("{}  ·  {reason}", c.name), details);
    }
    if !d.path.is_empty() {
        let mut details = Page::default();
        details.row(
            Mint,
            "Next step",
            "Compare the directories and their order in both launch environments.",
        );
        path_changes(&mut details, d);
        out.push(
            Gold,
            "PATH  ·  search order or directory health changed".into(),
            details,
        );
    }
    for (key, [before, after]) in &d.context {
        let mut details = Page::default();
        for (tone, label, value) in [(Coral, "− before", before), (Mint, "+ after", after)] {
            details.row(tone, label, if value.is_empty() { "—" } else { value });
        }
        let tip = match *key {
            "working directory" | "project pins" => {
                "Compare the project directories and their version requests."
            }
            "activation warnings" | "markers" => {
                "Check which tools each environment activates before starting why."
            }
            "PATHEXT" | "PATH set" => "Check the search settings inherited by each process.",
            _ => "Check that both captures target the intended system.",
        };
        details.row(Mint, "Next step", tip);
        out.push(Iris, format!("Context  ·  {key} changed"), details);
    }
    out
}
