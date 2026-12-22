export const name = "devreaper";
export const inject = ["workingDirectory", "tools"];

export function apply(ctx) {
  function workspace(agent) {
    try {
      if (!agent?.session || ctx.workingDirectory.host(agent.session)) return;
      return ctx.workingDirectory.get(agent.session);
    } catch { return; }
  }
  ctx.on("agent/created", ({ agent }) => track(agent.id, workspace(agent)));
  ctx.on("tools/execute", async (exec, next) => {
    const cwd = workspace(exec.agent);
    if (!cwd || exec.host != null) return next();
    const observe = phase => track(exec.agent.id, cwd, phase, exec.callId, exec.name, exec.arguments);
    await observe("PreToolUse");
    let result;
    try {
      result = await next();
      return result;
    } finally {
      await observe(!result || result.isError ? "PostToolUseFailure" : "PostToolUse");
    }
  });
}
