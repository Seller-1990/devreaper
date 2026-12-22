export default function devreaper(pi) {
  const observe = (e, ctx, phase) => track(ctx.sessionManager.getSessionId(), ctx.cwd,
    phase, e.toolCallId, e.toolName, e.input);
  pi.on("session_start", (e, ctx) => observe(e, ctx));
  pi.on("before_agent_start", async (event, ctx) => {
    const text = await taskGuidance(ctx.sessionManager.getSessionId(), ctx.cwd);
    if (!text || event.systemPrompt?.includes(text)) return;
    const options = event.systemPromptOptions;
    if (Array.isArray(options?.promptGuidelines) && !options.forceSystemPrompt) {
      if (!options.promptGuidelines.includes(text)) options.promptGuidelines.push(text);
    } else if (typeof event.systemPrompt === "string") {
      return { systemPrompt: event.systemPrompt + "\n\n" + text };
    }
  });
  pi.on("tool_call", (e, ctx) => observe(e, ctx, "PreToolUse"));
  pi.on("tool_result", (e, ctx) => {
    if (!e.isError) return observe(e, ctx, "PostToolUse");
  });
  // Pi skips tool_result for blocked and aborted calls, but still sends end.
  pi.on("tool_execution_end", (e, ctx) => {
    if (e.isError) return observe(e, ctx, "PostToolUseFailure");
  });
}
