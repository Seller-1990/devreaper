use devreaper::agent_setup::{SetupComponents, run_agent_setup};
use devreaper::session::{AttributionConfidence, SessionStore, ledger::SessionAgent};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

fn client(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devreaper"));
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("GROK_HOME")
        .env_remove("MUSE_SESSION_ID");
    for key in ["TMPDIR", "TEMP", "TMP"] {
        cmd.env(key, home.join("tmp"));
    }
    cmd
}

fn hook(home: &Path, format: &str, event: &Value) -> Value {
    let mut proc = client(home)
        .args(["hook", "--format", format])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(proc.stdin.take().unwrap(), "{event}").unwrap();
    let out = proc.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn project(temp: &TempDir) -> (PathBuf, PathBuf, SessionStore) {
    let home = devreaper::platform::normalize_for_match(&temp.path().canonicalize().unwrap());
    let cwd = home.join("repo");
    for dir in [&cwd, &home.join("tmp")] {
        fs::create_dir_all(dir).unwrap();
    }
    let store = SessionStore::new(home.join(".local/share/devreaper/sessions"));
    (home, cwd, store)
}

#[test]
fn planning_guidance_reaches_empty_workspaces_and_respects_opt_out() {
    let temp = TempDir::new().unwrap();
    let (home, cwd, store) = project(&temp);
    let receive = || {
        let start = |format: &str| {
            let event = match format {
                "cursor" => {
                    json!({"hook_event_name":"sessionStart","conversation_id":format,"workspace_roots":[cwd]})
                }
                "antigravity" => {
                    json!({"hookEventName":"SessionStart","conversationId":format,"workspacePaths":[cwd],"cwd":cwd})
                }
                _ => json!({"hook_event_name":"SessionStart","session_id":format,"cwd":cwd}),
            };
            hook(&home, format, &event)
        };
        let mut mcp = client(&home)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}});
        writeln!(mcp.stdin.take().unwrap(), "{init}").unwrap();
        let output = mcp.wait_with_output().unwrap();
        assert!(output.status.success());
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        [
            response["result"]["instructions"].clone(),
            start("codex")["hookSpecificOutput"]["additionalContext"].clone(),
            start("claude")["hookSpecificOutput"]["additionalContext"].clone(),
            start("cursor")["additional_context"].clone(),
            start("antigravity")["injectSteps"][0]["systemMessage"]["systemMessage"].clone(),
            start("pi")["additionalContext"].clone(),
        ]
    };
    for msg in receive() {
        let text = msg.as_str().unwrap();
        assert!(text.contains("task run --auto") && text.contains("DEVREAPER_RESULTS_DIR"));
        assert!(text.contains("--auto --archive") && text.contains("--auto --scratch-only"));
        assert!(text.contains("managed_run.auto_archive"));
        assert!(!text.contains(cwd.to_str().unwrap()));
    }
    let config = home.join(".config/devreaper");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[session]\nauto_manage_tasks=false\n",
    )
    .unwrap();
    for msg in receive() {
        assert!(!msg.as_str().unwrap_or_default().contains("task run --auto"));
    }
    assert_eq!(store.list_all().len(), 5);
}

#[test]
fn pi_roam_publishes_a_complete_plugin_and_preserves_foreign_files() {
    let temp = TempDir::new().unwrap();
    let (home, _, _) = project(&temp);
    let root = home.join(".config/pi");
    fs::create_dir_all(root.join("server/default")).unwrap();
    let dir = root.join("plugins/devreaper");
    let run = |dry, remove| {
        client(&home)
            .args(["setup", "--target", "pi", "--json"])
            .args(if dry { vec!["--dry-run"] } else { vec![] })
            .args(if remove { vec!["--uninstall"] } else { vec![] })
            .output()
            .unwrap()
    };
    assert!(run(true, false).status.success());
    assert!(!dir.exists());
    assert!(run(false, false).status.success());
    assert!(root.join("skills/devreaper/SKILL.md").is_file());
    assert_eq!(read(&dir.join("plugin.json"))["name"], "devreaper.tracking");
    let worker = fs::read_to_string(dir.join("worker.ts")).unwrap();
    assert!(worker.contains("section(\"devreaper\""));
    assert!(worker.contains("additionalContext"));
    let report: Value = serde_json::from_slice(&run(false, false).stdout).unwrap();
    assert!(report["changes"].as_array().unwrap().iter().all(|c| c["status"] == "unchanged"));
    assert!(run(false, true).status.success());
    assert!(!dir.join("worker.ts").exists() && !dir.join("plugin.json").exists());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"), "foreign").unwrap();
    for remove in [false, true] {
        let out = run(false, remove);
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(report["changes"].as_array().unwrap().iter().any(|c| c["status"] == "error"));
        assert_eq!(fs::read_to_string(dir.join("plugin.json")).unwrap(), "foreign");
        assert!(!dir.join("worker.ts").exists());
    }
}

#[test]
fn command_growth_is_measured_once_per_harness_and_never_stores_tool_text() {
    let temp = TempDir::new().unwrap();
    let (home, cwd, store) = project(&temp);
    let cases = [
        ("grok", SessionAgent::Grok),
        ("muse", SessionAgent::Muse),
        ("cursor", SessionAgent::Cursor),
        ("opencode", SessionAgent::Opencode),
        ("pi", SessionAgent::Pi),
        ("dsh", SessionAgent::Dsh),
    ];
    for (agent, origin) in cases {
        let id = format!("{agent}-demo");
        let file = home.join("tmp").join(format!("{agent}.log"));
        let cmd = format!("echo PRIVATE_COMMAND > '{}'", file.display());
        let (start, mut event) = match agent {
            "grok" => (
                json!({"hookEventName":"session_start","sessionId":id,"workspaceRoot":cwd,"cwd":cwd}),
                json!({"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","sessionId":id,
                "workspaceRoot":cwd,"cwd":cwd,"toolName":"run_terminal_command","toolUseId":"call-1",
                "toolInput":{"command":cmd},"toolInputTruncated":false}),
            ),
            "muse" | "opencode" | "pi" | "dsh" => (
                json!({"hook_event_name":"SessionStart","session_id":id,"cwd":cwd,"transcript_path":null}),
                json!({"hook_event_name":"PreToolUse","session_id":id,"cwd":cwd,"tool_name":"bash",
                "turn_id":"t","tool_use_id":"call-1","tool_input":{"command":cmd}}),
            ),
            _ => (
                json!({"hook_event_name":"sessionStart","conversation_id":"","session_id":id,"workspace_roots":[cwd]}),
                json!({"hook_event_name":"beforeShellExecution","conversation_id":id,"generation_id":"g1",
                "workspace_roots":[cwd],"command":cmd}),
            ),
        };
        if agent == "grok" {
            // Grok imports both of these files in addition to its native hooks.
            for foreign in ["cursor", "claude"] {
                assert_eq!(hook(&home, foreign, &start), json!({}));
                assert_eq!(hook(&home, foreign, &event), json!({}));
            }
            assert!(store.list_all().is_empty());
        }
        hook(&home, if agent == "grok" { "auto" } else { agent }, &start);
        let s = store.load(&id).unwrap();
        assert_eq!(s.agent, Some(origin));
        assert_eq!(s.workspace_paths, vec![cwd.clone()]);
        hook(&home, agent, &event);
        let before = store.load(&id).unwrap();
        assert_eq!(before.pending_snapshots.len(), 1);
        fs::write(&file, vec![7; 65536]).unwrap();
        if agent == "grok" {
            event["hookEventName"] = json!("post_tool_use");
        }
        event["hook_event_name"] = json!(if agent == "cursor" {
            "afterShellExecution"
        } else {
            "PostToolUse"
        });
        event["tool_response"] = json!({"output":"PRIVATE_OUTPUT"});
        hook(&home, agent, &event);
        let s = store.load(&id).unwrap();
        assert_eq!(s.agent, Some(origin));
        assert!(s.pending_snapshots.is_empty());
        let t = s.temps.iter().find(|t| t.path == file).unwrap();
        assert_eq!(t.confidence, AttributionConfidence::Exact);
        let g = s.growth.iter().find(|g| g.path == file).unwrap();
        assert_eq!(g.project, cwd);
        assert_eq!((g.samples, g.skipped), (1, 0));
        assert!(g.added_bytes > 0);
        assert_eq!(g.added_bytes, t.size_bytes);
        assert!(
            !fs::read_to_string(store.session_path(&id))
                .unwrap()
                .contains("PRIVATE_")
        );
    }
    assert_eq!(store.list_all().len(), cases.len());
}

#[test]
fn native_file_edits_measure_only_the_named_target_and_drop_failed_calls() {
    let temp = TempDir::new().unwrap();
    let (home, cwd, store) = project(&temp);
    for agent in ["muse", "grok", "opencode", "pi", "dsh"] {
        let file = home.join("tmp").join(format!("{agent}.csv"));
        let untouched = home.join("tmp/private.txt");
        let mut e = if agent == "grok" {
            json!({"sessionId":agent,"workspaceRoot":cwd,"hookEventName":"pre_tool_use","toolName":"search_replace",
              "toolUseId":"id","toolInput":{"target_file":file,"new_string":untouched}})
        } else {
            json!({"session_id":agent,"cwd":cwd,"hook_event_name":"PreToolUse","tool_name":"write_file",
              "tool_use_id":"id","tool_input":{"path":file,"content":untouched}})
        };
        hook(&home, agent, &e);
        assert_eq!(store.load(agent).unwrap().pending_snapshots.len(), 1);
        let mut failed = e.clone();
        failed["hook_event_name"] = json!("PostToolUseFailure");
        hook(&home, agent, &failed);
        assert!(store.load(agent).unwrap().pending_snapshots.is_empty());
        hook(&home, agent, &e);
        fs::write(&file, vec![0; 32768]).unwrap();
        fs::write(&untouched, "other").unwrap();
        if agent == "grok" {
            e["hookEventName"] = json!("post_tool_use");
        } else {
            e["hook_event_name"] = json!("PostToolUse");
        }
        hook(&home, agent, &e);
        let s = store.load(agent).unwrap();
        assert_eq!(s.temps.len(), 1);
        assert_eq!(s.temps[0].path, file);
        assert_eq!(s.growth.len(), 1);
        assert!(s.growth[0].added_bytes > 0);
        assert!(
            !fs::read_to_string(store.session_path(agent))
                .unwrap()
                .contains("private.txt")
        );
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn setup_preserves_neighboring_tools_and_hooks_on_update_and_removal() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let bin = "/Applications/My Tools/devreaper";
    let cursor = home.join(".cursor/hooks.json");
    let muse = home.join(".config/muse/settings.json");
    let grok = home.join(".grok/config.toml");
    let ghook = home.join(".grok/hooks/devreaper.json");
    for path in [&cursor, &muse, &grok, &ghook] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    let original = "# keep\n[mcp_servers.other]\ncommand = 'other'\nargs = [\n  'mcp',\n]\n";
    fs::write(&grok, original).unwrap();
    let custom = json!({"command":"echo devreaper hook --format cursor"});
    fs::write(
        &cursor,
        json!({"version":1,"hooks":{"sessionStart":[custom],"other":[]}}).to_string(),
    )
    .unwrap();
    let foreign = json!({"type":"command","command":"keep"});
    let other = json!({"schema_version":1,"color":"blue","mcpServers":{"other":{"command":"existing"}},
        "hooks":{"PreToolUse":[{"matcher":"expect","hooks":[foreign]}]}});
    fs::write(&muse, other.to_string()).unwrap();
    let setup =
        |dry, remove| run_agent_setup(home, bin, "all", SetupComponents::ALL, dry, remove).unwrap();
    let preview = setup(true, false);
    for name in ["cursor", "grok", "muse"] {
        assert_eq!(
            preview
                .changes
                .iter()
                .filter(|c| c.agent == name && c.status == "would_update")
                .count(),
            3
        );
    }
    assert!(!ghook.exists());
    assert_eq!(fs::read_to_string(&grok).unwrap(), original);
    assert_eq!(read(&muse), other);
    let report = setup(false, false);
    assert!(!report.has_errors(), "{report:?}");
    assert_eq!(setup(false, false).changed_count(), 0);
    let t = fs::read_to_string(&grok).unwrap();
    assert!(t.starts_with(original));
    assert!(t.contains("[mcp_servers.devreaper]"));
    let doc: toml::Value = toml::from_str(&t).unwrap();
    assert_eq!(
        doc["mcp_servers"]["devreaper"]["command"].as_str(),
        Some(bin)
    );
    let m = read(&muse);
    assert_eq!(m["mcpServers"]["devreaper"]["type"], "stdio");
    assert_eq!(m["mcpServers"]["devreaper"]["args"], json!(["mcp"]));
    assert_eq!(
        read(&muse.with_file_name("settings.json.devreaper.bak")),
        other
    );
    for (agent, path) in [("muse", &muse), ("grok", &ghook)] {
        let cfg = read(path);
        for name in [
            "SessionStart",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
        ] {
            let group = cfg["hooks"][name].as_array().unwrap().last().unwrap();
            assert_eq!(
                group["hooks"][0]["command"],
                format!("\"{bin}\" hook --format {agent}")
            );
        }
    }
    for dir in [".grok", ".config/muse", ".cursor"] {
        assert!(home.join(dir).join("skills/devreaper/SKILL.md").is_file());
    }
    let c = read(&cursor);
    for name in [
        "sessionStart",
        "beforeShellExecution",
        "afterShellExecution",
        "afterFileEdit",
    ] {
        assert_eq!(
            c["hooks"][name].as_array().unwrap().last().unwrap()["command"],
            format!("\"{bin}\" hook --format cursor")
        );
    }
    assert!(setup(true, true).changed_count() >= 9);
    assert_eq!(read(&muse), m);
    assert!(!setup(false, true).has_errors());
    assert_eq!(setup(false, true).changed_count(), 0);
    assert_eq!(read(&cursor)["hooks"]["sessionStart"], json!([custom]));
    let m = read(&muse);
    assert_eq!(m["hooks"]["PreToolUse"], other["hooks"]["PreToolUse"]);
    assert_eq!(m["mcpServers"], other["mcpServers"]);
    assert_eq!(m["color"], "blue");
    assert_eq!(fs::read_to_string(grok).unwrap().trim(), original.trim());
    assert!(!read(&ghook).to_string().contains("hook --format"));
}

#[test]
fn respects_client_config_roots_and_skips_absent_clients() {
    let temp = TempDir::new().unwrap();
    let (home, _, _) = project(&temp);
    let grok = home.join("tools/grok-build");
    let xdg = home.join("cfg");
    let muse = xdg.join("muse");
    let setup = |target: &str| {
        let out = client(&home)
            .env("GROK_HOME", &grok)
            .env("XDG_CONFIG_HOME", &xdg)
            .args(["setup", "--target", target, "--json"])
            .output()
            .unwrap();
        assert!(out.status.success());
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    setup("all");
    assert!(!muse.exists() && !grok.exists());
    fs::create_dir_all(&muse).unwrap();
    fs::create_dir_all(&grok).unwrap();
    fs::write(
        muse.join("settings.json"),
        r#"{"schema_version":1,"mcp_servers":{"local":{"command":"existing"}}}"#,
    )
    .unwrap();
    let report = setup("all");
    for target in ["grok", "muse"] {
        assert_eq!(
            report["changes"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["agent"] == target && item["status"] == "updated")
                .count(),
            3
        );
    }
    assert!(grok.join("hooks/devreaper.json").is_file());
    assert!(grok.join("config.toml").is_file());
    assert!(grok.join("skills/devreaper/SKILL.md").is_file());
    let settings = read(&muse.join("settings.json"));
    assert!(settings.get("mcpServers").is_none());
    assert_eq!(settings["mcp_servers"]["local"]["command"], "existing");
    assert_eq!(settings["mcp_servers"]["devreaper"]["args"], json!(["mcp"]));
    for name in ["grok-build", "muse-code"] {
        assert!(
            setup(name)["changes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["status"] == "unchanged")
        );
    }
    assert!(!home.join(".grok").exists() && !home.join(".config/muse").exists());
}

#[test]
fn invalid_client_config_is_not_replaced_and_hooks_do_not_guess_a_missing_session() {
    let temp = TempDir::new().unwrap();
    let (home, cwd, store) = project(&temp);
    for (agent, rel, bad) in [
        ("grok", ".grok/config.toml", "[invalid"),
        ("muse", ".config/muse/settings.json", "not JSON"),
        (
            "cursor",
            ".cursor/hooks.json",
            r#"{"hooks":{"sessionStart":"keep"}}"#,
        ),
    ] {
        let path = home.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bad).unwrap();
        let report = run_agent_setup(
            &home,
            "devreaper",
            agent,
            SetupComponents::ALL,
            false,
            false,
        )
        .unwrap();
        assert!(report.has_errors());
        assert_eq!(fs::read_to_string(path).unwrap(), bad);
        hook(
            &home,
            agent,
            &json!({"hook_event_name":"SessionStart","cwd":cwd,"workspace_roots":[cwd]}),
        );
    }
    assert!(store.list_all().is_empty());
}

#[test]
fn cursor_parallel_shell_events_without_call_ids_do_not_overwrite_each_other() {
    let temp = TempDir::new().unwrap();
    let (home, cwd, store) = project(&temp);
    let event = |phase: &str, name: &str| {
        json!({
            "hook_event_name":phase, "conversation_id":"session", "generation_id":"turn",
            "workspace_roots":[cwd], "command":format!("echo PRIVATE > '{}'", home.join("tmp").join(name).display())
        })
    };
    for name in ["a.log", "b.log"] {
        hook(&home, "cursor", &event("beforeShellExecution", name));
    }
    let pending = store.load("session").unwrap().pending_snapshots;
    assert_eq!(pending.len(), 2);
    assert!(!pending.keys().any(|k| k.contains("PRIVATE")));
    for name in ["b.log", "a.log"] {
        fs::write(home.join("tmp").join(name), vec![5; 8192]).unwrap();
        hook(&home, "cursor", &event("afterShellExecution", name));
    }
    let s = store.load("session").unwrap();
    assert!(s.pending_snapshots.is_empty());
    assert_eq!(s.growth.len(), 2);
    assert!(s.growth.iter().all(|g| g.samples == 1 && g.added_bytes > 0));
}

#[test]
fn plugin_patch_targets_are_measured_once_per_output_without_watching_the_workspace() {
    let temp = TempDir::new_in(devreaper::platform::system_tmp_path()).unwrap();
    let (home, cwd, store) = project(&temp);
    let a = home.join("tmp/a.bin");
    let b = home.join("tmp/b.bin");
    let tracked = cwd.join("main.rs");
    let event = |phase| {
        json!({
            "hook_event_name": phase, "cwd":cwd, "session_id":"patch",
            "tool_use_id":"call", "tool_name":"apply_patch",
            "tool_input": {"paths":[a, a, tracked, b]}
        })
    };
    hook(&home, "dsh", &event("PreToolUse"));
    for path in [&a, &b, &tracked] {
        fs::write(path, vec![7; 16384]).unwrap();
    }
    hook(&home, "dsh", &event("PostToolUse"));
    let ledger = store.load("patch").unwrap();
    assert!(ledger.pending_snapshots.is_empty());
    assert_eq!(ledger.temps.len(), 2);
    assert_eq!(ledger.growth.len(), 2);
    for path in [a, b] {
        let g = ledger.growth.iter().find(|g| g.path == path).unwrap();
        assert_eq!(g.project, cwd);
        assert_eq!(g.samples, 1);
        assert!(g.added_bytes > 0);
    }
}
