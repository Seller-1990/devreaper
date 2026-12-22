import { test } from 'node:test';
import assert from 'node:assert/strict';
import { formatDuration, formatEnergy, formatPower, latestActivity, processTotal } from '../src/resources.ts';

test('readings distinguish unknown, partial, zero and low power', () => {
  const key = 'cpu_power_watts';
  const rows = [{ [key]: null }];
  assert.equal(processTotal(rows, key, formatPower), '—');
  rows.push({ [key]: .4 }, { [key]: .6 });
  assert.equal(processTotal(rows, key, formatPower), '≥ 1.00 W');
  assert.equal(processTotal([{ [key]: 0 }], key, formatPower), '0 W');
  assert.equal(formatPower(.00003), '<1 mW');
  assert.equal(formatPower(.024), '24 mW');
  assert.equal(formatEnergy(.003), '<0.01 J');
  assert.equal(formatEnergy(1250), '1.25 kJ');
  assert.equal(processTotal([{rss_bytes: 45}, {rss_bytes: 57}], 'rss_bytes', String), '102');
});

test('runtime does not wrap at a day and session activity respects time zones', () => {
  assert.equal(formatDuration(null, true), '—');
  assert.equal(formatDuration(0, true), '0 秒');
  assert.equal(formatDuration(63, false), '1m 3s');
  assert.equal(formatDuration(3661, true), '1 小时 1 分');
  assert.equal(formatDuration(90000, false), '1d 1h');
  assert.equal(latestActivity([]), '');
  assert.equal(latestActivity([
    { updated_at: '2026-02-02T01:00:00Z' },
    { updated_at: 'n/a' },
    { updated_at: '2026-02-02T08:00:00+08:00' },
  ]), '2026-02-02T01:00:00Z');
});
