import { execFile } from "node:child_process";
import { isAbsolute, resolve } from "node:path";

// Only the configured binary's SessionStart reply can contribute instructions.
// Do not pass the prompt, a model response, or raw tool results to the CLI.
function emit(event) {
  return new Promise(done => {
    try {
      const child = execFile(binary, ["hook", "--format", format], {
        windowsHide: true, timeout: 1800, maxBuffer: 16384, encoding: "utf8",
      }, (err, stdout) => {
        if (err || event.hook_event_name !== "SessionStart") return done();
        try {
          const text = JSON.parse(stdout).additionalContext;
          done(typeof text === "string" && text.trim() ? text : undefined);
        } catch { done(); }
      });
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify(event));
    } catch { done(); }
  });
}

// Reuse the baseline promise, including when a tool event arrived first.
async function taskGuidance(session, cwd) {
  await track(session, cwd);
  if (process.env.DEVREAPER_TASK_ID !== undefined) return;
  return sessions.get(JSON.stringify([session, cwd]));
}
