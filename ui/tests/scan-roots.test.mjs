import assert from 'node:assert/strict';
import { test } from 'node:test';
import { alreadyAdded, isMountCoveredByScanRoots } from '../src/scan-roots.ts';

const entry = (resolved, raw = resolved) => ({ resolved, raw, exists: true, dev_id: 1 });

test('a workspace on a drive is not the entire drive', () => {
  const volume = '/Volumes/Work SSD';
  assert.equal(isMountCoveredByScanRoots(volume, [entry(volume + '/projects')]), false);
  assert.equal(isMountCoveredByScanRoots(volume, [entry('/Volumes/Work')]), false);
  assert.equal(isMountCoveredByScanRoots(volume, [entry(volume + '/')]), true);
  assert.equal(isMountCoveredByScanRoots('/', []), true);
});

test('recognizes stored and full paths, including Windows canonical paths', () => {
  const roots = [entry('/Users/demo/代码', '~/代码'), entry('\\\\?\\D:\\Projects')];
  assert.equal(alreadyAdded('~/代码/', roots), true);
  assert.equal(alreadyAdded('/Users/demo/代码', roots), true);
  assert.equal(alreadyAdded('~/代码/another', roots), false);
  assert.equal(alreadyAdded('d:/projects/', roots), true);
  assert.equal(isMountCoveredByScanRoots('D:\\', roots), false);
  assert.equal(isMountCoveredByScanRoots('D:\\', [entry('\\\\?\\D:\\')]), true);
});
