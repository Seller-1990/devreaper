import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cacheInventory, batchCaches, measuredFreed } from '../src/caches.ts';

const row = (clean_hint, path, size_bytes, cleanable_bytes = size_bytes) => ({
  category: 'development', cleanable: true, clean_hint, path, size_bytes, cleanable_bytes,
});

test('legacy parent paths and read-only disks do not appear as actionable caches', () => {
  const scan = cacheInventory([
    row('pnpm store prune', '/store', 815),
    row('npm cache clean --force', '/home/.npm', 19),
    { ...row('docker', '/vm', 19210), category: 'container' },
    { ...row('foo', '/readonly', 20), cleanable: false },
  ]);
  assert.deepEqual(scan, { caches: [], cache_occupied_bytes: 0, cache_cleanable_bytes: 0 });
});

test('selective prunes stay manual and never inflate estimates or batch defaults', () => {
  const scan = cacheInventory([
    row('pnpm store prune', '/store/v11', 815, 0),
    row('pnpm store prune', 'C:\\store\\v3', 345),
    row('uv cache prune', '/uv', 2100),
    row('brew cleanup', '/brew', 780),
    row('npm cache clean --force', '/npm/_cacache', 50, 42),
    row('go clean -cache', '/go', 100, 150),
  ]);
  assert.equal(scan.caches.length, 6);
  assert.equal(scan.cache_occupied_bytes, 4190);
  assert.equal(scan.cache_cleanable_bytes, 142);
  assert.equal(scan.caches[0].path, '/uv');
  assert.deepEqual(batchCaches(scan.caches).map(c => c.size_bytes), [100, 42]);
  assert.equal(scan.caches.find(c => c.path === '/npm/_cacache').size_bytes, 50);
});

test('a prune-only cache stays visible with its on-disk size and no batch estimate', () => {
  const scan = cacheInventory([row('uv cache prune', '/uv', 2583429120, 0)]);
  assert.equal(scan.caches.length, 1);
  assert.equal(scan.cache_occupied_bytes, 2583429120);
  assert.equal(scan.cache_cleanable_bytes, 0);
  assert.deepEqual(batchCaches(scan.caches), []);
});

test('shared package repositories count toward disk usage without cleanup actions or savings', () => {
  const shared = {...row('local repository','/home/.m2/repository',512),category:'shared',cleanable:false};
  const scan = cacheInventory([shared,row('go clean -cache','/go',32)]);
  assert.deepEqual([scan.cache_occupied_bytes,scan.cache_cleanable_bytes],[544,32]);
  assert.equal(scan.caches[0].cleanable_bytes,0);
  assert.deepEqual(batchCaches(scan.caches).map(c=>c.path),['/go']);
  assert.deepEqual(batchCaches([shared,{...shared,cleanable:true}]),[]);
});

test('only measured deltas count toward results, including a real zero', () => {
  assert.equal(measuredFreed({ ok: true, freed_bytes: 0 }), 0);
  assert.equal(measuredFreed({ ok: true, freed_bytes: 21 }), 21);
  for (const result of [undefined, { ok: true }, { ok: false, freed_bytes: 125 }, { ok: true, freed_bytes: -1 }]) {
    assert.equal(measuredFreed(result), undefined);
  }
});
