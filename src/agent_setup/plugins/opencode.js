// V2 registers server hooks. V1 uses the same entry's server() export.
export default {
  id: "devreaper",
  async setup(ctx) {
    const observe = (e, phase) => track(e.sessionID, e.directory ?? ctx.location.directory,
      phase, e.id ?? e.callID, e.tool, e.input);
    await ctx.session.hook("prompt", e => observe(e));
    await ctx.tool.hook("execute.before", e => observe(e, "PreToolUse"));
    await ctx.tool.hook("execute.after", e =>
      observe(e, e.status === "error" ? "PostToolUseFailure" : "PostToolUse"));
  },
  async server({ directory }) {
    return {
      async event({ event }) {
        if (event.type === "session.created") {
          const info = event.properties.info;
          await track(info.id, info.directory ?? directory);
        }
      },
      "tool.execute.before": (e, out) => track(e.sessionID, directory, "PreToolUse", e.callID, e.tool, out.args),
      "tool.execute.after": e => track(e.sessionID, directory, "PostToolUse", e.callID, e.tool, e.args),
    };
  },
};
