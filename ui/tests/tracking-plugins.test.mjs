import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { EventEmitter } from 'node:events';
import { resolve } from 'node:path';
import { syncBuiltinESMExports } from 'node:module';
import childProcess from 'node:child_process';

const cwd = resolve('repo');
const source = name => readFile(new URL('../../src/agent_setup/plugins/' + name + '.js', import.meta.url), 'utf8');

// Replay the client callbacks against the shipped modules, capturing only
// what would cross the process boundary. No installed agents are required.
async function load(t, id) {
  const events = [];
  const hooks = {};
  const on = (key, handler) => { hooks[key] = handler; };
  const spawn = t.mock.method(childProcess, id === 'pi' ? 'execFile' : 'spawn', (binary, args, options, complete) => {
    const child = new EventEmitter();
    child.stdin = new EventEmitter();
    child.stdin.end = raw => {
      const event = JSON.parse(raw);
      events.push(event);
      queueMicrotask(() => {
        if (complete) complete(null, event.hook_event_name === 'SessionStart'
          ? JSON.stringify({ additionalContext: 'devreaper task run --auto' }) : '{}');
        else child.emit('close', 0);
      });
    };
    return child;
  });
  syncBuiltinESMExports();
  t.after(() => { spawn.mock.restore(); syncBuiltinESMExports(); });
  const code = 'const binary = "/path with spaces/devreaper", format = "' + id + '";\n' +
    await source(id === 'pi' ? 'pi-emit' : 'emit') + '\n' +
    await source('track') + '\n' + await source(id);
  const plugin = await import('data:text/javascript;base64,' + Buffer.from(code).toString('base64'));
  return { plugin, on, events, hooks, spawn };
}

test('OpenCode V2 pairs id, V1 pairs callID, only patch destinations cross stdin', async t => {
  const { plugin, on, hooks, events, spawn } = await load(t, 'opencode');
  await plugin.default.setup({ location: { directory: cwd }, session: { hook: on }, tool: { hook: on } });
  await hooks.prompt({ sessionID: 'v2', prompt: { text: 'PRIVATE' } });
  const call = { sessionID: 'v2', id: 'a', tool: 'shell', input: { command: 'cargo build', workdir: 'src' } };
  await hooks['execute.before'](call);
  await hooks['execute.after']({ ...call, status: 'completed', result: 'PRIVATE' });
  assert.deepEqual(events.map(e => e.hook_event_name), ['SessionStart', 'PreToolUse', 'PostToolUse']);
  assert.equal(events[1].tool_input.workdir, resolve(cwd, 'src'));
  assert.equal(events[2].tool_use_id, 'a');
  const old = await plugin.default.server({ directory: cwd });
  const args = { patchText: '*** Add File: one\n+PRIVATE\n*** Update File: two\n+PRIVATE' };
  await old['tool.execute.before']({ sessionID: 'v1', callID: 'b', tool: 'apply_patch' }, { args });
  assert.deepEqual(events.at(-1).tool_input, { paths: ['one', 'two'] });
  assert.equal(events.at(-1).tool_use_id, 'b');
  assert.ok(!JSON.stringify(events).includes('PRIVATE'));
  for (const { arguments: [bin, args, opts] } of spawn.mock.calls) {
    assert.equal(bin, '/path with spaces/devreaper');
    assert.deepEqual(args, ['hook', '--format', 'opencode']);
    assert.ok(!opts.shell && opts.timeout > 0);
  }
});

test('Pi adds only the startup guidance without forwarding the user prompt', async t => {
  const { plugin, on, hooks, events } = await load(t, 'pi');
  plugin.default({ on });
  const ctx = { cwd, sessionManager: { getSessionId: () => 'planning' } };
  const event = { prompt: 'PRIVATE', systemPrompt: 'existing', systemPromptOptions: { promptGuidelines: [] } };
  await hooks.before_agent_start(event, ctx);
  await hooks.before_agent_start(event, ctx);
  const expected = process.env.DEVREAPER_TASK_ID === undefined ? ['devreaper task run --auto'] : [];
  assert.deepEqual(event.systemPromptOptions.promptGuidelines, expected);
  assert.deepEqual(events, [{ session_id: 'planning', cwd, hook_event_name: 'SessionStart' }]);
});

test('Pi CLI discards blocked calls even without a tool_result', async t => {
  const { plugin, on, hooks, events } = await load(t, 'pi');
  plugin.default({ on });
  const ctx = { cwd, sessionManager: { getSessionId: () => 'pi-id' } };
  const e = { toolName: 'edit', toolCallId: 'call', input: { path: 'tmp', content: 'PRIVATE' } };
  await hooks.session_start({}, ctx);
  await hooks.tool_call(e, ctx);
  await hooks.tool_execution_end({ toolCallId: 'call', isError: true }, ctx);
  assert.equal(events.at(-1).hook_event_name, 'PostToolUseFailure');
  await hooks.tool_call(e, ctx);
  await hooks.tool_result(e, ctx);
  await hooks.tool_execution_end({ toolCallId: 'call', isError: false }, ctx);
  assert.equal(events.length, 5);
  assert.equal(events.at(-1).hook_event_name, 'PostToolUse');
  assert.ok(!JSON.stringify(events).includes('PRIVATE'));
});

test('DSH preserves results and errors, skipping remote execution', async t => {
  const { plugin, on, hooks, events } = await load(t, 'dsh');
  plugin.apply({ on, workingDirectory: { host: () => undefined, get: () => cwd } });
  const agent = { id: 'dsh-id', session: {} };
  const call = { agent, name: 'write', callId: 'write1', arguments: { file_path: 'file', content: 'PRIVATE' } };
  const result = { content: 'PRIVATE' };
  const run = hooks['tools/execute'];
  assert.equal(await run({ ...call, host: 'remote' }, () => result), result);
  assert.equal(events.length, 0);
  await hooks['agent/created']({ agent });
  assert.equal(await run(call, () => {
    assert.equal(events.at(-1).hook_event_name, 'PreToolUse');
    return result;
  }), result);
  assert.equal(events.at(-1).hook_event_name, 'PostToolUse');
  await assert.rejects(run(call, () => { throw Error('denied'); }), /denied/);
  assert.equal(events.at(-1).hook_event_name, 'PostToolUseFailure');
  assert.ok(!JSON.stringify(events).includes('PRIVATE'));
});
