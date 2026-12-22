//! Normalize native tool events without persisting tool bodies, outputs or prompts.
use super::*;

fn field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .filter_map(|key| value[*key].as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
}

pub(super) fn is_grok(v: &Value) -> bool {
    v["sessionId"].is_string()
        && (v["workspaceRoot"].is_string()
            || v["toolName"].is_string()
            || v["hookEventName"].is_string())
        && !v["conversationId"].is_string()
}

pub(super) fn is_muse(v: &Value) -> bool {
    field(v, &["session_id"])
        .is_some_and(|id| std::env::var("MUSE_SESSION_ID").as_deref() == Ok(id))
}

pub(super) fn session_id(v: &Value, agent: SessionAgent) -> Option<&str> {
    match agent {
        SessionAgent::Grok => field(v, &["sessionId", "session_id"]),
        SessionAgent::Cursor => field(v, &["conversation_id", "session_id"]),
        _ => field(v, &["session_id"]),
    }
}

pub(super) fn handle(
    v: &Value,
    agent: SessionAgent,
    config: &Config,
    store: &SessionStore,
) -> String {
    if !config.session.enabled {
        return "{}".into();
    }
    record(v, agent, config, store).unwrap_or_else(|| "{}".into())
}

fn record(v: &Value, agent: SessionAgent, config: &Config, store: &SessionStore) -> Option<String> {
    let id = session_id(v, agent)?;
    let event = match field(v, &["hook_event_name", "hookEventName"])? {
        "SessionStart" | "session_start" | "sessionStart" => "SessionStart",
        "PreToolUse" | "pre_tool_use" | "preToolUse" => "PreToolUse",
        "PostToolUse" | "post_tool_use" | "postToolUse" => "PostToolUse",
        "PostToolUseFailure" | "post_tool_use_failure" | "postToolUseFailure" => {
            "PostToolUseFailure"
        }
        _ => return None,
    };
    let mut workspaces: Vec<String> = v["workspace_roots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| Path::new(s).is_absolute())
        .map(str::to_owned)
        .collect();
    if let Some(root) =
        field(v, &["workspaceRoot", "workspace_root"]).filter(|s| Path::new(s).is_absolute())
    {
        workspaces = vec![root.into()];
    }
    let cwd = field(v, &["cwd"])
        .filter(|s| Path::new(s).is_absolute())
        .or_else(|| workspaces.first().map(String::as_str))?
        .to_owned();
    if workspaces.is_empty() {
        workspaces.push(cwd.clone());
    }
    let mut input = HookInput {
        agent: Some(agent),
        conversation_id: id.into(),
        hook_event_name: event.into(),
        cwd: Some(cwd),
        workspace_paths: workspaces,
        ..Default::default()
    };
    if event == "SessionStart" {
        handle_session_start(&input, config, store);
        // Pi renders this as a system prompt section. Never forward the session
        // summary, which can contain workspace paths and user-controlled names.
        if agent == SessionAgent::Pi {
            return crate::task::agent_guidance(config)
                .map(|text| json!({"additionalContext": text}).to_string());
        }
        return None;
    }
    let tool_id = field(v, &["toolUseId", "tool_use_id", "call_id"])?;
    if event == "PostToolUseFailure" {
        // Failed or denied tools cannot establish a reliable after-measurement.
        let mut ledger = load_or_create_ledger(&input, store);
        if ledger.pending_snapshots.remove(tool_id).is_some() {
            let _ = store.save(&ledger);
        }
        return None;
    }

    if v["toolInputTruncated"] == true || v["tool_input_truncated"] == true {
        return None;
    }
    let args = v.get("toolInput").or_else(|| v.get("tool_input"))?;
    let (name, args) = match field(v, &["toolName", "tool_name"])? {
        "run_terminal_command"
        | "run_terminal_cmd"
        | "bash"
        | "Bash"
        | "Shell"
        | "shell"
        | "powershell" => {
            if let Some(dir) = field(
                args,
                &["working_directory", "workingDirectory", "workdir", "cwd"],
            )
            .filter(|s| Path::new(s).is_absolute())
            {
                input.cwd = Some(dir.into());
            }
            (
                "run_command",
                json!({"command":extract_command_line(args)?}),
            )
        }
        "write_file" | "edit_file" | "search_replace" | "Write" | "Edit" | "MultiEdit" => {
            ("write_file", json!({"file_path":extract_file_path(args)?}))
        }
        "apply_patch" if matches!(agent, SessionAgent::Opencode | SessionAgent::Dsh) => {
            ("apply_patch", json!({"paths": args["paths"].as_array()?}))
        }
        _ => return None,
    };
    input.tool_call = Some(HookToolCall {
        id: tool_id.into(),
        name: name.into(),
        args,
    });
    if event == "PreToolUse" {
        let result = handle_pre_tool_use(&input, config, store);
        if agent == SessionAgent::Grok {
            let response: Value = serde_json::from_str(&result).ok()?;
            if response["decision"] == "ask" {
                return Some(json!({"decision":"ask","reason":response["reason"]}).to_string());
            }
        }
    } else {
        handle_post_tool_use(&input, config, store);
    }
    None
}
