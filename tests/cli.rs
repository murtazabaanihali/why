//! Exercise the actual binary. Only child processes receive fixture environment changes.
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Lab(TempDir);
impl Lab {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn file(&self, path: &str, contents: &str) -> PathBuf {
        // Build native paths even when the fixture uses '/' on Windows.
        let mut p = self.root().to_path_buf();
        p.extend(path.split('/'));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, contents).unwrap();
        p
    }
    fn tool(&self, path: &str) -> PathBuf {
        let path = format!("{path}{}", if cfg!(windows) { ".exe" } else { "" });
        let p = self.file(&path, "#!/bin/sh\necho UNSAFE > CALLED\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }
    fn cmd(&self, dirs: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_why"));
        c.current_dir(self.root())
            .env(
                "PATH",
                env::join_paths(dirs.iter().map(|p| self.root().join(p))).unwrap(),
            )
            .env("WHY_SNAPSHOT_DIR", self.root().join("store"))
            .env("PATHEXT", ".COM;.EXE;.BAT;.CMD")
            .env("SECRET_TOKEN", "NEVER_DISCLOSE")
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .env_remove("JAVA_HOME")
            .env("NVM_BIN", "NEVER_DISCLOSE");
        c
    }
    fn run(&self, dirs: &[&str], args: &[&str], code: i32) -> Output {
        let o = self.cmd(dirs).args(args).output().unwrap();
        assert_eq!(o.status.code(), Some(code), "{args:?}: {o:?}");
        for bytes in [&o.stdout, &o.stderr] {
            let s = String::from_utf8_lossy(bytes);
            assert!(!s.contains("NEVER_DISCLOSE"));
            assert!(!s.contains('\x1b'));
        }
        assert!(!self.root().join("CALLED").exists());
        o
    }
    fn text(&self, dirs: &[&str], args: &[&str], code: i32) -> String {
        String::from_utf8(self.run(dirs, args, code).stdout).unwrap()
    }
    fn json(&self, dirs: &[&str], args: &[&str], code: i32) -> Value {
        let mut options = args.to_vec();
        options.push("--json");
        let o = self.run(dirs, &options, code);
        serde_json::from_slice(if code == 2 { &o.stderr } else { &o.stdout }).unwrap()
    }
}
#[test]
fn concise_lookup_keeps_the_trace_opt_in() {
    let l = Lab::new();
    let node = l.tool("bin/node");
    let dirs = &["missing", "bin", "bin"];
    let text = l.text(dirs, &["node"], 0);
    let first = text.lines().next().unwrap();
    let relative = node.strip_prefix(l.root()).unwrap().to_str().unwrap();
    assert!(
        first.contains("node → ") && first.ends_with(relative),
        "{text}"
    );
    assert!(text.contains("No competing executable found on PATH."));
    // A symlink in the temp directory itself can add a resolved target.
    assert_eq!(
        text.lines()
            .filter(|line| !line.contains("resolves to"))
            .count(),
        2
    );
    let trace = l.text(dirs, &["--all", "node"], 0);
    for detail in [
        "Search order",
        "directory missing",
        "same directory as #02",
        "shell",
    ] {
        assert!(trace.contains(detail), "{trace}");
    }
    assert!(!trace.contains("NAME"));
    let missing = l.text(dirs, &["python"], 1);
    assert!(missing.contains("python on PATH"));
    assert!(missing.contains("virtual environment"));
    assert!(!missing.contains("warnings"));
    let builtin = l.text(dirs, &["cd"], 1);
    assert!(builtin.contains("SHELL"));
    assert!(!builtin.contains("NAME"));
}

#[test]
fn doctor_groups_issues_but_counts_affected_entries_once() {
    let l = Lab::new();
    l.tool("bin/git");
    let dirs = &["bin", "bin", "missing", "missing"];
    let text = l.text(dirs, &["doctor", "--check"], 1);
    for summary in [
        "3 entries need attention",
        "2 duplicate entries",
        "2 missing directories",
        "1 development tool detected",
        "why doctor --all",
    ] {
        assert!(text.contains(summary), "{text}");
    }
    assert!(!text.contains(l.root().to_str().unwrap()));
    assert!(!text.contains("NVM_BIN"));
    let trace = l.text(dirs, &["doctor", "--all"], 0);
    for detail in [
        "same directory as #01",
        "directory missing",
        "Full inventory",
        "git",
        "NVM_BIN",
    ] {
        assert!(trace.contains(detail), "{trace}");
    }
}

#[test]
fn compact_conflicts_show_paths_not_rank_numbers() {
    let l = Lab::new();
    let first = l.tool("first/git");
    let second = l.tool("second/git");
    for command in ["git", "doctor"] {
        let text = l.text(&["first", "second"], &[command], 0);
        assert!(text.contains("PATH lists this directory before the alternatives."));
        assert!(text.contains("alternative"));
        assert!(
            text.find(first.strip_prefix(l.root()).unwrap().to_str().unwrap())
                .unwrap()
                < text
                    .find(second.strip_prefix(l.root()).unwrap().to_str().unwrap())
                    .unwrap()
        );
        assert!(!text.contains('#'));
    }
}

#[test]
fn priority_version_mismatch_and_remediation() {
    let l = Lab::new();
    let old = ".nvm/versions/node/v18.20.1/bin";
    let new = ".nvm/versions/node/v22.6.0/bin";
    l.file(".nvmrc", "22\n");
    l.tool(&format!("{old}/node"));
    l.tool(&format!("{new}/node"));
    let v = l.json(&[old, old, new], &["node"], 0);
    let c = &v["tools"]["node"]["candidates"];
    assert_eq!(c.as_array().unwrap().len(), 2);
    assert_eq!(c[0]["rank"], 1);
    assert_eq!(c[1]["rank"], 3);
    assert_eq!(c[1]["state"], "shadowed");
    assert_eq!(c[0]["manager"], "nvm");
    assert_eq!(c[1]["version"], "22.6.0");
    assert_eq!(v["findings"][0]["kind"], "mismatch");
    assert!(v["findings"][0]["fix"].as_str().unwrap().contains("#03"));
    for command in ["node", "doctor"] {
        let text = l.text(&[old, old, new], &[command], 0);
        assert!(text.contains("CONFLICT"), "{text}");
        assert!(text.contains("22.6.0 looks compatible"));
        assert!(!text.contains("#03"));
    }
    let trace = l.text(&[old, old, new], &["node", "--all"], 0);
    assert!(trace.contains("PATH #03 looks compatible"));
    l.run(&[old, new], &["doctor", "--check"], 1);
    l.run(&[new], &["doctor", "--check"], 0);
    assert!(!l.root().join("store").exists());
}
#[test]
fn no_implicit_execution_and_missing_diagnostics() {
    let l = Lab::new();
    l.tool("bin/custom");
    l.tool("bin/doctor");
    l.file(
        "package.json",
        r#"{"scripts":{"start":"NEVER_DISCLOSE"},"engines":{"node":">=20"}}"#,
    );
    let v = l.json(&["bin"], &["node"], 1);
    assert_eq!(v["findings"][0]["kind"], "missing");
    assert!(v["findings"][0]["fix"].as_str().unwrap().contains("Node"));
    l.run(&["bin"], &["--", "doctor"], 0);
    l.run(&["bin"], &["custom"], 0);
    let all = l.json(&["bin", "missing"], &["doctor", "--all"], 0);
    assert!(all["tools"]["custom"].is_object());
    assert!(
        all["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "missing_pin")
    );
    l.run(&["bin"], &["snapshot", "terminal"], 0);
    let data = fs::read_to_string(l.root().join("store/terminal.json")).unwrap();
    assert!(!data.contains("NEVER_DISCLOSE"));
}
#[test]
fn snapshot_lifecycle_and_semantic_diff() {
    let l = Lab::new();
    for file in [
        "first/widget",
        "second/widget",
        "second/helper",
        "third/extra",
    ] {
        l.tool(file);
    }
    l.run(&["first", "second"], &["snapshot", "terminal"], 0);
    l.json(&["second"], &["snapshot", "terminal"], 2);
    l.run(&["third", "second", "first"], &["snapshot", "ide"], 0);
    assert_eq!(
        l.json(&[], &["snapshots"], 0)["snapshots"],
        serde_json::json!(["ide", "terminal"])
    );
    let v = l.json(&["first"], &["diff", "terminal", "ide", "--check"], 1);
    let commands = v["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0]["cause"], "reordered");
    assert_eq!(commands[0]["name"], "widget");
    assert_eq!(commands[1]["cause"], "gained");
    let v = l.json(
        &["second"],
        &["diff", "terminal", "live", "-c", "widget"],
        0,
    );
    assert_eq!(v["commands"][0]["cause"], "directory_removed");
    let v = l.json(
        &["first", "second"],
        &["diff", "terminal", "live", "--check"],
        0,
    );
    assert!(v["commands"].as_array().unwrap().is_empty());
    l.run(&["second"], &["snapshot", "ide", "--replace"], 0);
    l.run(&[], &["remove", "ide"], 0);
    l.run(&[], &["diff", "terminal", "ide"], 2);
}
#[test]
fn context_only_and_hostile_snapshot() {
    let l = Lab::new();
    l.tool("bin/python");
    l.file(".python-version", "3.12");
    l.run(&["bin"], &["snapshot", "a"], 0);
    l.file(".python-version", "3.13");
    let v = l.json(&["bin"], &["diff", "a", "live", "--check"], 1);
    assert!(v["context"]["project pins"].is_array());
    let mut snap: Value =
        serde_json::from_slice(&fs::read(l.root().join("store/a.json")).unwrap()).unwrap();
    snap["cwd"] = "\x1b]8;private-folder\x07".into();
    snap["tools"]["python"]["candidates"][0]["path"] = "private-folder".into();
    l.file("store/b.json", &snap.to_string());
    l.run(&[], &["diff", "a", "b"], 0);
    let share = l.json(&[], &["diff", "a", "b", "--share"], 0);
    assert!(!share.to_string().contains("private-folder"));
    snap["schema"] = 99.into();
    l.file("store/b.json", &snap.to_string());
    l.json(&[], &["diff", "a", "b"], 2);
    l.file("store/b.json", "not json");
    l.run(&[], &["diff", "a", "b"], 2);
}
#[test]
fn sharing_is_allowlisted_not_search_and_replace() {
    let l = Lab::new();
    l.tool("private-dir/secretcmd");
    l.tool("other/secretcmd");
    l.file(".nvmrc", "83.42.99");
    l.run(&["private-dir"], &["snapshot", "private-label"], 0);
    for args in [
        &["doctor", "--all"][..],
        &["secretcmd"],
        &["diff", "private-label", "live"],
    ] {
        for json in [true, false] {
            let mut a = args.to_vec();
            a.push("--share");
            if json {
                a.push("--json");
            }
            let o = l.run(&["other", "private-dir"], &a, 0);
            let s = String::from_utf8(o.stdout).unwrap();
            for secret in [
                "private-",
                "secretcmd",
                "83.42.99",
                l.root().to_str().unwrap(),
            ] {
                assert!(!s.contains(secret), "{s}");
            }
        }
    }
    l.run(&[], &["snapshot", "oops", "--share"], 2);
    assert!(!l.root().join("store/oops.json").exists());
}
#[test]
fn explicit_paths_bypass_priority() {
    let l = Lab::new();
    l.tool("bin/tool");
    l.tool("alt/tool");
    let text = l.text(&["bin"], &["./alt/tool"], 0);
    assert!(text.contains("PATH was not searched"));
    assert!(!text.contains("No competing"));
    let v = l.json(&["bin"], &["./alt/tool"], 0);
    let c = &v["tools"]["./alt/tool"]["candidates"];
    assert_eq!(c[0]["rank"], 0);
    assert_eq!(c.as_array().unwrap().len(), 1);
}
#[test]
fn conflicting_pins_do_not_claim_a_shim_version() {
    let l = Lab::new();
    l.file(".node-version", "20");
    l.file(".nvmrc", "22");
    l.tool(".asdf/shims/node");
    let v = l.json(&[".asdf/shims"], &["node"], 0);
    assert_eq!(v["findings"][0]["kind"], "conflicting_pins");
    let hit = &v["tools"]["node"]["candidates"][0];
    assert_eq!(hit["manager"], "asdf");
    assert!(hit.get("version").is_none());
    let text = l.text(&[".asdf/shims"], &["node"], 0);
    assert!(text.contains("asdf (inferred from path)"));
    assert!(text.contains("Unknown from the path"));
    assert!(text.contains("not verified"));
    l.file(".node-version", "22.12");
    l.run(&[".asdf/shims"], &["doctor", "--check"], 0);
}

#[test]
fn batch_mode_and_completions() {
    let l = Lab::new();
    l.run(&[], &[], 2);
    l.json(&[], &[], 2);
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        let o = l.run(&[], &["completions", shell], 0);
        assert!(String::from_utf8(o.stdout).unwrap().contains("snapshot"));
    }
}
#[cfg(unix)]
#[test]
fn python_target_is_separate_from_the_selected_path_and_version_hint() {
    let l = Lab::new();
    let exe = l.tool("bin/python3.14");
    std::os::unix::fs::symlink(exe, l.root().join("bin/python")).unwrap();
    let text = l.text(&["bin"], &["python"], 0);
    assert!(text.lines().next().unwrap().ends_with("bin/python"));
    assert!(
        text.lines()
            .any(|s| s.contains("resolves to") && s.ends_with("bin/python3.14"))
    );
    assert!(text.contains("3.14 (inferred from path)"));
}

#[cfg(unix)]
#[test]
fn rejects_non_executables_and_follows_links_without_running_them() {
    use std::os::unix::fs::symlink;
    let l = Lab::new();
    l.file("one/demo", "not executable");
    let exe = l.tool("two/demo");
    let replacement = l.tool("next/version");
    l.file("three/other", "");
    symlink(&exe, l.root().join("three/demo")).unwrap();
    symlink("gone", l.root().join("one/missing")).unwrap();
    let v = l.json(&["one", "three", "two"], &["demo"], 0);
    let c = &v["tools"]["demo"]["candidates"];
    assert_eq!(c[0]["state"], "not_executable");
    assert_eq!(c[1]["state"], "selected");
    assert_eq!(c[2]["state"], "same_target");
    let text = l.text(&["one", "three", "two"], &["demo"], 0);
    assert!(text.contains("resolves to"));
    assert!(text.contains("No competing executable"));
    assert!(text.contains("not executable"));
    assert!(!text.contains("alternative"));
    let trace = l.text(&["one", "three", "two"], &["demo", "--all"], 0);
    assert!(trace.contains("same target"));
    let v = l.json(&["one"], &["missing"], 1);
    assert_eq!(
        v["tools"]["missing"]["candidates"][0]["state"],
        "broken_link"
    );
    l.run(&["three"], &["snapshot", "before"], 0);
    fs::remove_file(l.root().join("three/demo")).unwrap();
    symlink(replacement, l.root().join("three/demo")).unwrap();
    let d = l.json(&["three"], &["diff", "before", "live"], 0);
    assert_eq!(d["commands"][0]["cause"], "retargeted");
}
#[cfg(unix)]
#[test]
fn sanitizes_hostile_filenames_in_human_output() {
    let l = Lab::new();
    l.tool("bin/bad\x1b[31m\n");
    l.run(&["bin"], &["bad\x1b[31m\n"], 0);
    let trace = l.text(&["bin"], &["bad\x1b[31m\n", "--all"], 0);
    assert!(!trace.contains("type -a"));
    l.run(&["bin"], &["doctor", "--all"], 0);
}
#[cfg(windows)]
#[test]
fn windows_matches_extension_and_directory_order() {
    let l = Lab::new();
    l.file("one/TEST.cmd", "");
    l.tool("two/test");
    l.tool("one/test");
    let v = l.json(&["one", "two"], &["TEST"], 0);
    let c = &v["tools"]["test"]["candidates"];
    assert!(c[0]["path"].as_str().unwrap().ends_with(".exe"));
    assert_eq!(c[1]["rank"], 1);
    assert_eq!(c[2]["rank"], 2);
    let text = l.text(&["one", "two"], &["TEST"], 0);
    assert!(text.contains("PATHEXT"));
    assert_eq!(text.matches("  alternative ").count(), 2);
    l.run(&["one"], &["Test.CMD"], 0);
}

#[test]
fn activation_conflicts_never_copy_marker_values() {
    let l = Lab::new();
    l.tool("bin/node");
    let run = |p: &str| {
        let o = l
            .cmd(&["bin"])
            .env("NVM_BIN", l.root().join(p))
            .args(["node", "--json"])
            .output()
            .unwrap();
        assert!(o.status.success());
        assert!(!String::from_utf8_lossy(&o.stdout).contains("private-value"));
        serde_json::from_slice::<Value>(&o.stdout).unwrap()
    };
    assert_eq!(run("private-value")["activation"]["node"], "NVM_BIN");
    assert_eq!(run("bin")["activation"], serde_json::json!({}));
}

#[test]
fn detect_in_place_change_without_reading_contents() {
    let l = Lab::new();
    let p = l.tool("bin/hello");
    l.run(&["bin"], &["snapshot", "saved"], 0);
    fs::write(&p, "NEVER_DISCLOSE").unwrap();
    let d = l.json(&["bin"], &["diff", "saved", "live"], 0);
    assert_eq!(d["commands"][0]["cause"], "file_changed");
    let d = l.json(
        &["bin"],
        &["diff", "saved", "live", "--command", "absent", "--check"],
        0,
    );
    assert_eq!(d["unchanged"], serde_json::json!(["absent", null]));
}
#[cfg(unix)]
#[test]
fn hard_links_are_not_competing_installs() {
    let l = Lab::new();
    let p = l.tool("one/tool");
    l.file("two/spacer", "");
    fs::hard_link(p, l.root().join("two/tool")).unwrap();
    let v = l.json(&["one", "two"], &["tool"], 0);
    assert_eq!(v["tools"]["tool"]["candidates"][1]["state"], "same_target");
    assert!(!v.to_string().contains("identity"));
}
