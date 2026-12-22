import { test } from 'node:test';
import assert from 'node:assert/strict';
import { canQuarantineEnv, envReview, isBuildOutput, isOrphan, isSuggestedEnv, needsEnvReview, withoutNested } from '../src/envs.ts';

test('nested caches are counted once regardless of selection order', () => {
  for (const sep of ['/', '\\']) {
    const parent = { path: ['app', 'node_modules'].join(sep) };
    const nested = { path: parent.path + sep + '.vite' };
    const sibling = { path: parent.path + sep + '.vite-temp' };
    const standalone = { path: 'app' + sep + '.vite' };
    assert.deepEqual(withoutNested([nested, parent, sibling, standalone]), [parent, standalone]);
    assert.deepEqual(withoutNested([nested, sibling]), [nested, sibling]);
  }
});

const env = (status, size_bytes, extra = {}) => ({ status, size_bytes, locked: false, protected: false, ...extra });

test('the Rust orphan status and legacy spelling both qualify for Smart Clean', () => {
  const rows = [env('stale', 11), env('orphan_or_broken', 13), env('orphan', 17)];
  assert.deepEqual(rows.filter(isSuggestedEnv), rows);
  assert.deepEqual(rows.filter(row => isOrphan(row.status)), rows.slice(1));
  assert.deepEqual(envReview(rows), { count: 0, bytes: 0 });
});

test('active projects have their own review list and are never preselected', () => {
  const rows = [env('active', 110), env('active', 210), env('running', 80, { locked: true })];
  assert.deepEqual(envReview(rows), { count: 2, bytes: 320 });
  assert.deepEqual(rows.filter(needsEnvReview), rows.slice(0, 2));
  assert.deepEqual(rows.filter(isSuggestedEnv), []);
});

test('locked, protected and unknown items stay out of both totals', () => {
  const rows = [env('running', 50), env('unknown', 20)];
  for (const status of ['active', 'orphan_or_broken', 'stale']) {
    rows.push(env(status, 18, { locked: true }), env(status, 12, { protected: true }));
  }
  assert.deepEqual(rows.filter(isSuggestedEnv), []);
  assert.deepEqual(rows.filter(needsEnvReview), []);
});

test('small orphan builds still contribute when large active projects come first', () => {
  const rows = Array.from({ length: 150 }, () => env('active', 10));
  rows.push(env('orphan_or_broken', 1));
  assert.deepEqual(envReview(rows), { count: 150, bytes: 1500 });
  assert.equal(rows.filter(isSuggestedEnv)[0].size_bytes, 1);
});

test('idle build outputs count once and stay out of manual review', () => {
  const builds = ['rust', 'java', 'web'].map(kind => env('rebuildable', 10, { kind, has_manifest: true }));
  const dependencies = ['node', 'uv', 'venv', 'pods', 'php', 'ruby'].map(kind => env('active', 20, { kind, has_manifest: true }));
  const rows = [...builds, ...dependencies];
  assert.deepEqual(rows.filter(isSuggestedEnv), builds);
  assert.deepEqual(rows.filter(needsEnvReview), dependencies);
  assert.equal(rows.filter(isSuggestedEnv).reduce((sum, e) => sum + e.size_bytes, 0), 30);
});

test('a manifest alone, malformed build data or a lock cannot enable Smart Clean', () => {
  const valid = env('rebuildable', 10, { kind: 'rust', has_manifest: true });
  for (const override of [{status:'active'}, {status:'running'}, {locked:true}, {protected:true}, {has_manifest:false}, {kind:'node'}, {kind:'uv'}]) {
    assert.equal(isSuggestedEnv({...valid, ...override}), false);
  }
});

test('only verified and idle project outputs enable Smart Clean and selection', () => {
  for (const kind of ['cmake','make','dotnet','dart','swift','xcode','vite','py-cache']) {
    const valid = env('rebuildable', 15, {kind, has_manifest:true});
    assert.equal(isBuildOutput(valid), true);
    assert.equal(isSuggestedEnv(valid), true);
    for (const flags of [{locked:true}, {protected:true}, {status:'running'}, {status:'read_only'}]) {
      const blocked = {...valid, ...flags};
      assert.equal(canQuarantineEnv(blocked), false);
      assert.equal(isSuggestedEnv(blocked), false);
      assert.equal(needsEnvReview(blocked), false);
    }
    assert.equal(isSuggestedEnv({...valid,has_manifest:false}),false);
  }
});
