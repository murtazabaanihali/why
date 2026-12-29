//! Deliberately NOT a redacted serialization of a Report. Only static vocabulary,
//! enums and counts can cross this boundary, even for tampered snapshots.
use crate::{
    compare::{Cause, Delta},
    diagnose::Finding,
    scan::{COMMON, Report, SCHEMA},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct Summary {
    schema: u8,
    share: bool,
    kind: &'static str,
    pub counts: BTreeMap<&'static str, usize>,
    pub diagnostics: Vec<(&'static str, &'static str)>,
}
fn label(name: &str) -> &'static str {
    COMMON
        .iter()
        .copied()
        .find(|&k| k == name)
        .unwrap_or("custom command")
}
impl Summary {
    fn new(kind: &'static str) -> Self {
        Self {
            schema: SCHEMA,
            share: true,
            kind,
            counts: BTreeMap::new(),
            diagnostics: vec![],
        }
    }
    pub fn report(report: &Report, findings: &[Finding<'_>], single: bool) -> Self {
        let mut s = Self::new(if single { "explain" } else { "doctor" });
        s.counts.insert("PATH entries", report.path.len());
        s.counts.insert("PATH warnings", report.path_problems());
        s.counts.insert("resolved commands", report.count());
        for e in &report.path {
            for issue in &e.issues {
                use crate::scan::Issue::*;
                let code = match issue {
                    Empty => "empty",
                    Relative => "relative",
                    Missing => "missing directory",
                    NotDirectory => "not a directory",
                    Inaccessible => "inaccessible",
                    WorldWritable => "world writable",
                    Duplicate(_) => "duplicate",
                    Unreadable => "incomplete scan",
                };
                *s.counts.entry(code).or_default() += 1;
            }
        }
        if single && let Some((name, r)) = report.tools.first_key_value() {
            s.diagnostics.push((
                label(name),
                if r.winner().is_some() {
                    "selected"
                } else {
                    "not found"
                },
            ));
            for hit in &r.candidates {
                *s.counts.entry(hit.state.label()).or_default() += 1;
            }
        }
        for f in findings {
            s.diagnostics.push((label(f.command), f.kind));
        }
        s
    }
    pub fn diff(d: &Delta) -> Self {
        let mut s = Self::new("diff");
        s.counts.insert("PATH changes", d.path.len());
        s.counts.insert("command changes", d.commands.len());
        for k in d.context.keys() {
            s.diagnostics.push((k, "changed"));
        }
        let mut custom = BTreeMap::<Cause, usize>::new();
        for c in &d.commands {
            if COMMON.contains(&c.name.as_str()) {
                s.diagnostics.push((label(&c.name), c.cause.label()));
            } else {
                *custom.entry(c.cause).or_default() += 1;
            }
        }
        for (cause, count) in custom {
            s.counts.insert(cause.label(), count);
        }
        s
    }
}
