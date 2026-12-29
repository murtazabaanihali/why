//! Snapshot comparisons use captured facts only. Never re-stat paths from disk.
use crate::{
    scan::{Entry, Hit, Report, Resolution, SCHEMA},
    store,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub fn save(name: &str, report: &Report, replace: bool) -> Result<(), String> {
    let data = serde_json::to_vec(report).map_err(|_| "Cannot encode snapshot.")?;
    store::save(name, &data, replace)
}
pub fn read(name: &str) -> Result<Report, String> {
    let report: Report = serde_json::from_slice(&store::load(name)?)
        .map_err(|_| "Invalid or incompatible snapshot. Capture it again.")?;
    if report.schema != SCHEMA {
        return Err("Unsupported snapshot schema. Re-capture with this version of why.".into());
    }
    Ok(report)
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    Reordered,
    DirectoryRemoved,
    DirectoryAdded,
    CandidateChanged,
    Retargeted,
    FileChanged,
    EvidenceChanged,
    Lost,
    Gained,
    Alternatives,
}
impl Cause {
    pub fn label(self) -> &'static str {
        match self {
            Self::Reordered => "priority reversed",
            Self::DirectoryRemoved => "winning directory removed",
            Self::DirectoryAdded => "new directory took priority",
            Self::CandidateChanged => "different candidate selected",
            Self::Retargeted => "link target changed",
            Self::FileChanged => "file size or modification time changed",
            Self::EvidenceChanged => "version or manager hint changed",
            Self::Lost => "no longer found",
            Self::Gained => "now available",
            Self::Alternatives => "other candidates changed",
        }
    }
    pub fn fix(self) -> &'static str {
        match self {
            Self::Reordered => "Put the intended directory first in both launch environments.",
            Self::DirectoryRemoved | Self::Lost => {
                "Check which startup file adds the old directory. IDEs and hooks may skip it."
            }
            Self::DirectoryAdded | Self::Gained => {
                "Check where the new PATH entry or installation comes from."
            }
            Self::FileChanged => {
                "The same path may have been updated in place. Check recent installs; metadata alone cannot prove a version change."
            }
            Self::Retargeted | Self::EvidenceChanged => {
                "Check manager activation and the project pin; the selected path did not move."
            }
            Self::CandidateChanged => {
                "Check installations, execute permissions and extension order in both contexts."
            }
            Self::Alternatives => {
                "Review fallback installations before removing or reordering PATH entries."
            }
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Change {
    pub name: String,
    pub cause: Cause,
    pub before: Resolution,
    pub after: Resolution,
}
fn same_hit(a: &Hit, b: &Hit) -> bool {
    a.path == b.path
        && a.target == b.target
        && a.state == b.state
        && a.manager == b.manager
        && a.version == b.version
        && a.file == b.file
}
fn cause(
    a: &Resolution,
    b: &Resolution,
    old: &Report,
    new: &Report,
    old_dirs: &BTreeSet<&str>,
    new_dirs: &BTreeSet<&str>,
) -> Option<Cause> {
    let (x, y) = match (a.winner(), b.winner()) {
        (None, Some(_)) => return Some(Cause::Gained),
        (Some(_), None) => return Some(Cause::Lost),
        (Some(x), Some(y)) => (x, y),
        (None, None) => return (!equivalent(a, b)).then_some(Cause::Alternatives),
    };
    if x.path == y.path {
        if x.target != y.target {
            return Some(Cause::Retargeted);
        }
        if x.file != y.file {
            return Some(Cause::FileChanged);
        }
        if !same_hit(x, y) {
            return Some(Cause::EvidenceChanged);
        }
        return (!equivalent(a, b)).then_some(Cause::Alternatives);
    }
    if a.candidates
        .iter()
        .any(|h| h.path == y.path && h.state.runs())
        && b.candidates
            .iter()
            .any(|h| h.path == x.path && h.state.runs())
    {
        return Some(Cause::Reordered);
    }
    if old
        .path
        .get(x.rank.saturating_sub(1))
        .is_some_and(|d| !new_dirs.contains(d.path.as_str()))
    {
        return Some(Cause::DirectoryRemoved);
    }
    if new
        .path
        .get(y.rank.saturating_sub(1))
        .is_some_and(|d| !old_dirs.contains(d.path.as_str()))
    {
        return Some(Cause::DirectoryAdded);
    }
    Some(Cause::CandidateChanged)
}
fn equivalent(a: &Resolution, b: &Resolution) -> bool {
    a.candidates.len() == b.candidates.len()
        && a.candidates
            .iter()
            .zip(&b.candidates)
            .all(|(x, y)| same_hit(x, y))
}
#[derive(Debug, Serialize)]
pub struct PathChange {
    pub path: String,
    pub before: Option<usize>,
    pub after: Option<usize>,
    pub health_changed: bool,
    pub issues_before: Vec<crate::scan::Issue>,
    pub issues_after: Vec<crate::scan::Issue>,
}
// Pair repeated entries by occurrence. Compare *relative* order of common entries:
// inserting one directory at the front should not mark every later entry moved.
fn positions(entries: &[Entry]) -> BTreeMap<(&str, usize), usize> {
    let mut counts = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        let n = counts.entry(e.path.as_str()).or_insert(0);
        *n += 1;
        out.insert((e.path.as_str(), *n), i + 1);
    }
    out
}
fn paths(a: &[Entry], b: &[Entry]) -> Vec<PathChange> {
    let (left, right) = (positions(a), positions(b));
    let mut shared: Vec<_> = left.keys().filter(|k| right.contains_key(*k)).collect();
    shared.sort_by_key(|k| left[k]);
    let mut reordered = shared.clone();
    reordered.sort_by_key(|k| right[k]);
    let moved: BTreeSet<_> = shared
        .into_iter()
        .zip(reordered)
        .filter(|(k, l)| k != l)
        .map(|(k, _)| k)
        .collect();
    let mut out = Vec::new();
    for k in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
        let (before, after) = (left.get(k).copied(), right.get(k).copied());
        let health_changed = before.zip(after).is_some_and(|(i, j)| {
            let labels = |e: &Entry| {
                e.issues
                    .iter()
                    .map(std::mem::discriminant)
                    .collect::<Vec<_>>()
            };
            labels(&a[i - 1]) != labels(&b[j - 1])
        });
        if before.is_none() || after.is_none() || moved.contains(k) || health_changed {
            out.push(PathChange {
                path: k.0.into(),
                before,
                after,
                health_changed,
                issues_before: before.map(|i| a[i - 1].issues.clone()).unwrap_or_default(),
                issues_after: after.map(|i| b[i - 1].issues.clone()).unwrap_or_default(),
            });
        }
    }
    out.sort_by_key(|p| p.after.or(p.before));
    out
}
#[derive(Debug, Serialize)]
pub struct Delta {
    pub schema: u8,
    pub from: String,
    pub to: String,
    pub path: Vec<PathChange>,
    pub context: BTreeMap<&'static str, [String; 2]>,
    pub commands: Vec<Change>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unchanged: Option<(String, Option<Hit>)>,
}
impl Delta {
    pub fn changed(&self) -> bool {
        !self.path.is_empty() || !self.context.is_empty() || !self.commands.is_empty()
    }
}
pub fn diff(from: &str, to: &str, a: &Report, b: &Report, filter: Option<&str>) -> Delta {
    let mut context = BTreeMap::new();
    let pins = |r: &Report| {
        r.pins
            .iter()
            .map(|p| format!("{} {} ({})", p.command, p.wanted, p.source))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let activation = |r: &Report| {
        r.activation
            .iter()
            .map(|(n, k)| format!("{n} outside {k}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (label, x, y) in [
        ("activation warnings", activation(a), activation(b)),
        (
            "platform",
            format!("{} / {}", a.os, a.arch),
            format!("{} / {}", b.os, b.arch),
        ),
        ("working directory", a.cwd.clone(), b.cwd.clone()),
        ("PATH set", a.path_set.to_string(), b.path_set.to_string()),
        ("PATHEXT", a.extensions.join(";"), b.extensions.join(";")),
        ("markers", a.markers.join(", "), b.markers.join(", ")),
        ("project pins", pins(a), pins(b)),
    ] {
        if x != y {
            context.insert(label, [x, y]);
        }
    }
    let mut commands = Vec::new();
    let dirs_a = a.path.iter().map(|d| d.path.as_str()).collect();
    let dirs_b = b.path.iter().map(|d| d.path.as_str()).collect();
    let empty = Resolution::default();
    for name in a
        .tools
        .keys()
        .chain(b.tools.keys())
        .collect::<BTreeSet<_>>()
    {
        if filter.is_some_and(|s| s != name) {
            continue;
        }
        let x = a.tools.get(name).unwrap_or(&empty);
        let y = b.tools.get(name).unwrap_or(&empty);
        if let Some(cause) = cause(x, y, a, b, &dirs_a, &dirs_b) {
            commands.push(Change {
                name: name.clone(),
                cause,
                before: x.clone(),
                after: y.clone(),
            });
        }
    }
    commands.sort_by_key(|c| (!crate::scan::COMMON.contains(&c.name.as_str()), c.cause));
    Delta {
        schema: SCHEMA,
        from: from.into(),
        to: to.into(),
        unchanged: filter.filter(|_| commands.is_empty()).map(|n| {
            (
                n.to_owned(),
                b.tools.get(n).and_then(Resolution::winner).cloned(),
            )
        }),
        commands,
        path: paths(&a.path, &b.path),
        context,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn entries(s: &str) -> Vec<Entry> {
        s.chars()
            .map(|c| Entry {
                path: c.to_string(),
                issues: vec![],
            })
            .collect()
    }
    #[test]
    fn insertion_does_not_move_everything() {
        let p = paths(&entries("aba"), &entries("caba"));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].after, Some(1));
    }
    #[test]
    fn duplicates_and_swaps() {
        let p = paths(&entries("aba"), &entries("ba"));
        assert_eq!(p.len(), 3);
        assert!(p.iter().any(|c| c.after.is_none() && c.before == Some(3)));
    }
}
