import test from 'node:test';
import assert from 'node:assert/strict';
import { scanOnVolume, liveOnVolume, selectedVolume, volumeMap, sameVolumes,
  volumePressure, volumeUsage, physicalDriveCount } from '../src/volumes.ts';
import { cleanupCandidates, cleanupPreview, quarantineGroups } from '../src/cleanup.ts';

const primary = { mount_point: '/', dev_id: 1, volume_key: '1:system', is_primary: true };
const drive = { mount_point: '/Volumes/Work', dev_id: 2, volume_key: '2:work' };
const disks = [primary, drive];
const output = (disk, size) => ({ dev_id: disk.dev_id, path: disk.mount_point + '/example/target',
  size_bytes: size, kind: 'rust', has_manifest: true, status: 'rebuildable' });
const scan = { envs: [output(primary, 3), output(drive, 7)], tmp_entries: [], caches: [] };

test('the sidebar and overview default to combined capacity and still allow a single volume', () => {
  const local = { ...primary, total_bytes: 100, available_bytes: 30 };
  const external = { ...drive, total_bytes: 900, available_bytes: 720 };
  const mounts = [local, external];
  const usage = key => volumeUsage(mounts, selectedVolume(mounts, key), 0);
  assert.deepEqual(usage(null), usage('all'));
  assert.equal(usage(primary.volume_key).usedPct, 70);
  assert.equal(usage(drive.volume_key).usedPct, 20);
  assert.deepEqual(usage('all'), { availBytes: 750, totalBytes: 1000, usedBytes: 250, usedPct: 25 });
  assert.equal(volumeUsage([], null, 512).availBytes, 512);
  assert.equal(volumeUsage([local, { ...external, total_bytes: 0 }], null, 0).totalBytes, 0);
  assert.equal(volumeUsage([], { ...local, available_bytes: 101 }, 0).usedPct, 0);
  assert.equal(volumeUsage([], { ...local, available_bytes: 0 }, 0).usedPct, 100);
});

test('a single volume stays selected and a missing volume falls back to the system disk', () => {
  assert.equal(selectedVolume([], null), null);
  assert.equal(selectedVolume([primary], null), primary);
  assert.equal(selectedVolume([primary], 'all'), primary);
  assert.equal(selectedVolume(disks, null), null);
  assert.equal(selectedVolume([drive, primary], 'missing'), primary);
  assert.equal(selectedVolume([drive, primary], primary.volume_key), primary);
});

test('low and critical disk colors respect the configured free-space limits', () => {
  const gib = 1024 ** 3;
  const pressure = free => volumePressure(free, 25.5, 8);
  assert.equal(pressure(25.5 * gib), '');
  assert.equal(pressure(25.5 * gib - 1), 'low');
  assert.equal(pressure(8 * gib), 'low');
  assert.equal(pressure(8 * gib - 1), 'critical');
});

test('a quota shares capacity with its APFS siblings but keeps a separate selection', () => {
  const local = { ...primary, total_bytes: 500, available_bytes: 190,
    capacity: { group: 'apfs:disk3', drives: ['disk0'], total_bytes: 500, available_bytes: 190 } };
  const pool = { group: 'apfs:disk5', drives: ['disk4'], total_bytes: 1000, available_bytes: 920 };
  const data = { ...drive, total_bytes: 1000, available_bytes: 920, capacity: pool };
  const backup = { dev_id: 3, volume_key: '3:backup', mount_point: '/Volumes/Backup',
    total_bytes: 300, available_bytes: 290, capacity: { ...pool, quota_bytes: 300 } };
  for (const volumes of [[local, data, backup], [backup, data, local]]) {
    const usage = key => volumeUsage(volumes, selectedVolume(volumes, key), 0);
    assert.equal(physicalDriveCount(volumes), 2);
    assert.deepEqual(usage(null), usage('all'));
    assert.deepEqual(usage('all'), { totalBytes: 1500, availBytes: 1110, usedBytes: 390, usedPct: 26 });
    assert.equal(usage(backup.volume_key).totalBytes, 300);
    assert.equal(usage(backup.volume_key).availBytes, 290);
    assert.equal(usage(data.volume_key).availBytes, 920);
    assert.equal(Object.keys(volumeMap(volumes)).length, 3);
  }
  const host = { ...scan, envs: [output(data, 7), output(backup, 3)] };
  assert.equal(cleanupCandidates(scanOnVolume(host, backup)).total, 3);
  assert.equal(cleanupCandidates(scanOnVolume(host, data)).total, 7);
  assert.equal(cleanupCandidates(scanOnVolume(host, null)).total, 10);
  assert.equal(quarantineGroups(host.envs.map(e => e.path), host.envs).length, 2);
});

test('equal-sized independent partitions count separately, even on one physical drive', () => {
  const a = { group: 'apfs:disk5', total_bytes: 100, available_bytes: 20, drives: ['disk4'] };
  const b = { ...a, group: 'apfs:disk6' };
  const volumes = [{ ...primary, capacity: a }, { ...drive, capacity: b }];
  assert.equal(volumeUsage(volumes, null, 0).totalBytes, 200);
  assert.equal(physicalDriveCount(volumes), 1);
  assert.equal(physicalDriveCount([...volumes, { ...drive, dev_id: 3 }]), null);
  assert.equal(volumeUsage([{ ...a }, { ...a }], null, 0).totalBytes, 200);
});

test('preview and select-all follow the initial combined view and manual volume choices', () => {
  for (const [key, bytes] of [[null, 10], [primary.volume_key, 3], [drive.volume_key, 7], ['all', 10]]) {
    const disk = selectedVolume(disks, key);
    const visible = scanOnVolume(scan, disk);
    const candidates = cleanupCandidates(visible);
    assert.equal(candidates.total, bytes);
    const preview = cleanupPreview(candidates, 'all');
    const paths = scan.envs.filter(e => !disk || e.dev_id === disk.dev_id).map(e => e.path);
    assert.deepEqual([...preview.selectedEnvs].sort(), paths.sort());
    assert.deepEqual(visible.envs.map(e => e.path), paths);
  }
});

test('temporary data, caches, nested outputs, and totals use the same device', () => {
  const temp = { size_bytes: 6, deletable: true, disposition: 'reclaimable' };
  const cache = { cleanable: true, category: 'development', size_bytes: 20, cleanable_bytes: 5 };
  const scoped = scanOnVolume({
    envs: [...scan.envs, { path: '/app/node_modules', size_bytes: 10, dev_id: 2 },
      { path: '/app/node_modules/.vite', size_bytes: 5, dev_id: 2 }],
    tmp_entries: [{...temp, dev_id: 1}, {...temp, dev_id: 2}, {...temp, dev_id: 0}],
    caches: [{...cache, dev_id: 1}, {...cache, dev_id: 2}],
  }, drive);
  assert.equal(scoped.env_total_bytes, 17);
  assert.equal(scoped.tmp_total_bytes, 6);
  assert.equal(scoped.cache_occupied_bytes, 20);
  assert.equal(scoped.cache_cleanable_bytes, 5);
  assert.equal(cleanupCandidates(scoped).total, 7 + 6 + 5);
});

test('reused device numbers invalidate previews, capacity changes and ordering do not', () => {
  const mounts = volumeMap(disks);
  assert.ok(sameVolumes([{...drive, available_bytes: 512}, primary], mounts));
  assert.ok(!sameVolumes([primary], mounts));
  const replacement = {...drive, volume_key: '2:new'};
  assert.ok(!sameVolumes([primary, replacement], mounts));
  assert.ok(!sameVolumes([primary, {...drive, mount_point: '/Volumes/Other'}], mounts));
  assert.equal(selectedVolume([primary, replacement], drive.volume_key), primary);
  assert.equal(scanOnVolume(scan, primary).envs.length, 1);
});

test('quarantine, project files and growth are scoped without modifying the host ledger', () => {
  const live = { disks, sessions: [{ envs: scan.envs, temps: [{dev_id: 1, path: '/tmp/f'}],
    growth: [{path: '/Volumes/Work/removed'}, {path: '/Volumes/Work2/removed'}] }],
    quarantine_items: [{dev_id: 1, size_bytes: 3}, {dev_id: 2, size_bytes: 9}],
    usage_projects_by_device: {2: 1} };
  const scoped = liveOnVolume(live, drive);
  assert.equal(scoped.quarantine_count, 1);
  assert.equal(scoped.quarantine_bytes, 9);
  assert.equal(scoped.usage_project_count, 1);
  assert.deepEqual(scoped.sessions[0].growth, [{path: '/Volumes/Work/removed'}]);
  assert.equal(scoped.sessions[0].temps.length, 0);
  assert.equal(scoped.sessions[0].envs.length, 1);
  assert.equal(live.quarantine_items.length, 2);
  assert.equal(live.sessions[0].envs.length, 2);
});

test('a cross-volume preview sends each build batch to its own volume', () => {
  const paths = scan.envs.map(e => e.path);
  assert.deepEqual(quarantineGroups(paths, scan.envs), paths.map(p => [p]));
});
