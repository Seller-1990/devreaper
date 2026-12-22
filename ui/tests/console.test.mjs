import test from 'node:test';
import assert from 'node:assert/strict';

// Use the web bootstrap without mounting a page or connecting to a real service.
globalThis.window = { __DEVREAPER_WEB__: { mode: 'web', token: 'fixture' } };
const { ui } = await import('../src/console/store.ts');
const { acceptLive, selectDisk } = await import('../src/console/refresh.ts');
const { stateSignature, volumeArgs } = await import('../src/console/volume.ts');
const { visibleRowKeys } = await import('../src/console/selectors.ts');
const { selectedRestores } = await import('../src/console/types.ts');
const { onFileAction } = await import('../src/events/files.ts');
const { renderSettingsView } = await import('../src/views/settings.ts');
globalThis.document = { getElementById: () => null };

const gib = 1024 ** 3;
const disks = [
  { dev_id: 1, name: 'System', volume_key: '1:sys', mount_point: '/', is_primary: true },
  { dev_id: 2, name: 'Work', volume_key: '2:work', mount_point: '/Volumes/Work', is_primary: false },
].map(d => ({ ...d, total_bytes: 100 * gib, available_bytes: 60 * gib, used_bytes: 40 * gib }));
const live = {
  disks, min_free_gb: 30, sessions: [], quarantine_count: 2, quarantine_bytes: 30,
  quarantine_items: [
    { dev_id: 1, id: 'local', name: 'target', original_path: '/src/target', size_bytes: 10 },
    { dev_id: 2, id: 'other', name: 'target', original_path: '/Volumes/Work/src/target', size_bytes: 20 },
  ],
};

test.beforeEach(() => {
  Object.assign(ui, {
    machine: null, selectedDiskKey: null, checkedPaths: new Set(), activeView: 'vault',
    filterMode: 'all', searchQuery: '', pendingAction: null, busyKey: null,
  });
  acceptLive(live);
});

test('ordinary capacity changes update metrics, but crossing a warning threshold updates the view', () => {
  const signatureAt = free => stateSignature({
    ...live, generated_at: String(free), lowest_free_bytes: free * gib,
    disks: [disks[0], { ...disks[1], available_bytes: free * gib, used_bytes: (100 - free) * gib }],
  });
  assert.equal(signatureAt(59), ui.lastStateSig);
  assert.notEqual(signatureAt(29), ui.lastStateSig);
  assert.notEqual(signatureAt(14), signatureAt(29));
});

test('switching disks resets checks and keeps row visibility and action scope together', () => {
  assert.equal(ui.selectedDiskKey, 'all');
  assert.deepEqual(visibleRowKeys(), ['vault:other', 'vault:local']);
  assert.deepEqual(volumeArgs('other'), { volume_key: '2:work' });
  assert.throws(() => volumeArgs('unknown'));
  ui.checkedPaths.add('/src/target');
  selectDisk('2:work');
  assert.equal(ui.checkedPaths.size, 0);
  assert.deepEqual(visibleRowKeys(), ['vault:other']);
  assert.equal(ui.live.quarantine_bytes, 20);
  assert.deepEqual(volumeArgs(), { volume_key: '2:work' });
  selectDisk('all');
  assert.equal(ui.live.quarantine_bytes, 30);
});

test('batch restore follows search and pins its volume until the dialog closes', () => {
  ui.searchQuery = 'Work/src';
  onFileAction({ dataset: { action: 'ask-purge-q-all' } }, {});
  assert.equal(ui.pendingAction, null);
  onFileAction({ dataset: { action: 'ask-restore-batch' } }, {});
  assert.equal(ui.pendingAction.kind, 'restore-batch');
  assert.deepEqual(selectedRestores(ui.pendingAction).map(item => item.id), ['other']);
  selectDisk('1:sys');
  assert.equal(ui.selectedDiskKey, 'all');
});

test('settings tabs expose their own controls and keep the selected tab in the toolbar', () => {
  for (const [tab, control] of [
    ['general', 'data-action="set-theme"'], ['guard', 'data-key="guard.auto_reap_mode"'],
    ['scan', 'id="project-root-input"'], ['agent', 'data-key="session.auto_archive_tasks"'],
  ]) {
    ui.filterMode = tab;
    const { body, subbar } = renderSettingsView(live);
    assert.ok(subbar.includes('filter-btn active" data-action="set-filter" data-filter="' + tab + '"'));
    assert.ok(body.includes(control), tab);
  }
});
