function selectTool(tool, args, cwd) {
  if (!args) return;
  switch (tool) {
    case "bash": case "shell": case "powershell": case "pwsh": {
      const command = args.command ?? args.cmd;
      if (typeof command !== "string" || !command.trim()) return;
      const workdir = typeof args.workdir === "string" ? resolve(cwd, args.workdir) : cwd;
      return { tool_name: "bash", tool_input: { command, workdir } };
    }
    case "str_replace_editor":
      if (args.command === "view") return;
      // fall through
    case "write": case "edit": case "multiedit": case "write_file": case "edit_file": {
      const file_path = args.path ?? args.filePath ?? args.file_path;
      if (typeof file_path !== "string" || !file_path.trim()) return;
      return { tool_name: "write_file", tool_input: { file_path } };
    }
    case "apply_patch": {
      const patch = args.patchText ?? args.input ?? args.patch;
      if (typeof patch !== "string") return;
      const paths = Array.from(patch.matchAll(/^\*\*\* (?:Add File|Update File|Move to): (.+)$/gm), m => m[1]);
      if (paths.length) return { tool_name: "apply_patch", tool_input: { paths } };
    }
  }
}

// One baseline per active session and workspace. Never turn a tracking error
// into a permission decision or a replacement for the native tool result.
const sessions = new Map();
async function track(session_id, cwd, phase, tool_use_id, tool, args) {
  try {
    if (typeof session_id !== "string" || !session_id.trim() || !isAbsolute(cwd)) return;
    const key = JSON.stringify([session_id, cwd]);
    const event = { session_id, cwd };
    if (!sessions.has(key)) {
      if (sessions.size >= 256) sessions.delete(sessions.keys().next().value);
      sessions.set(key, emit({ ...event, hook_event_name: "SessionStart" }));
    }
    await sessions.get(key);
    if (!phase || !tool_use_id) return;
    if (phase === "PostToolUseFailure") {
      await emit({ ...event, hook_event_name: phase, tool_use_id });
      return;
    }
    const fields = selectTool(tool, args, cwd);
    if (!fields) return;
    await emit({ ...event, hook_event_name: phase, tool_use_id, ...fields });
  } catch { /* The host must be able to keep working without DevReaper. */ }
}
