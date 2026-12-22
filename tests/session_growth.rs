use devreaper::config::Config;
use devreaper::scanner::size::measure_path;
use devreaper::session::{SessionStore, handle_hook_json};
use serde_json::json;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn event(store: &SessionStore, project: &Path, session: &str, tool: &str, stage: &str, cmd: &str) {
    let input = json!({
        "hookEventName": stage, "conversationId": session,
        "workspacePaths": [project], "cwd": project,
        "toolCall": { "id": tool, "name": "run_command", "args": {"CommandLine":cmd} }
    });
    handle_hook_json(&input.to_string(), &Config::default(), store);
}

#[test]
fn existing_nested_build_measures_only_growth_without_replaying_the_same_post() {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let path = dir.path().join("target");
    fs::write(dir.path().join("Cargo.toml"), "").unwrap();
    fs::create_dir_all(path.join("debug")).unwrap();
    let file = path.join("debug/out");
    fs::write(&file, vec![1; 1024 * 128]).unwrap();
    let initial = measure_path(&path).bytes;
    let call = |id, stage| event(&store, dir.path(), "a", id, stage, "cargo build");
    call("first", "PreToolUse");
    fs::write(&file, vec![2; 1024 * 256]).unwrap();
    let changed = measure_path(&path).bytes;
    call("first", "PostToolUse");
    call("first", "PostToolUse");
    call("second", "PreToolUse");
    call("second", "PostToolUse");
    call("third", "PreToolUse");
    fs::write(&file, b"").unwrap();
    call("third", "PostToolUse");
    let ledger = store.load("a").unwrap();
    assert_eq!(ledger.growth.len(), 1);
    let g = &ledger.growth[0];
    assert_eq!(g.project, dir.path());
    assert_eq!(g.samples, 3);
    assert_eq!(g.added_bytes, changed - initial);
    assert!(g.added_bytes > 0);
}

#[test]
fn two_agents_with_overlapping_calls_neither_claim_the_shared_output() {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let path = dir.path().join("target");
    fs::write(dir.path().join("Cargo.toml"), "").unwrap();
    let call = |stage| event(&store, dir.path(), "a", "first", stage, "cargo build");
    let other = |stage| {
        let input = json!({"hook_event_name":stage, "cwd":dir.path(),
            "session_id":"b", "tool_name":"Bash", "tool_use_id":"second",
            "tool_input":{"command":"cargo test"}});
        handle_hook_json(&input.to_string(), &Config::default(), &store);
    };
    call("PreToolUse");
    other("PreToolUse");
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("output"), vec![1; 1024 * 128]).unwrap();
    other("PostToolUse");
    call("PostToolUse");
    for name in ["a", "b"] {
        let g = &store.load(name).unwrap().growth[0];
        assert_eq!((g.added_bytes, g.samples, g.skipped), (0, 0, 1));
    }
}

#[test]
fn explicit_new_output_has_zero_baseline_but_post_only_and_inferred_files_do_not() {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let path = dir.path().join("node_modules");
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    event(
        &store,
        dir.path(),
        "a",
        "first",
        "PreToolUse",
        "npm install",
    );
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("output"), vec![1; 1024 * 128]).unwrap();
    event(
        &store,
        dir.path(),
        "a",
        "first",
        "PostToolUse",
        "npm install",
    );
    let ledger = store.load("a").unwrap();
    assert_eq!(ledger.growth.len(), 1);
    assert_eq!(ledger.growth[0].added_bytes, measure_path(&path).bytes);
    event(
        &store,
        dir.path(),
        "b",
        "missing",
        "PostToolUse",
        "npm install",
    );
    assert!(store.load("b").unwrap().growth.is_empty());
}

#[test]
#[cfg(unix)]
fn redirected_temp_output_is_measured_not_other_temp_changes() {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let output = tempfile::Builder::new()
        .prefix("dr-growth-")
        .tempfile_in("/tmp")
        .unwrap();
    let cmd = format!("echo foo > {}", output.path().display());
    event(&store, dir.path(), "a", "first", "PreToolUse", &cmd);
    let _unrelated = TempDir::new_in("/tmp").unwrap();
    fs::write(output.path(), vec![1; 1024 * 128]).unwrap();
    event(&store, dir.path(), "a", "first", "PostToolUse", &cmd);
    let ledger = store.load("a").unwrap();
    assert_eq!(ledger.growth.len(), 1);
    assert_eq!(
        ledger.growth[0].added_bytes,
        measure_path(output.path()).bytes
    );
}

#[test]
#[cfg(unix)]
fn same_id_different_agents_and_external_hard_links_are_not_double_charged() {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let path = dir.path().join("node_modules");
    fs::write(dir.path().join("package.json"), "{}").unwrap();
    let source = dir.path().join("package");
    fs::write(&source, vec![1; 1024 * 64]).unwrap();
    event(
        &store,
        dir.path(),
        "same",
        "task",
        "PreToolUse",
        "npm install",
    );
    fs::create_dir_all(&path).unwrap();
    fs::hard_link(&source, path.join("dep")).unwrap();
    event(
        &store,
        dir.path(),
        "same",
        "task",
        "PostToolUse",
        "npm install",
    );
    assert_eq!(store.load("same").unwrap().growth[0].added_bytes, 0);
    let input = json!({"hook_event_name":"SessionStart","cwd":dir.path(),"session_id":"same"});
    handle_hook_json(&input.to_string(), &Config::default(), &store);
    let ledgers = store.list_all();
    assert_eq!(ledgers.len(), 2);
    assert_ne!(ledgers[0].agent, ledgers[1].agent);
}

#[test]
fn nested_changes_refresh_live_totals_and_legacy_ledgers_remain_readable() {
    use devreaper::cleaner::QuarantineStore;
    use devreaper::mcp::McpServer;
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().join("sessions"));
    let path = dir.path().join("target");
    fs::write(dir.path().join("Cargo.toml"), "").unwrap();
    fs::create_dir_all(path.join("debug")).unwrap();
    let file = path.join("debug/out");
    fs::write(&file, vec![1; 1024 * 64]).unwrap();
    let mut server = McpServer::new(
        store.clone(),
        QuarantineStore::new(dir.path().join("vault")),
    );
    let call = |stage| {
        event(
            &store,
            dir.path(),
            "task",
            "go",
            stage,
            "python generate.py --out=target/debug/out",
        )
    };
    call("PostToolUse");
    let before = server.call_tool("get_live_state", &json!({}));
    let old = &before["structuredContent"]["sessions"][0];
    assert_eq!(old["growth"], json!([]));
    let size = old["live_env_bytes"].as_u64().unwrap();
    call("PreToolUse");
    fs::write(&file, vec![1; 1024 * 128]).unwrap();
    call("PostToolUse");
    let after = server.call_tool("get_live_state", &json!({}));
    let new = &after["structuredContent"]["sessions"][0];
    assert_eq!(new["live_env_bytes"], measure_path(&path).bytes);
    assert_eq!(
        new["growth"][0]["added_bytes"],
        measure_path(&path).bytes - size
    );
    assert!(new["live_env_bytes"].as_u64().unwrap() > size);
}
