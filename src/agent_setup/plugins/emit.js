import { spawn } from "node:child_process";
import { isAbsolute, resolve } from "node:path";

// Run the CLI directly. Never send prompts, file contents, tool output or
// arbitrary tool objects. Wait for the baseline before letting the tool run.
function emit(event) {
  return new Promise(done => {
    try {
      const child = spawn(binary, ["hook", "--format", format], {
        stdio: ["pipe", "ignore", "ignore"], windowsHide: true, timeout: 1800,
      });
      child.once("error", () => done());
      child.once("close", () => done());
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify(event));
    } catch { done(); }
  });
}
