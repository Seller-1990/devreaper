//! Each process gets its own private home. None of these tests run the system guard.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture(TempDir);
impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join("project")).unwrap();
        fs::create_dir_all(home.path().join(".config/devreaper")).unwrap();
        fs::write(
            home.path().join(".config/devreaper/config.toml"),
            "[guard]\nauto_reap_mode=\"permanent\"\n[quarantine]\nretention_hours=12\n",
        )
        .unwrap();
        Self(home)
    }
    fn home(&self) -> &Path {
        self.0.path()
    }
    fn data(&self) -> PathBuf {
        self.home().join(".local/share/devreaper")
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_devreaper"));
        cmd.env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env_remove("DEVREAPER_TASK_ID")
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .args(["--lang", "en"])
            .current_dir(self.home().join("project"));
        cmd
    }
    #[cfg(unix)]
    fn job(&self, args: &[&str], script: &str) -> Output {
        self.cli()
            .args(["task", "run", "--json"])
            .args(args)
            .args(["--", "/bin/sh", "-ec", script])
            .output()
            .unwrap()
    }
}
fn report(output: &Output) -> Value {
    let text = String::from_utf8_lossy(&output.stderr);
    serde_json::from_str(text.lines().last().unwrap()).unwrap_or_else(|_| panic!("{text}"))
}
fn path(value: &Value) -> &Path {
    Path::new(value.as_str().unwrap())
}

#[test]
fn spawn_error_reports_the_retained_path() {
    let f = Fixture::new();
    let out = f
        .cli()
        .args([
            "task",
            "run",
            "--json",
            "--",
            "nonexistent-devreaper-task-command",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let r = report(&out);
    assert!(path(&r["root"]).join("tmp").is_dir());
    assert!(r["outcome"]["reason"].is_string());
    assert!(r["outcome"]["archive_dir"].is_null());
}

#[test]
fn preview_creates_nothing_and_child_arguments_are_preserved() {
    let f = Fixture::new();
    let preview = f
        .cli()
        .args([
            "task",
            "run",
            "--dry-run",
            "--",
            "not-an-executable",
            "--arg",
        ])
        .output()
        .unwrap();
    assert!(preview.status.success());
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan["retention_hours"], 12);
    assert_eq!(plan["auto_archive"], true);
    assert_eq!(plan["quarantine_on_success"], true);
    assert!(!f.data().exists());
    let run = f
        .cli()
        .args([
            "task",
            "run",
            "--json",
            "--keep",
            "--",
            env!("CARGO_BIN_EXE_devreaper"),
            "--version",
        ])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stdout).starts_with("devreaper "));
    let r = report(&run);
    assert!(path(&r["root"]).is_dir());
    assert!(r["outcome"]["quarantine_id"].is_null());
    assert!(r["outcome"]["archive_dir"].is_null());
    assert!(!f.data().join("archives").exists());
}

#[cfg(unix)]
const JOB: &str = r#"
    test "$TMPDIR" = "$TMP" && test "$TMP" = "$TEMP"
    echo disposable > "$TMPDIR/intermediate"
    mkdir -p "$DEVREAPER_RESULTS_DIR/plots"
    echo 'score,42' > "$DEVREAPER_RESULTS_DIR/plots/score.csv"
    echo CHILD_OUTPUT
"#;

#[cfg(unix)]
const SCRATCH: &str = r#"echo disposable > "$TMPDIR/cache""#;

#[cfg(unix)]
#[test]
fn selecting_management_does_not_consent_to_archive_or_cleanup() {
    let f = Fixture::new();
    for script in [
        JOB,
        SCRATCH,
        r#"echo passed > "$DEVREAPER_RESULTS_DIR/ui-tests.txt""#,
    ] {
        let r = report(&f.job(&["--auto"], script));
        assert_eq!(r["finish_mode"], "retain");
        assert_eq!(r["auto_archive"], false);
        assert!(r["outcome"]["archive_dir"].is_null());
        assert!(r["outcome"]["quarantine_id"].is_null());
        assert!(path(&r["root"]).is_dir());
    }
    assert!(!f.data().join("archives").exists());
    assert!(!f.data().join("quarantine").exists());
    let conflict = f.job(
        &["--auto", "--archive", "--scratch-only"],
        "touch unexpected",
    );
    assert!(!conflict.status.success());
    assert!(!f.home().join("project/unexpected").exists());
}

#[cfg(unix)]
#[test]
fn preview_matches_each_agent_decision() {
    let f = Fixture::new();
    for (options, mode, archive, quarantine) in [
        (&[][..], "retain", false, false),
        (&["--archive"], "archive", true, true),
        (&["--scratch-only"], "scratch-only", false, true),
        (&["--archive", "--keep"], "archive", true, false),
        (&["--scratch-only", "--keep"], "retain", false, false),
    ] {
        let mut flags = vec!["--dry-run", "--auto"];
        flags.extend(options);
        let out = f.job(&flags, "touch unexpected");
        assert!(out.status.success(), "{out:?}");
        let plan: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(plan["finish_mode"], mode);
        assert_eq!(plan["auto_archive"], archive);
        assert_eq!(plan["requires_nonempty_result"], archive);
        assert_eq!(plan["quarantine_on_success"], quarantine);
    }
    assert!(!f.home().join("project/unexpected").exists());
    assert!(!f.data().exists());
}

#[cfg(unix)]
#[test]
fn scratch_is_reversible_without_an_experiment_archive() {
    let f = Fixture::new();
    let r = report(&f.job(&["--auto", "--scratch-only"], SCRATCH));
    let root = path(&r["root"]);
    assert!(!root.exists(), "{r:?}");
    assert_eq!(r["finish_mode"], "scratch-only");
    assert_eq!(r["auto_archive"], false);
    assert!(r["outcome"]["archive_dir"].is_null());
    assert!(!f.data().join("archives").exists());
    let id = r["outcome"]["quarantine_id"].as_str().unwrap();
    let restored = f.cli().args(["restore", "apply", id]).output().unwrap();
    assert!(restored.status.success(), "{restored:?}");
    assert_eq!(
        fs::read_to_string(root.join("tmp/cache")).unwrap(),
        "disposable\n"
    );
}

#[cfg(unix)]
#[test]
fn scratch_does_not_move_unexpected_results_changed_layout_or_busy_jobs() {
    let f = Fixture::new();
    for script in [
        JOB,
        r#"touch "$DEVREAPER_RESULTS_DIR/empty.csv""#,
        r#"touch "$TMPDIR/../extra""#,
        r#"mv "$TMPDIR" saved; mkdir "$TMPDIR""#,
        r#"mv "$DEVREAPER_RESULTS_DIR" kept; ln -s . "$DEVREAPER_RESULTS_DIR""#,
        r#"echo data > "$TMPDIR/cache"; exit 23"#,
        "sleep 2 </dev/null >/dev/null 2>&1 &",
    ] {
        let out = f.job(&["--auto", "--scratch-only"], script);
        let r = report(&out);
        assert!(path(&r["root"]).is_dir(), "{r:?}");
        assert!(r["outcome"]["quarantine_id"].is_null());
        assert!(r["outcome"]["archive_dir"].is_null());
        assert!(r["outcome"]["reason"].is_string());
    }
    assert!(!f.data().join("archives").exists());
    assert!(!f.data().join("quarantine").exists());
}

#[cfg(unix)]
#[test]
fn scratch_quarantine_rechecks_settings_at_completion() {
    for settings in ["[session]\\nauto_archive_tasks=false", "[broken", ""] {
        let f = Fixture::new();
        let script =
            format!("{SCRATCH}\nprintf '{settings}' > \"$HOME/.config/devreaper/config.toml\"");
        let r = report(&f.job(&["--auto", "--scratch-only"], &script));
        assert_eq!(r["finish_mode"], "retain");
        assert!(path(&r["root"]).join("tmp/cache").is_file());
        assert!(!f.data().join("archives").exists());
        assert!(!f.data().join("quarantine").exists());
    }
}

#[cfg(unix)]
#[test]
fn scratch_expiry_rechecks_receipt_and_payload() {
    let f = Fixture::new();
    let vault = f.data().join("quarantine");
    let mut paths = Vec::new();
    for i in 0..5 {
        let r = report(&f.job(&["--auto", "--scratch-only"], SCRATCH));
        let id = r["outcome"]["quarantine_id"].as_str().unwrap();
        let meta = vault.join("records").join(format!("{id}.json"));
        let mut record: Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
        let payload = path(&record["payload_path"]).to_owned();
        record["expires_at"] = "2000-01-01T00:00:00Z".into();
        match i {
            1 => fs::write(payload.join("results/late.csv"), "keep").unwrap(),
            2 => fs::write(payload.join("tmp/late"), "keep").unwrap(),
            3 => record["reason"] = "task:scratch:bad-receipt".into(),
            4 => {
                fs::rename(payload.join("tmp"), f.home().join("other")).unwrap();
                fs::create_dir(payload.join("tmp")).unwrap();
                fs::write(payload.join("tmp/cache"), "disposable\n").unwrap();
            }
            _ => {}
        }
        paths.push(payload);
        fs::write(meta, serde_json::to_vec(&record).unwrap()).unwrap();
    }
    let next = report(&f.job(&["--auto", "--scratch-only"], SCRATCH));
    assert!(!paths[0].exists());
    assert!(paths[1..].iter().all(|p| p.exists()));
    assert_eq!(next["outcome"]["freed_bytes"], 0);
    assert!(!f.data().join("archives").exists());
}

#[cfg(unix)]
#[test]
fn automatic_jobs_verify_results_and_respect_user_preferences() {
    let f = Fixture::new();
    let ok = report(&f.job(&["--auto", "--archive"], JOB));
    assert_eq!(ok["auto_archive"], true);
    assert_eq!(ok["task"]["automatic"], true);
    assert!(ok["outcome"]["quarantine_id"].is_string());
    let no_results = report(&f.job(
        &["--auto", "--archive"],
        r#"echo valuable > "$TMPDIR/draft"; touch "$DEVREAPER_RESULTS_DIR/empty.txt""#,
    ));
    assert!(path(&no_results["root"]).join("tmp/draft").is_file());
    assert!(no_results["outcome"]["quarantine_id"].is_null());
    assert!(no_results["outcome"]["archive_dir"].is_null());
    assert!(no_results["outcome"]["reason"].is_string());
    let nested = f
        .cli()
        .env("DEVREAPER_TASK_ID", "outer")
        .args([
            "task",
            "run",
            "--auto",
            "--",
            "/bin/sh",
            "-c",
            "touch unexpected",
        ])
        .output()
        .unwrap();
    assert!(!nested.status.success());
    for flag in ["--stop-on-limit", "--reuse-from=."] {
        let result = f.job(&["--auto", flag], "touch unexpected");
        assert!(!result.status.success());
    }
    for key in ["session.auto_manage_tasks", "session.enabled"] {
        let set = |value| {
            f.cli()
                .args(["config", "set", key, value])
                .output()
                .unwrap()
        };
        assert!(set("false").status.success());
        let advice = f.cli().args(["env", "advise", "--json"]).output().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&advice.stdout).unwrap()["managed_run"]["auto_manage"],
            false
        );
        assert!(!f.job(&["--auto"], "touch unexpected").status.success());
        assert!(f.job(&["--keep"], JOB).status.success());
        assert!(set("true").status.success());
    }
    assert!(!f.home().join("project/unexpected").exists());
}

#[cfg(unix)]
#[test]
fn archive_setting_leaves_managed_outputs_and_manual_archiving_available() {
    let f = Fixture::new();
    let set = |value| {
        f.cli()
            .args(["config", "set", "session.auto_archive_tasks", value])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(set("false"));
    assert!(!set("invalid"));
    let advice = f.cli().args(["env", "advise", "--json"]).output().unwrap();
    let advice: Value = serde_json::from_slice(&advice.stdout).unwrap();
    assert_eq!(advice["managed_run"]["auto_manage"], true);
    assert_eq!(advice["managed_run"]["auto_archive"], false);
    let preview = f.job(&["--auto", "--dry-run"], JOB);
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan["auto_archive"], false);
    assert_eq!(plan["quarantine_on_success"], false);
    for flags in [&["--auto", "--archive"][..], &[], &["--keep"]] {
        let output = f.job(flags, JOB);
        assert!(output.status.success(), "{output:?}");
        let r = report(&output);
        assert_eq!(r["auto_archive"], false);
        assert!(r["outcome"]["archive_dir"].is_null());
        assert!(r["outcome"]["quarantine_id"].is_null());
        assert_eq!(r["outcome"]["quarantined_bytes"], 0);
        assert_eq!(r["outcome"]["freed_bytes"], 0);
        let root = path(&r["root"]);
        assert!(root.join("tmp/intermediate").is_file());
        assert!(root.join("results/plots/score.csv").is_file());
    }
    let retained = report(&f.job(&["--auto", "--scratch-only"], SCRATCH));
    assert_eq!(retained["finish_mode"], "retain");
    assert!(path(&retained["root"]).join("tmp/cache").is_file());
    assert!(retained["outcome"]["quarantine_id"].is_null());
    let list = f.cli().args(["task", "list", "--json"]).output().unwrap();
    let dirs: Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(dirs["directories"].as_array().unwrap().len(), 4);
    assert!(!f.data().join("archives").exists());
    let first = dirs["directories"]
        .as_array()
        .unwrap()
        .iter()
        .map(path)
        .find(|d| d.join("tmp/intermediate").is_file())
        .unwrap();
    let manual = f
        .cli()
        .args(["archive", "create", "--name", "manual", "--json", "--from"])
        .arg(first.join("results"))
        .output()
        .unwrap();
    assert!(manual.status.success(), "{manual:?}");
    assert!(first.join("results/plots/score.csv").is_file());
    assert!(set("true"));
    let next = report(&f.job(&["--auto", "--archive"], JOB));
    assert!(next["outcome"]["archive_dir"].is_string());
    assert!(next["outcome"]["quarantine_id"].is_string());
    assert!(first.join("tmp/intermediate").is_file());
}

#[cfg(unix)]
#[test]
fn archive_requires_consent_at_launch_and_completion() {
    let f = Fixture::new();
    for new_value in ["false", "true"] {
        let script = format!(
            "{JOB}\nprintf '[session]\\nauto_archive_tasks={new_value}\\n' > \"$HOME/.config/devreaper/config.toml\""
        );
        let output = f.job(&["--auto", "--archive"], &script);
        assert!(output.status.success(), "{output:?}");
        let r = report(&output);
        assert_eq!(r["auto_archive"], false);
        assert!(path(&r["root"]).join("results/plots/score.csv").is_file());
        assert!(r["outcome"]["archive_dir"].is_null());
        assert!(r["outcome"]["quarantine_id"].is_null());
    }
}

#[cfg(unix)]
#[test]
fn archive_quarantine_restore_and_project_discovery() {
    let f = Fixture::new();
    let output = f.job(&["--name", "trial"], JOB);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"CHILD_OUTPUT\n");
    let r = report(&output);
    let root = path(&r["root"]);
    let outcome = &r["outcome"];
    let archive = path(&outcome["archive_dir"]);
    assert!(!root.exists());
    assert_eq!(
        fs::read_to_string(archive.join("artifacts/01-results/plots/score.csv")).unwrap(),
        "score,42\n"
    );
    assert_eq!(outcome["freed_bytes"], 0);
    assert!(outcome["quarantined_bytes"].as_u64().unwrap() > 0);
    let id = outcome["quarantine_id"].as_str().unwrap();
    let manifest = fs::read_to_string(archive.join("manifest.json")).unwrap();
    assert!(manifest.contains(id));
    assert!(!manifest.contains("CHILD_OUTPUT"));
    let advice = f.cli().args(["env", "advise", "--json"]).output().unwrap();
    let v: Value = serde_json::from_slice(&advice.stdout).unwrap();
    assert_eq!(
        v["managed_run"]["recent_archives"][0],
        archive.file_name().unwrap().to_str().unwrap()
    );
    let restored = f.cli().args(["restore", "apply", id]).output().unwrap();
    assert!(restored.status.success(), "{restored:?}");
    assert!(root.join("tmp/intermediate").is_file());
    assert!(root.join("results/plots/score.csv").is_file());
}

#[cfg(unix)]
#[test]
fn retention_only_expires_managed_verified_archives() {
    let f = Fixture::new();
    let vault = f.data().join("quarantine");
    let mut paths = vec![];
    for i in 0..4 {
        let r = report(&f.job(&[], JOB));
        let id = r["outcome"]["quarantine_id"].as_str().unwrap();
        let meta = vault.join("records").join(format!("{id}.json"));
        let mut record: Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
        record["expires_at"] = "2000-01-01T00:00:00Z".into();
        if i == 1 {
            record["reason"] = "manual".into();
        }
        if i == 2 {
            let copy =
                path(&r["outcome"]["archive_dir"]).join("artifacts/01-results/plots/score.csv");
            fs::write(copy, b"score,41\n").unwrap();
        }
        if i == 3 {
            // A different directory with identical outputs must not inherit the receipt.
            let payload = path(&record["payload_path"]);
            fs::rename(payload, f.home().join("moved")).unwrap();
            fs::create_dir_all(payload.join("results/plots")).unwrap();
            fs::write(payload.join("results/plots/score.csv"), b"score,42\n").unwrap();
        }
        paths.push(path(&record["payload_path"]).to_owned());
        fs::write(meta, serde_json::to_vec(&record).unwrap()).unwrap();
    }
    // The first expired task was collected by the second run.
    assert!(!paths[0].exists());
    let next = report(&f.job(&[], JOB));
    assert!(paths[1..].iter().all(|p| p.exists()));
    assert_eq!(next["outcome"]["freed_bytes"], 0);
}

#[cfg(unix)]
#[test]
fn retain_failures_incomplete_archives_and_active_workers() {
    let f = Fixture::new();
    for (script, code) in [
        ("echo failed > \"$TMPDIR/data\"; exit 23", 23),
        ("echo value > \"$DEVREAPER_RESULTS_DIR/file.unknown\"", 1),
        ("ln -s /etc/hosts \"$DEVREAPER_RESULTS_DIR/leak.txt\"", 1),
        (
            "dd if=/dev/zero of=\"$DEVREAPER_RESULTS_DIR/out.csv\" bs=1048576 count=6 2>/dev/null",
            1,
        ),
        ("sleep 2 </dev/null >/dev/null 2>&1 &", 0),
    ] {
        let output = f.job(&[], script);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let r = report(&output);
        assert!(path(&r["root"]).is_dir());
        assert!(r["outcome"]["quarantine_id"].is_null());
        assert!(r["outcome"]["reason"].is_string());
    }
    assert!(!f.data().join("quarantine/records").exists());
    let list = f.cli().args(["task", "list", "--json"]).output().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&list.stdout).unwrap()["directories"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[cfg(unix)]
#[test]
fn opt_in_stop_only_interrupts_the_managed_job() {
    let f = Fixture::new();
    let grow = "dd if=/dev/zero of=\"$TMPDIR/big\" bs=1048576 count=2 2>/dev/null";
    let out = f.job(
        &["--max-temp-mib", "1", "--stop-on-limit"],
        &format!("{grow}; sleep 6; echo unexpected"),
    );
    let r = report(&out);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(r["stopped"], true);
    assert!(out.stdout.is_empty());
    assert!(path(&r["root"]).join("tmp/big").is_file());
    let out = f.job(&["--max-temp-mib", "1"], grow);
    assert_eq!(report(&out)["budget_exceeded"], true);
    assert!(out.status.success());
}

#[cfg(unix)]
#[test]
fn python_reuse_and_worktree_mismatch_are_scoped() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let project = f.home().join("project");
    let python = project.join(".venv/bin/python");
    fs::create_dir_all(python.parent().unwrap()).unwrap();
    fs::write(project.join(".venv/pyvenv.cfg"), "version = 3.11.2\n").unwrap();
    fs::write(&python, "#!/bin/sh\nprintf '%s' \"$VIRTUAL_ENV\"").unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    let out = f
        .cli()
        .args(["task", "run", "--json", "--", "python3", "run.py"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::canonicalize(String::from_utf8(out.stdout).unwrap()).unwrap(),
        fs::canonicalize(project.join(".venv")).unwrap()
    );
    assert!(python.is_file());
    let other = f.home().join("other");
    let gitdir = project.join(".git/worktrees/other");
    fs::create_dir_all(&gitdir).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".git"), format!("gitdir: {}", gitdir.display())).unwrap();
    fs::write(
        gitdir.join("gitdir"),
        other.join(".git").to_string_lossy().as_bytes(),
    )
    .unwrap();
    fs::write(project.join("requirements.txt"), "abc==1").unwrap();
    let sibling = || {
        f.cli()
            .current_dir(&other)
            .args(["task", "run", "--reuse-from"])
            .arg(&project)
            .args(["--dry-run", "--", "python3", "run.py"])
            .output()
            .unwrap()
    };
    fs::write(other.join("requirements.txt"), "abc==2").unwrap();
    assert!(!sibling().status.success());
    fs::write(other.join("requirements.txt"), "abc==1").unwrap();
    let plan = sibling();
    assert!(plan.status.success(), "{plan:?}");
    assert!(String::from_utf8_lossy(&plan.stdout).contains(".venv"));

    for worktree in [&project, &other] {
        fs::write(worktree.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(worktree.join("Cargo.lock"), "version = 4\n").unwrap();
    }
    fs::create_dir(project.join("target")).unwrap();
    let cargo_plan = || {
        f.cli()
            .current_dir(&other)
            .args(["task", "run", "--reuse-from"])
            .arg(&project)
            .args(["--dry-run", "--", "cargo", "build"])
            .output()
            .unwrap()
    };
    let ok = cargo_plan();
    let plan: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(
        path(&plan["environment"]["cargo_target"]),
        fs::canonicalize(project.join("target")).unwrap()
    );
    fs::write(other.join("Cargo.lock"), "version = 3\n").unwrap();
    assert!(!cargo_plan().status.success());
}
