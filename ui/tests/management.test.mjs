import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  archiveFields, archiveRequest, canEmptyVault, entryIssue, matchesArchive,
  matchesRule, matchesVault, skippedFiles, vaultLabels, vaultPeriod, vaultRestorePlan,
} from '../src/management.ts';

const now = Date.parse('2026-01-20T08:00:00Z');
const expires = delta => ({ expires_at: new Date(now + delta).toISOString() });

test('expiry and path conflicts are independent, including at the exact deadline', () => {
  const expired = expires(0);
  const occupied = { ...expires(3600000), original_occupied: true };
  assert.equal(vaultPeriod({}, now), 'unknown');
  assert.equal(vaultPeriod({ expires_at: 'invalid' }, now), 'unknown');
  assert.equal(vaultPeriod(expires(3600001), now), 'later');
  assert.ok(matchesVault(occupied, 'soon', now));
  assert.ok(matchesVault(occupied, 'conflict', now));
  assert.ok(!matchesVault(occupied, 'restorable', now));
  assert.ok(matchesVault(expired, 'expired', now));
  assert.ok(matchesVault(expired, 'restorable', now));
  assert.ok(!matchesVault(expired, 'soon', now));
});

test('emptying a vault requires a complete, nonempty inventory and no active filters', () => {
  const items = [{ id: '1' }, { id: '2' }];
  assert.ok(canEmptyVault(2, items, 'all', ''));
  assert.ok(!canEmptyVault(3, items, 'all', ''));
  assert.ok(!canEmptyVault(0, [], 'all', ''));
  assert.ok(!canEmptyVault(2, items, 'restorable', ''));
  assert.ok(!canEmptyVault(2, items, 'all', 'target'));
});

test('repeated names show distinguishing parents but unique filenames stay short', () => {
  const labels = vaultLabels([
    { id: 'a', name: 'target', original_path: '/apps/one/native/target' },
    { id: 'b', name: 'target', original_path: '/apps/two/native/target' },
    { id: 'c', name: 'target', original_path: '/apps/three/target' },
    { id: 'd', name: 'trace.log', original_path: '/tmp/trace.log' },
  ]);
  assert.deepEqual([...labels.values()], ['one/native/target', 'two/native/target', 'three/target', 'trace.log']);
});

const volumes = [
  { dev_id: 1, name: 'A', mount_point: '/Volumes/A', volume_key: '1:a' },
  { dev_id: 2, name: 'B', mount_point: '/Volumes/B', volume_key: '2:b' },
];
const builds = volumes.map(d => ({
  id: d.name, dev_id: d.dev_id, name: 'project/target',
  original_path: d.mount_point + '/workspace/src/project/target',
}));

test('same projects on different volumes show the drive once and keep the project suffix intact', () => {
  assert.deepEqual([...vaultLabels(builds, volumes).values()], ['A · project/target', 'B · project/target']);
  assert.equal(vaultLabels([builds[0]], volumes).get('A'), 'project/target');
  assert.deepEqual([...vaultLabels(builds).values()], ['A/workspace/src/project/target', 'B/workspace/src/project/target']);
  const twin = { ...volumes[1], name: 'A' };
  assert.deepEqual([...vaultLabels(builds, [volumes[0], twin]).values()],
    ['/Volumes/A · project/target', '/Volumes/B · project/target']);
});

test('same-volume project names start disambiguation above the recorded project on Windows and Unix', () => {
  const entries = [
    { id: 'a', name: 'app/native/target', original_path: 'C:\\one\\app\\native\\target' },
    { id: 'b', name: 'app/native/target', original_path: '/two/app/native/target' },
  ];
  assert.deepEqual([...vaultLabels(entries).values()], ['one/app/native/target', 'two/app/native/target']);
});

test('the restore dialog snapshots visible, unoccupied IDs and their reviewed volumes', () => {
  const plan = vaultRestorePlan([
    ...builds, { ...builds[0], id: 'blocked', original_occupied: true },
    { ...builds[1], id: 'offline', dev_id: 3 },
  ], volumes);
  assert.deepEqual([...plan.selected.values()], ['A', 'B']);
  assert.deepEqual(plan.ready.map(row => row.volume_key), ['1:a', '2:b']);
  assert.equal(plan.skipped, 2);
  assert.deepEqual([...vaultRestorePlan(builds.slice(1), volumes).selected.values()], ['B']);
  assert.equal(vaultRestorePlan(builds, []).ready.length, 0);
});

test('older versions keep the short label and cannot inflate the default restore count', () => {
  const past = { ...builds[0], id: 'old', quarantined_at: '2026-01-11T12:00:00Z' };
  const recent = { ...builds[0], id: 'new', quarantined_at: '2026-01-13T12:00:00Z' };
  for (const order of [[past, recent], [recent, past]]) {
    const plan = vaultRestorePlan([...order, builds[1]], volumes);
    assert.deepEqual(plan.ready.map(q => q.label), ['A · project/target', 'A · project/target', 'B · project/target']);
    assert.deepEqual([...plan.selected.values()], ['new', 'B']);
    assert.ok(plan.versions.has(past.original_path));
    plan.selected.set(past.original_path, 'old');
    assert.deepEqual([...plan.selected.values()], ['old', 'B']);
    assert.equal(plan.defaults.get(past.original_path), 'new');
  }
});

const rules = [
  { kind: 'tmp', target: 'com.apple.*', builtin: true },
  { kind: 'tmp', target: 'job-*.log', builtin: false },
  { kind: 'env', target: '~/demo', resolved_path: '/home/dev/demo', builtin: false },
];

test('custom rule filters never include system defaults', () => {
  assert.deepEqual(rules.filter(r => matchesRule(r, 'user')), rules.slice(1));
  assert.deepEqual(rules.filter(r => matchesRule(r, 'tmp')), [rules[1]]);
  assert.deepEqual(rules.filter(r => matchesRule(r, 'env')), [rules[2]]);
  assert.deepEqual(rules.filter(r => matchesRule(r, 'builtin')), [rules[0]]);
});

test('rule inputs distinguish paths from name patterns and detect duplicates', () => {
  assert.equal(entryIssue('tmp', ' ', rules), 'missing');
  assert.equal(entryIssue('tmp', '/tmp/name', rules), 'name');
  assert.equal(entryIssue('tmp', 'temp-?*', rules), null);
  assert.equal(entryIssue('tmp', ' com.apple.* ', rules), 'duplicate');
  assert.equal(entryIssue('env', 'foo', rules), 'path');
  assert.equal(entryIssue('env', '/home/dev/demo', rules), 'duplicate');
  assert.equal(entryIssue('env', '~/demo', rules), 'duplicate');
  assert.equal(entryIssue('env', '~/demo/.venv', rules), null);
});

test('archives can be found by source and filtered by saved file count, even with zero-byte files', () => {
  const item = { preserved_count: 1, total_preserved_bytes: 0, source_paths: ['/tmp/test.csv'] };
  assert.ok(matchesArchive(item, 'files'));
  assert.ok(!matchesArchive(item, 'record'));
  assert.ok(matchesArchive({ preserved_count: 0 }, 'record'));
  assert.equal(skippedFiles(item), 0);
  assert.equal(skippedFiles({ ...item, source_file_count: 3 }), 2);
  assert.ok(archiveFields(item).includes('/tmp/test.csv'));
  assert.doesNotThrow(() => archiveFields({}));
});

test('archive defaults to the source name and requests no cleanup preview', () => {
  assert.equal(entryIssue('archive', 'run', rules), 'path');
  assert.equal(entryIssue('archive', '~/demo', rules), null);
  assert.deepEqual(archiveRequest(' ~/demo/run/ ', '', ' test '), {
    name: 'run', from: ['~/demo/run/'], note: 'test', preview_reap: false,
  });
  assert.equal(archiveRequest('~/sample', ' analysis ', '').name, 'analysis');
});
