import assert from 'node:assert/strict';
import { test } from 'node:test';
import { agentName, groupSessions, sessionAgentSources, summarizeSessions, selectUsageConversation, summarizeAgents, isBuildOutput } from '../src/sessions.ts';

function env(path, bytes = 100) {
  return { path, name: path.split('/').at(-1), kind: 'node', size_bytes: bytes, exists: true,
    source: 'pre_existing', protected: false };
}
function temp(path, bytes = 10) {
  return { path, name: path.split('/').at(-1), group_key: 'temp', size_bytes: bytes, exists: true,
    origin_tool: 'run_command', confidence: 'inferred', protected: false };
}
function session(id, agent, path, envs, temps) {
  return { conversation_id: id, agent, workspace_label: path.split('/').at(-1),
    workspace_paths: [path], envs, temps };
}

const sessions = [
  session('chat-a', 'antigravity', '/one/app', [env('/shared')], [temp('/tmp/a')]),
  session('chat-b', 'claude', '/two/app', [env('/shared'), env('/deps', 200)], [temp('/tmp/b')]),
  session('chat-c', null, '/one/app', [], [temp('/tmp/a'), { ...temp('/tmp/old'), exists: false }]),
  session('chat-d', 'cursor', '/three/api', [], [temp('/tmp/d')]),
];
function list(filters = {}, data = sessions) {
  return groupSessions(data, { projects: new Set(), agent: '', query: '', conversation: '',
    hideCleaned: true, kind: 'all', ...filters });
}

test('all projects share a single path total while retaining every linked session', () => {
  const result = list();
  assert.equal(result.sessionCount, 4);
  assert.equal(result.projectCount, 3);
  assert.equal(result.projects.get('/one/app').count, 2);
  assert.notEqual(result.projects.get('/one/app').name, result.projects.get('/two/app').name);
  assert.equal(result.bytes, 330);
  assert.equal(result.envs[0].path, '/deps');
  assert.deepEqual(result.envs[1].links.map(l => l.session.agent), ['antigravity', 'claude']);
  assert.equal(result.temps[0].links.length, 2);
});

test('multiple projects form a union, then filter by agent and conversation', () => {
  const projects = new Set(['/one/app', '/two/app']);
  assert.equal(list({ projects }).conversationCount, 3);
  assert.equal(list({ projects }).bytes, 320);
  assert.equal(list({ projects, agent: 'claude' }).bytes, 310);
  assert.equal(list({ projects, agent: 'unknown' }).bytes, 10);
  assert.equal(list({ projects, conversation: 'chat-c' }).conversationCount, 1);
  assert.equal(list({ projects, conversation: 'chat-d' }).bytes, 0);
  assert.equal(agentName(undefined, '来源未记录'), '来源未记录');
  assert.equal(agentName('claude', ''), 'Claude Code');
});

test('search works across project paths, session IDs, agent names and files', () => {
  assert.equal(list({ query: ' /ONE/app ' }).bytes, 110);
  assert.equal(list({ query: 'Chat-D' }).bytes, 10);
  assert.equal(list({ query: 'CLAUDE CODE' }).bytes, 310);
  assert.equal(list({ query: '/tmp/a' }).bytes, 10);
  assert.equal(list({ query: 'run_command' }).bytes, 30);
});

test('removed paths are optional and never contribute to the live bytes', () => {
  const all = list({ hideCleaned: false });
  assert.equal(all.tempCount, 4);
  assert.equal(all.temps.at(-1).exists, false);
  assert.equal(all.bytes, list().bytes);
  assert.equal(list({ kind: 'envs' }).bytes, 300);
  assert.equal(list({ kind: 'tmp' }).bytes, 30);
});

test('multi-root sessions and paths tracked in two categories are counted once', () => {
  const one = session('multi', 'cursor', '/one', [env('/tmp/build')], []);
  one.workspace_paths.push('/two', '/two');
  const two = session('second', 'claude', '/two', [], [{ ...temp('/tmp/build', 100), protected: true }]);
  const result = list({ projects: new Set(['/one', '/two']) }, [one, two]);
  assert.equal(result.conversationCount, 2);
  assert.equal(result.projects.get('/two').count, 2);
  assert.equal(result.tempCount, 0);
  assert.equal(result.envs[0].protected, true);
  assert.equal(result.envs[0].links.length, 2);
  assert.equal(result.bytes, 100);
});

test('agent setup states explain missing records without inventing filter matches', () => {
  const setup = { detected: true, supports_hook: true, hook_configured: true, mcp_configured: true };
  const integrations = [
    { ...setup, id: 'antigravity', name: 'Antigravity' },
    { ...setup, id: 'claude', name: 'Claude Code' },
    { ...setup, id: 'cursor', name: 'Cursor' },
    { ...setup, id: 'codex', name: 'Codex' },
    { ...setup, id: 'tools-only', name: 'Tools only', supports_hook: false, hook_configured: false },
  ];
  const recent = sessions.slice(0, 2);
  const current = list({ projects: new Set(['/one/app']) }, recent);
  const sources = sessionAgentSources(integrations, recent, current.agents);
  assert.deepEqual([...current.agents], [['antigravity', 1]]);
  assert.deepEqual(sources.other, [
    { name: 'Claude Code', status: 'outside' },
    { name: 'Cursor', status: 'empty' },
    { name: 'Codex', status: 'empty' },
  ]);
  assert.deepEqual(sources.mcpOnly, ['Tools only']);
  recent.push(session('chat-e', 'codex', '/one/app', [env('/shared')], []));
  const codex = list({ agent: 'codex' }, recent);
  assert.equal(codex.conversationCount, 1);
  assert.equal(codex.agents.get('codex'), 1);
  assert.equal(agentName(codex.envs[0].links[0].session.agent), 'Codex');
  integrations[2].hook_configured = false;
  assert.deepEqual(sessionAgentSources(integrations, recent, list({}, recent).agents).other,
    [{ name: 'Cursor', status: 'off' }]);
});

const growth = (project, path, added_bytes, samples = 1, skipped = 0) =>
  ({project, path, added_bytes, samples, skipped});
const used = (path, size) => ({...env(path, size), source: 'active_in_cmd'});
const summary = (sessions, paths, filters = {}) =>
  summarizeSessions(sessions, {projects: new Set(), agent: '', ...filters}, paths && new Set(paths));

test('one project and agent count command increases, not the final size of a shared folder', () => {
  const path = '/x/target';
  const chats = [10, 25, 0].map((n, i) => ({...session('c' + i, 'codex', '/x', [used(path, 400)], []),
    growth: [growth('/x', path, n)]}));
  const result = summary(chats, [path]);
  assert.equal(result.rows.length, 1);
  assert.equal(result.rows[0].sessions.length, 3);
  assert.equal(result.rows[0].added, 35);
  assert.equal(result.rows[0].partial, false);
  assert.equal(result.rows[0].exclusive, 400);
  assert.equal(result.exclusive, 400);
  assert.equal(result.clean, 400);
  assert.equal(summary(chats, null).exclusive, 400);
  assert.equal(summary(chats, null).clean, null);
});

test('a 10 MiB temp file cools down, becomes eligible and disappears without losing its history', () => {
  const bytes = 10 * 1024 ** 2;
  const path = '/tmp/one.bin';
  const item = { ...temp(path, bytes), confidence: 'exact' };
  const chat = { ...session('c', 'codex', '/x', [], [item]), growth: [growth('/x', path, bytes)] };
  for (const [exists, paths, current, clean] of [
    [true, [], bytes, 0],
    [true, [path], bytes, bytes],
    [false, [path], 0, 0], // The host scan can still contain the stale path.
  ]) {
    item.exists = exists;
    const data = summary([chat], paths);
    const row = data.rows[0];
    const selected = selectUsageConversation(row, 'c');
    assert.deepEqual([data.exclusive, data.clean], [current, clean]);
    for (const usage of [row, selected]) {
      assert.deepEqual([usage.added, usage.exclusive, usage.clean], [bytes, current, clean]);
      assert.equal(usage.exclusivePaths.has(path), exists);
      assert.equal(usage.cleanPaths.has(path), clean > 0);
    }
  }
});

test('one project can clean its own eligible build even when multiple agents use it', () => {
  const a = session('a', 'codex', '/x', [used('/x/target', 100)], []);
  const b = session('b', 'claude', '/x', [used('/x/target', 100)], []);
  for (const agent of ['', 'claude']) {
    const data = summary([a, b], ['/x/target'], {agent});
    assert.equal(data.rows.length, 1);
    assert.deepEqual([...data.rows[0].agents], agent ? ['claude'] : ['codex', 'claude']);
    assert.equal(data.rows[0].sessions.length, agent ? 1 : 2);
    assert.equal(data.clean, 100);
    assert.deepEqual([data.current, data.exclusive, data.shared], [100, 100, 0]);
    assert.equal(data.rows[0].clean, 100);
    const stats = summarizeAgents(data.rows[0], data.owners);
    assert.equal(stats.length, agent ? 1 : 2);
    for (const {usage} of stats) {
      assert.deepEqual([usage.exclusive, usage.shared, usage.clean], [0, 100, 0]);
    }
  }
});

test('shared usage exists before cleanup eligibility and is not assigned to a single filtered project', () => {
  const path = '/tmp/shared';
  const file = { ...temp(path, 80), confidence: 'exact' };
  const a = session('a', 'codex', '/x', [], [file]);
  const b = session('b', 'codex', '/y', [], [file]);
  const c = session('c', 'cursor', '/y', [], [temp(path, 80)]);
  for (const paths of [null, []]) {
    const data = summary([a, b, c], paths, {projects: new Set(['/x'])});
    const [own, shared] = data.rows;
    assert.equal(data.exclusive, 0);
    assert.equal(data.shared, 80);
    assert.equal(data.clean, paths ? 0 : null);
    assert.equal(own.exclusive, 0);
    assert.equal(own.sharedPaths.has(path), true);
    assert.equal(shared.key, 'shared');
    assert.equal(shared.shared, 80);
    assert.equal(shared.exclusive, 0);
    assert.equal(shared.clean, 0);
    assert.equal(shared.sessions.length, 2);
    assert.equal(selectUsageConversation(own, 'a').exclusive, 0);
    assert.equal(selectUsageConversation(shared, 'a').shared, 80);
    assert.equal(selectUsageConversation(own, 'a').shared, 80);
  }
});

test('a path used by three agents in two projects is cleanable only once in the cross-project list', () => {
  const file = {...temp('/tmp/export', 70), confidence: 'exact'};
  const data = [
    session('a', 'codex', '/x', [used('/x/env', 10)], [file]),
    session('b', 'claude', '/x', [], [file]),
    session('c', 'cursor', '/y', [], [file]),
  ];
  for (const filters of [{}, {projects: new Set(['/x'])}, {agent: 'codex'}]) {
    const result = summary(data, ['/x/env', file.path], filters);
    assert.equal(result.projectRoots.size, 2);
    assert.deepEqual([result.current, result.exclusive, result.shared, result.clean], [80, 10, 70, 80]);
    const x = result.rows.find(r => r.project === '/x');
    assert.deepEqual([x.current, x.shared, x.clean], [80, 70, 10]);
    assert.equal(list({...x, kind: 'current'}, x.sessions).bytes, x.current);
    assert.equal(list({...x, kind: 'clean'}, x.sessions).bytes, x.clean);
    const shared = result.rows.find(r => r.key === 'shared');
    assert.deepEqual([shared.current, shared.clean, shared.sessions.length], [70, 70, 3]);
    assert.equal(list({...shared, kind: 'clean'}, shared.sessions).bytes, 70);
    assert.equal(selectUsageConversation(x, 'a').clean, 10);
    assert.equal(summarizeAgents(x, result.owners).find(a => a.agent === 'codex').usage.shared, 70);
  }
  const y = summary(data, [file.path], {projects: new Set(['/y'])}).rows[0];
  assert.deepEqual([y.current, y.shared, y.clean], [70, 70, 0]);
});

test('project files distinguish build outputs, dependencies and removed session records', () => {
  const builds = ['rust', 'java', 'web'].map(kind => ({...used('/x/' + kind, 50), kind}));
  const env = used('/x/node_modules', 20);
  const removed = {...temp('/tmp/gone', 70), exists: false, confidence: 'exact'};
  const s = session('history', 'codex', '/x', [...builds, env], [removed, temp('/tmp/guess')]);
  s.growth = [growth('/x', removed.path, 70)];
  const [row] = summary([s], [removed.path, builds[0].path]).rows;
  const current = list({...row, kind: 'current'}, row.sessions);
  assert.equal(current.bytes, row.current);
  assert.deepEqual([row.current, row.clean, row.added], [170, 50, 70]);
  assert.deepEqual(current.envs.filter(isBuildOutput).map(e => e.kind).sort(), ['java', 'rust', 'web']);
  assert.deepEqual(current.envs.filter(e => !isBuildOutput(e)).map(e => e.path), [env.path]);
  assert.equal(current.temps.length, 0);
  const recorded = list({kind: 'recorded', hideCleaned: false}, row.sessions);
  assert.deepEqual(recorded.temps.map(t => t.path), [removed.path]);
  assert.equal(recorded.bytes, current.bytes);
});

test('new growth, historical gaps, true zero, unverified paths and removed files stay distinct', () => {
  const a = session('a', 'codex', '/x', [env('/old'), {...used('/gone', 11), exists:false},
    {...used('/protected', 9), protected:true}, used('/running', 42)],
    [temp('/inferred'), {...temp('/exact'), confidence:'exact'}]);
  const paths = ['/old', '/gone', '/protected', '/inferred', '/exact'];
  const legacy = summary([a], paths);
  assert.equal(legacy.rows[0].added, null);
  assert.equal(legacy.exclusive, 9 + 42 + 10);
  assert.equal(legacy.clean, 10);
  const linked = list({kind: 'exclusive', exclusivePaths: legacy.rows[0].exclusivePaths}, [a]);
  assert.equal(linked.bytes, legacy.exclusive);
  assert.deepEqual(linked.envs.map(e => e.path), ['/running', '/protected']);
  assert.deepEqual(linked.temps.map(t => t.path), ['/exact']);
  const measured = {...a, growth: [growth('/x', '/gone', 0)]};
  assert.equal(summary([measured], paths).rows[0].added, 0);
  measured.growth = [growth('/x', '/gone', 15, 1, 1)];
  assert.equal(summary([measured], paths).rows[0].partial, true);
  assert.equal(summary([measured], paths).rows[0].added, 15);
  measured.growth = [growth('/x', '/gone', 0, 0, 1)];
  assert.equal(summary([measured], paths).rows[0].added, null);
});

test('one conversation with nested workspace roots splits by exact project, not basename', () => {
  const a = session('a', 'codex', '/x', [used('/x/target', 400), used('/x/sub/target', 500)],
    [{...temp('/tmp/one', 50), confidence: 'exact'}]);
  a.workspace_paths.push('/x/sub');
  a.growth = [growth('/x','/x/target',75),growth('/x/sub','/x/sub/target',45),growth('/x/sub','/tmp/one',20)];
  const data = summary([a], ['/x/target', '/x/sub/target', '/tmp/one']);
  assert.deepEqual(data.rows.map(r => [r.project,r.added,r.clean]), [['/x/sub',65,550],['/x',75,400]]);
  assert.deepEqual(data.rows.map(r => r.exclusive), [550, 400]);
  assert.equal(data.rows[1].sessions[0].temps.length,0);
  assert.equal(data.rows[1].sessions[0].envs.length,1);
});

test('a single session cannot claim a folder merely detected in its project', () => {
  const detected = session('scan', 'codex', '/x', [env('/x/target')], []);
  const active = session('build', 'codex', '/x', [used('/x/target', 100)], []);
  const row = summary([detected, active], ['/x/target']).rows[0];
  assert.equal(row.clean, 100);
  assert.equal(selectUsageConversation(row, 'scan').exclusive, 0);
  assert.equal(selectUsageConversation(row, 'build').exclusive, 100);
  assert.equal(selectUsageConversation(row, 'scan').clean, 0);
  assert.equal(selectUsageConversation(row, 'build').clean, 100);
});

test('one path in two categories counts once, and conversation totals follow the selection', () => {
  const path = '/tmp/build';
  const both = { ...session('one', 'codex', '/x', [used(path, 500)],
    [{...temp(path, 500), confidence: 'exact'}]), growth: [growth('/x', path, 50)] };
  const other = { ...session('two', 'codex', '/x', [used('/x/target', 210)], []),
    growth: [growth('/x', '/x/target', 40)] };
  const row = summary([both, other], [path]).rows[0];
  assert.deepEqual([row.added, row.exclusive, row.clean], [90, 710, 500]);
  const selected = selectUsageConversation(row, 'one');
  assert.deepEqual([selected.added, selected.exclusive, selected.clean], [50, 500, 500]);
  assert.equal(selected.sessions.length, 2);
  assert.equal(selected.exclusivePaths.size, 1);
  assert.equal(selectUsageConversation(row, 'two').clean, 0);
});

test('exclusive and shared paths stay separate across agents, sessions, and cleanup filters', () => {
  const target = used('/x/target', 400);
  const sharedTemp = {...temp('/tmp/export', 50), confidence: 'exact'};
  const privateTemp = {...temp('/tmp/local', 12), confidence: 'exact'};
  const a = session('one', 'codex', '/x', [target], [privateTemp]);
  const b = session('two', 'codex', '/x', [target], [sharedTemp]);
  const c = session('three', 'claude', '/x', [target, used('/x/other', 30)], [sharedTemp]);
  const paths = [target.path, privateTemp.path, '/x/other'];
  const data = summary([a, b, c], paths);
  const [row] = data.rows;
  const totals = r => [r.exclusive, r.shared, r.clean];
  assert.equal(data.rows.length, 1);
  assert.deepEqual([...row.agents], ['codex', 'claude']);
  assert.deepEqual(totals(row), [492, 0, 442]);
  const stats = summarizeAgents(row, data.owners);
  assert.deepEqual(totals(stats.find(a => a.agent === 'codex').usage), [12, 450, 0]);
  assert.deepEqual(totals(stats.find(a => a.agent === 'claude').usage), [30, 450, 0]);
  assert.deepEqual(totals(data), [492, 0, 442]);
  assert.deepEqual(totals(summary([a, b, c], paths, {agent: 'codex'})), [462, 0, 412]);
  assert.deepEqual(totals(selectUsageConversation(row, 'one')), [412, 0, 412]);
  assert.deepEqual(totals(selectUsageConversation(row, 'two')), [450, 0, 400]);
  assert.deepEqual(totals(selectUsageConversation(row, 'three')), [480, 0, 430]);
  assert.deepEqual([...row.cleanPaths], [target.path, privateTemp.path, '/x/other']);
  assert.equal(list({kind: 'current', exclusivePaths: row.exclusivePaths}, row.sessions).bytes, 492);
  assert.equal(list({kind: 'clean', cleanPaths: row.cleanPaths}, row.sessions).bytes, 442);
});

test('shared bytes count once across categories and only for the participating sessions', () => {
  const path = '/tmp/env';
  const tempRef = {...temp(path, 65), confidence: 'exact'};
  const a = session('a', 'codex', '/x', [used(path, 65)], [tempRef]);
  const b = session('b', 'codex', '/x', [env(path, 65)], [temp(path, 65)]);
  const c = session('c', 'cursor', '/x', [], [{...tempRef, protected: true}]);
  const data = summary([a, b, c], [path], {agent: 'codex'});
  const [row] = data.rows;
  assert.equal(data.owners.get(path).size, 2);
  assert.deepEqual([row.current, row.shared, data.current, data.clean], [65, 0, 65, 0]);
  assert.equal(summarizeAgents(row, data.owners)[0].usage.shared, 65);
  assert.equal(selectUsageConversation(row, 'a').current, 65);
  assert.equal(selectUsageConversation(row, 'b').current, 0);
  for (const s of [a, b, c]) for (const item of [...s.envs, ...s.temps]) item.exists = false;
  const after = summary([a, b, c], [path]);
  assert.deepEqual([after.exclusive, after.shared, after.clean], [0, 0, 0]);
  assert.deepEqual(after.rows, []);
  assert.deepEqual(after.usageSessions, []);
});

test('zero bytes and no measured growth never create a row, shared subtotal or picker entry', () => {
  const path = '/x/empty';
  const empty = session('empty', 'codex', '/x', [used(path, 0)], []);
  const second = session('again', 'cursor', '/x', [used(path, 0)], []);
  second.growth = [growth('/x', path, 0)];
  const stale = session('old', 'claude', '/old', [{...used('/old/build', 456), exists: false}], []);
  stale.growth = [growth('/old', '/old/build', 456, 0, 1)];
  const detected = session('scan', 'codex', '/x', [env('/x/node_modules')], [temp('/tmp/inferred')]);
  const input = [empty, second, stale, detected, session('idle', 'cursor', '/', [], [])];
  for (const eligible of [null, [path, '/old/build']]) {
    const data = summary(input, eligible);
    assert.deepEqual(data.rows, []);
    assert.deepEqual(data.usageSessions, []);
    assert.equal(data.owners.size, 0);
    assert.equal(list({}, data.usageSessions).projects.size, 0);
    assert.equal(list({}, data.usageSessions).agents.size, 0);
    assert.equal(data.clean, eligible ? 0 : null);
  }
  assert.equal(input.length, 5);
});

test('history-only and shared-only sessions remain, even next to an empty session in the same group', () => {
  const past = session('past', 'codex', '/x', [], []);
  past.growth = [growth('/x', '/tmp/gone', 17)];
  const empty = session('empty', 'codex', '/x', [env('/x/existing')], []);
  const share = session('share', 'codex', '/y', [used('/y/deps', 88)], []);
  const other = session('other', 'claude', '/y', [used('/y/deps', 88)], []);
  const data = summary([empty, past, share, other], []);
  assert.deepEqual(data.usageSessions.map(s => s.conversation_id), ['past', 'share', 'other']);
  const row = data.rows.find(r => r.project === '/x');
  assert.deepEqual([row.sessions.length, row.added, row.partial, row.exclusive, row.shared], [1, 17, false, 0, 0]);
  assert.equal(list({}, row.sessions).choices.length, 1);
  assert.equal(data.rows.filter(r => r.current === 88).length, 1);
  assert.deepEqual([data.exclusive, data.shared, data.clean], [88, 0, 0]);
});

test('multi-project conversations keep only participating roots and count once in totals and filters', () => {
  const s = session('multi', 'codex', '/empty', [used('/one/deps', 8), used('/two/target', 9)], []);
  s.workspace_paths.push('/one', '/two');
  s.growth = [growth('/empty', '/empty/cache', 0), growth('/another', '/tmp/missing', 0)];
  const blank = session('blank', 'cursor', '/two', [env('/two/target', 9)], []);
  const data = summary([s, blank], []);
  const all = list({}, data.usageSessions);
  assert.deepEqual([all.sessionCount, all.conversationCount, all.projectCount], [1, 1, 2]);
  assert.deepEqual([...all.agents], [['codex', 1]]);
  assert.deepEqual([...all.projects.keys()].sort(), ['/one', '/two']);
  assert.deepEqual(data.rows.map(r => r.project).sort(), ['/one', '/two']);
  assert.equal(list({projects: new Set(['/one'])}, data.usageSessions).projectCount, 1);
  assert.equal(list({projects: new Set(['/empty'])}, data.usageSessions).conversationCount, 0);
  assert.equal(s.workspace_paths.length, 3);
});

test('one project combines each agent once and sums measured growth while preserving session details', () => {
  const project = '/one/app';
  const path = project + '/target';
  const build = (id, agent, bytes) => ({
    ...session(id, agent, project, [used(path, 200)], []),
    growth: [growth(project, path, bytes)],
  });
  const chats = [build('a', 'codex', 11), build('b', 'antigravity', 17), build('c', 'codex', 7),
    session('idle', 'cursor', project, [], [])];
  const data = summary(chats, [path]);
  assert.equal(data.rows.length, 1);
  const [row] = data.rows;
  assert.equal(row.project, project);
  assert.deepEqual([...row.agents], ['codex', 'antigravity']);
  assert.deepEqual([row.sessions.length, row.added, row.partial], [3, 35, false]);
  assert.deepEqual([row.current, row.shared, row.clean], [200, 0, 200]);
  assert.deepEqual(summarizeAgents(row, data.owners).map(({agent,usage}) =>
    [agent,usage.added,usage.exclusive,usage.shared]), [['codex',18,0,200], ['antigravity',17,0,200]]);
  const selected = selectUsageConversation(row, 'b');
  assert.deepEqual([...selected.agents], ['antigravity']);
  assert.deepEqual([selected.added, selected.shared, selected.exclusive], [17, 0, 200]);
  const filtered = summary(chats, [path], {agent: 'codex'}).rows[0];
  assert.equal(filtered.key, row.key);
  assert.deepEqual([...filtered.agents], ['codex']);
  assert.deepEqual([filtered.sessions.length, filtered.added, filtered.current], [2, 18, 200]);
  assert.equal(summary(chats, [path], {agent: 'cursor'}).rows.length, 0);
});

test('different project paths with the same final name stay separate across agents', () => {
  const a = session('a', 'codex', '/one/app', [used('/one/app/target', 12)], []);
  const b = session('b', 'cursor', '/one/app', [used('/one/app/venv', 28)], []);
  const c = session('c', 'codex', '/two/app', [used('/two/app/target', 17)], []);
  const data = summary([a, b, c], []);
  assert.deepEqual(data.rows.map(row => [row.project, row.exclusive, row.shared, row.agents.size]),
    [['/one/app', 40, 0, 2], ['/two/app', 17, 0, 1]]);
  assert.notEqual(data.rows[0].key, data.rows[1].key);
  assert.equal(list({}, data.usageSessions).projects.get('/one/app').name, '/one/app');
});

test('repo, frontend and backend form one project, including growth and out-of-tree temp files', () => {
  const api = used('/repo/backend/.venv', 120);
  const web = used('/repo/frontend/node_modules', 80);
  const tmp = {...temp('/tmp/build-report', 7), confidence: 'exact'};
  const codex = session('chat', 'codex', '/repo', [api, web], [tmp]);
  codex.workspace_paths.push('/repo/frontend', '/repo/backend');
  codex.project_roots = { '/repo/frontend': '/repo', '/repo/backend': '/repo' };
  codex.growth = [
    growth('/repo', api.path, 10), growth('/repo/backend', api.path, 15),
    growth('/repo/backend', tmp.path, 7), growth('/repo/frontend', web.path, 25),
  ];
  const other = session('other', 'antigravity', '/repo', [api], []);
  const chats = [codex, other];
  const eligible = [api.path, web.path, tmp.path];
  const data = summary(chats, eligible);
  assert.equal(data.rows.length, 1);
  const [row] = data.rows;
  assert.equal(row.project, '/repo');
  assert.deepEqual([...row.agents], ['codex', 'antigravity']);
  assert.deepEqual([row.sessions.length, row.added, row.current, row.shared, row.clean], [2, 57, 207, 0, 207]);
  assert.deepEqual(summarizeAgents(row, data.owners).map(({agent, usage}) =>
    [agent, usage.exclusive, usage.shared]), [['codex',87,120], ['antigravity',0,120]]);
  assert.equal(data.owners.get(api.path).size, 2);
  assert.equal(selectUsageConversation(row, 'chat').added, 57);
  const only = summary(chats, eligible, {agent: 'codex', projects: new Set(['/repo'])}).rows[0];
  assert.deepEqual([only.sessions.length, only.current, only.added], [1, 207, 57]);
  assert.deepEqual(list({}, data.usageSessions).projects.get('/repo'), {name: 'repo', count: 2});
  assert.equal(list({}, data.usageSessions).projects.size, 1);
  assert.deepEqual([...list({}, chats).projects.keys()], ['/repo']);
  assert.equal(codex.growth[1].project, '/repo/backend');
  assert.equal(row.sessions[0].envs[0].path, api.path);
});

test('same-agent subdirectory use stays exclusive and a nested checkout remains independent', () => {
  const path = '/repo/web/node_modules';
  const a = session('a', 'codex', '/repo/web', [used(path, 20)], []);
  a.workspace_paths.push('/repo/web/library');
  a.envs.push(used('/repo/web/library/target', 30));
  a.project_roots = { '/repo/web': '/repo' };
  const b = session('b', 'codex', '/repo', [used(path, 20)], []);
  b.growth = [growth('/repo/api', '/tmp/removed', 14)];
  b.project_roots = { '/repo/api': '/repo' };
  const data = summary([a, b], [path]);
  const repo = data.rows.find(r => r.project === '/repo');
  const nested = data.rows.find(r => r.project === '/repo/web/library');
  assert.equal(data.rows.length, 2);
  assert.deepEqual([repo.sessions.length, repo.exclusive, repo.added, repo.clean], [2, 20, 14, 20]);
  assert.equal(nested.exclusive, 30);
  assert.equal(data.shared, 0);
  assert.equal(data.usageSessions.length, 2);
});

test('a project combines Cursor, Grok Build and Muse Code without double-counting shared paths', () => {
  const rows = ['cursor', 'grok', 'muse'].map(id =>
    session('test-' + id, id, '/demo', [env('/demo/node_modules', 120)], [temp('/tmp/' + id)]));
  assert.deepEqual(rows.map(r => agentName(r.agent, '')), ['Cursor', 'Grok Build', 'Muse Code']);
  assert.equal(list({}, rows).projectCount, 1);
  assert.equal(list({}, rows).bytes, 150);
  assert.equal(list({ agent: 'muse' }, rows).conversationCount, 1);
  const setups = rows.map(({ agent }) => ({
    id: agent, name: agentName(agent, ''), supports_hook: true, detected: true, hook_configured: true,
  }));
  const sources = sessionAgentSources(setups, [], new Map([['cursor', 1]]), ['grok']);
  assert.deepEqual(sources.other, [
    { name: 'Grok Build', status: 'outside' }, { name: 'Muse Code', status: 'empty' },
  ]);
});

test('OpenCode, Pi and DeepSeek Harness share one project and track distinct usage', () => {
  const rows = ['opencode', 'pi', 'dsh'].map(id =>
    session('id-' + id, id, '/repo', [used('/repo/target', 120)], [temp('/tmp/' + id)]));
  assert.deepEqual(rows.map(r => agentName(r.agent, '')), ['OpenCode', 'Pi', 'DeepSeek Harness']);
  assert.equal(list({}, rows).projectCount, 1);
  assert.equal(list({}, rows).bytes, 150);
  for (const { agent } of rows) assert.equal(list({ agent }, rows).conversationCount, 1);
  const clients = rows.map(({ agent }) => ({
    id: agent, name: agentName(agent, ''), detected: true,
    supports_hook: true, hook_configured: true, mcp_configured: agent === 'opencode',
  }));
  const sources = sessionAgentSources(clients, [], new Map(), ['pi']);
  assert.deepEqual(sources.mcpOnly, []);
  assert.deepEqual(sources.other, [
    { name: 'OpenCode', status: 'empty' }, { name: 'Pi', status: 'outside' },
    { name: 'DeepSeek Harness', status: 'empty' },
  ]);
});
