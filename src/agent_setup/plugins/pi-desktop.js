import { contribute, defineFacet } from "@earendil-works/p4/v1";
import { devreaperPlugin } from "./plugin.ts";
import { ThisDevice } from "@earendil-works/p4/v1/environments";
import { conversationKey } from "@earendil-works/p4/v1/harness";
import { defineExtension, hook, section, ToolTask, WorkerRuntime } from "@earendil-works/p4/v1/worker";
import { HarnessPlugins, HeldThings, SessionHarness } from "@earendil-works/p4/v1/worker/harness";

const name = devreaperPlugin.id("observer");
export default defineFacet(host => {
  contribute(host, name, self => {
    const session = self.registry(WorkerRuntime).value.session;
    const harness = self.registry(SessionHarness);
    const held = self.registry(HeldThings);
    async function observe(api, context, phase, call) {
      try {
        const location = await harness.value?.location(conversationKey(api.conversationId), context);
        if (!location || !held.value) return;
        // A remote machine can have a path with the very same name.
        for (const things of held.value.things.values()) {
          if (things.some(t => t.thing === location.machine && t.kind === ThisDevice.name)) {
            if (!phase) return await taskGuidance(session, location.folder);
            await track(session, location.folder, phase, call?.id, call?.name, call?.arguments);
            return;
          }
        }
      } catch { /* A worker may already be shutting down. */ }
    }
    self.contribute(HarnessPlugins, [defineExtension({
      name,
      // Pi renders stable sections before the first request and deduplicates
      // them across turns. A remote or missing location contributes nothing.
      sections: [section("devreaper", (input, ctx) => observe(input, ctx))],
      hooks: [
        hook(ToolTask, {
          beforeTool: (call, api, ctx) => observe(api, ctx, "PreToolUse", call),
          afterTool: (call, result, api, ctx) =>
            observe(api, ctx, result.isError ? "PostToolUseFailure" : "PostToolUse", call),
        }),
      ],
    })]);
  });
});
