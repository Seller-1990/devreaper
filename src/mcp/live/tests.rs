use super::*;
use crate::domain::EnvKind;

#[test]
fn lightweight_live_state_counts_sessions_and_details_remain_available() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let env = dir.path().join(".venv");
    fs::create_dir(&env).unwrap();
    fs::write(env.join("payload"), vec![1; 16384]).unwrap();
    for id in ["first", "second"] {
        let now = Utc::now();
        let mut ledger = SessionLedger::new(id, vec![dir.path().to_owned()], None, now);
        ledger.upsert_env(
            env.clone(),
            ".venv".to_string(),
            EnvKind::PythonVenv,
            None,
            EnvSource::PreExisting,
            now,
        );
        store.save(&ledger).unwrap();
    }
    let mut server = McpServer::new(store, QuarantineStore::new(dir.path().join("vault")));
    let lite = server.call_tool("get_live_state", &json!({ "include_sessions": false }));
    assert_eq!(lite["structuredContent"]["session_count"], 2);
    assert_eq!(lite["structuredContent"]["usage_session_count"], 0);
    assert_eq!(lite["structuredContent"]["usage_project_count"], 0);
    assert_eq!(lite["structuredContent"]["sessions"], json!([]));
    let full = server.call_tool("get_live_state", &json!({}));
    assert_eq!(full["structuredContent"]["usage_session_count"], 0);
    assert_eq!(full["structuredContent"]["usage_project_count"], 0);
    let sessions = full["structuredContent"]["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    for session in sessions {
        assert_eq!(session["live_env_count"], 1);
        assert!(session["live_env_bytes"].as_u64().unwrap() > 0);
    }
}

#[test]
fn project_roots_prefer_the_nearest_checkout_and_respect_workspace_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let repo = home.join("work/app");
    let frontend = repo.join("frontend");
    let nested = frontend.join("library");
    fs::create_dir_all(home.join(".git")).unwrap();
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(nested.join("src")).unwrap();
    fs::write(frontend.join("package.json"), "{}").unwrap();
    fs::write(nested.join(".git"), "gitdir: ../../.git/modules/library").unwrap();
    assert_eq!(session_project_root(&frontend, home), repo);
    assert_eq!(session_project_root(&nested.join("src"), home), nested);
    assert_eq!(
        session_project_root(&repo.join("deleted/backend"), home),
        repo
    );

    let standalone = home.join("work/standalone");
    fs::create_dir_all(standalone.join("src")).unwrap();
    fs::write(standalone.join("pyproject.toml"), "").unwrap();
    assert_eq!(
        session_project_root(&standalone.join("src"), home),
        standalone
    );
    let other = home.join("work/unrelated");
    assert_eq!(session_project_root(&other, home), other);
    let packages = home.join("packages");
    fs::create_dir_all(packages.join("web")).unwrap();
    fs::write(packages.join("pnpm-workspace.yaml"), "").unwrap();
    fs::write(packages.join("web/package.json"), "{}").unwrap();
    assert_eq!(session_project_root(&packages.join("web"), home), packages);
}

#[test]
fn resource_reporting_is_opt_in_and_summary_does_not_list_processes() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = McpServer::new(
        SessionStore::new(dir.path().join("sessions")),
        QuarantineStore::new(dir.path().join("vault")),
    );
    let default = server.call_tool("get_live_state", &json!({}));
    assert!(default["structuredContent"].get("resources").is_none());
    let live = server.call_tool(
        "get_live_state",
        &json!({
            "include_resources": true, "include_sessions": false,
        }),
    );
    let report = &live["structuredContent"]["resources"];
    assert!(live["structuredContent"].get("last_session_at").is_none());
    assert!(report["memory_total_bytes"].as_u64().is_some_and(|v| v > 0));
    assert_eq!(report["projects"], json!({}));
    assert_eq!(report["last_session_at"], json!({}));
    assert!(report["cpu_percent"].is_null());
    assert!(report["cpu_power_watts"].is_null());
}

#[test]
fn last_session_activity_keeps_separate_clocks_and_does_not_add_empty_projects() {
    use crate::session::growth::Growth;
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let app = dir.path().join("app");
    let lib = dir.path().join("lib");
    let now = Utc::now();
    let earlier = now - chrono::Duration::hours(2);
    let mut multi = SessionLedger::new(
        "multi",
        vec![app.clone(), lib.clone()],
        Some(app.clone()),
        now,
    );
    for project in [&lib, &app] {
        multi.growth.push(Growth {
            project: project.clone(),
            path: project.join("target"),
            added_bytes: 1,
            samples: 1,
            skipped: 0,
            finished_at: earlier,
        });
    }
    store.save(&multi).unwrap();
    // A new activity with no new disk use should update an existing project's
    // timestamp without changing the count of projects or space-using sessions.
    let latest = now + chrono::Duration::minutes(1);
    store
        .save(&SessionLedger::new(
            "again",
            vec![],
            Some(app.join("web")),
            latest,
        ))
        .unwrap();
    store
        .save(&SessionLedger::new(
            "empty",
            vec![],
            Some(dir.path().join("empty")),
            now,
        ))
        .unwrap();
    let mut server = McpServer::new(store, QuarantineStore::new(dir.path().join("vault")));
    let full = server.call_tool("get_live_state", &json!({"include_resources": true}));
    let live = &full["structuredContent"];
    assert_eq!(live["usage_project_count"], 2);
    assert_eq!(live["usage_session_count"], 1);
    let times = &live["resources"]["last_session_at"];
    assert_eq!(times.as_object().unwrap().len(), 2);
    assert_eq!(times[app.to_str().unwrap()], json!(latest));
    assert_eq!(times[lib.to_str().unwrap()], json!(earlier));
    let light = server.call_tool("get_live_state", &json!({"include_sessions": true}));
    assert!(light["structuredContent"].get("resources").is_none());
    assert_eq!(&light["structuredContent"]["last_session_at"], times);
}

#[test]
fn exact_temporary_file_activity_survives_a_change_of_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let project = dir.path().join("scratch");
    let other = dir.path().join("other");
    fs::create_dir(&project).unwrap();
    let output = project.join("report.tmp");
    fs::write(&output, [1; 4096]).unwrap();
    let start = Utc::now() - chrono::Duration::minutes(10);
    let mut session = SessionLedger::new(
        "temp-only",
        vec![project.clone(), other.clone()],
        Some(project.clone()),
        start,
    );
    session.upsert_temp(
        output,
        "report.tmp".into(),
        Some(4096),
        AttributionConfidence::Exact,
        "Bash",
        start,
    );
    session.upsert_temp(
        project.join("unrelated.tmp"),
        "unrelated.tmp".into(),
        None,
        AttributionConfidence::Inferred,
        "Bash",
        Utc::now(),
    );
    session.update_context(&[], Some(&other), Utc::now());
    store.save(&session).unwrap();
    let mut server = McpServer::new(store, QuarantineStore::new(dir.path().join("vault")));
    let full = server.call_tool("get_live_state", &json!({"include_resources": true}));
    let times = &full["structuredContent"]["resources"]["last_session_at"];
    assert_eq!(times.as_object().unwrap().len(), 1);
    assert_eq!(times[project.to_str().unwrap()], json!(start));
}

#[test]
fn live_sessions_map_cwd_and_growth_projects_without_rewriting_the_ledger() {
    use crate::session::growth::Growth;
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let root = dir.path().join("repo");
    let web = root.join("frontend");
    let api = root.join("backend");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(&web).unwrap();
    let now = Utc::now();
    let mut ledger = SessionLedger::new("multi", vec![], Some(web.clone()), now);
    ledger.growth.push(Growth {
        project: api.clone(),
        path: api.join("build"),
        added_bytes: 41,
        samples: 1,
        skipped: 0,
        finished_at: now,
    });
    store.save(&ledger).unwrap();
    let path = store.session_path("multi");
    let original = fs::read(&path).unwrap();
    let mut server = McpServer::new(store, QuarantineStore::new(dir.path().join("vault")));
    let full = server.call_tool("get_live_state", &json!({}));
    let session = &full["structuredContent"]["sessions"][0];
    assert_eq!(full["structuredContent"]["usage_project_count"], 1);
    assert_eq!(session["workspace_paths"], json!([web]));
    assert_eq!(session["growth"][0]["project"], json!(api));
    assert_eq!(session["project_roots"][web.to_str().unwrap()], json!(root));
    assert_eq!(session["project_roots"][api.to_str().unwrap()], json!(root));
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn project_count_merges_subdirectories_and_keeps_active_nested_checkouts() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let app = dir.path().join("app");
    let web = app.join("web");
    let api = app.join("api");
    let nested = web.join("library");
    let unused = dir.path().join("unused");
    for repo in [&app, &nested, &unused] {
        fs::create_dir_all(repo.join(".git")).unwrap();
    }
    let now = Utc::now();
    let mut ledger = SessionLedger::new(
        "multi",
        vec![web.clone(), api.clone(), nested.clone(), unused],
        None,
        now,
    );
    for workspace in [web, api, nested] {
        let target = workspace.join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("payload"), vec![1; 16384]).unwrap();
        ledger.upsert_env(
            target,
            "target".into(),
            EnvKind::RustTarget,
            None,
            EnvSource::ActiveInCmd,
            now,
        );
    }
    store.save(&ledger).unwrap();
    let mut server = McpServer::new(store, QuarantineStore::new(dir.path().join("vault")));
    for details in [false, true] {
        let result = server.call_tool("get_live_state", &json!({ "include_sessions": details }));
        let live = &result["structuredContent"];
        assert_eq!(live["usage_session_count"], 1);
        assert_eq!(live["usage_project_count"], 2);
    }
}

#[test]
fn usage_counts_match_with_and_without_session_details() {
    use crate::session::growth::Growth;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = SessionStore::new(root.join("sessions"));
    let project = root.join("project");
    let target = project.join("target");
    let payload = target.join("nested/payload");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(&payload, vec![1; 16384]).unwrap();
    let now = Utc::now();
    for id in ["first", "second"] {
        let mut s = SessionLedger::new(id, vec![project.clone()], None, now);
        s.upsert_env(
            target.clone(),
            "target".into(),
            EnvKind::RustTarget,
            None,
            EnvSource::ActiveInCmd,
            now,
        );
        store.save(&s).unwrap();
    }
    for (id, added_bytes) in [("cleared", 20), ("no-change", 0)] {
        let mut s = SessionLedger::new(id, vec![project.clone()], None, now);
        s.growth.push(Growth {
            project: project.clone(),
            path: root.join("gone"),
            added_bytes,
            samples: 1,
            skipped: 0,
            finished_at: now,
        });
        store.save(&s).unwrap();
    }
    let outside = root.join("outside");
    fs::write(&outside, vec![2; 16384]).unwrap();
    for (id, roots, confidence) in [
        (
            "direct",
            vec![project.clone()],
            AttributionConfidence::Exact,
        ),
        (
            "unassigned",
            vec![project.clone(), root.join("other")],
            AttributionConfidence::Exact,
        ),
        (
            "inferred",
            vec![project.clone()],
            AttributionConfidence::Inferred,
        ),
    ] {
        let mut s = SessionLedger::new(id, roots, None, now);
        s.upsert_temp(
            outside.clone(),
            "outside".into(),
            None,
            confidence,
            "shell",
            now,
        );
        store.save(&s).unwrap();
    }
    let mut server = McpServer::new(store, QuarantineStore::new(root.join("vault")));
    let mut check_count = |expected: usize| {
        for details in [false, true] {
            let result = server.call_tool(
                "get_live_state",
                &json!({ "include_sessions": details, "refresh_session_sizes": true }),
            );
            let live = &result["structuredContent"];
            assert_eq!(live["session_count"], 7);
            assert_eq!(live["usage_session_count"], expected);
            assert_eq!(live["usage_project_count"], 1);
            assert_eq!(
                live["sessions"].as_array().unwrap().len(),
                if details { 7 } else { 0 }
            );
        }
    };
    check_count(4);
    fs::write(payload, []).unwrap();
    check_count(2);
}
