import assert from 'node:assert/strict';
import { test } from 'node:test';
import { toolResult } from '../src/result.ts';

test('tool errors or empty responses cannot impersonate a successful action or scan', () => {
  for (const value of [undefined, {}, { structuredContent: null }, { structuredContent: {} }]) {
    assert.throws(() => toolResult(value));
  }
  assert.throws(() => toolResult({isError: true, structuredContent: {ok: false, message: 'locked'}}), /locked/);
  assert.throws(() => toolResult({isError: true, content: [{text: 'timeout'}]}), /timeout/);
  const snapshot = {sessions: [], disks: []};
  assert.equal(toolResult({structuredContent: snapshot}), snapshot);
  assert.equal(toolResult({structuredContent: {ok: true, freed_bytes: 0}}).freed_bytes, 0);
});
