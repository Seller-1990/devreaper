import { selectedVolume, volumePressure, volumeUsage, type HostScanView } from '../volumes.ts';
import { fmtBytesCompact, tr } from './format.ts';
import { ui } from './store.ts';
import type { LiveState } from './types.ts';

export function stateSignature(sc: LiveState): string {
  // Ordinary capacity changes update only the numbers and gauges. A warning
  // transition can add a settings link or an alert on an unselected drive.
  const { generated_at, lowest_free_bytes, disks, ...rest } = sc;
  const volumes = disks?.map(({ available_bytes, used_bytes, capacity, ...volume }) => ({
    ...volume, pressure: diskPressure(sc, available_bytes),
    capacity: capacity && { ...capacity, available_bytes: undefined },
  }));
  return JSON.stringify({ ...rest, volumes });
}

export type ActiveDiskInfo = ReturnType<typeof activeDiskInfo>;

export function diskPressure(st: LiveState, free: number) {
  return volumePressure(free, st.min_free_gb ?? 30, st.settings?.quarantine_emergency_free_gb ?? 15);
}

export function freeSpaceLabel(bytes: number) {
  return `${fmtBytesCompact(bytes)} ${tr('可用', 'free')}`;
}

export function activeDiskInfo(st: LiveState) {
  const all = st.disks ?? [];
  const current = selectedVolume(all, ui.selectedDiskKey);
  const combined = !current && all.length > 1;
  const usage = volumeUsage(all, current, st.lowest_free_bytes);
  return {
    ...usage, all, current,
    name: combined ? tr('全部磁盘', 'All volumes') : current?.name ?? st.primary_disk_name,
    mountPoint: combined ? '' : current?.mount_point ?? '/',
    isPrimary: !combined && (current?.is_primary ?? true),
    // Warn about individual drives, never the sum of their free space.
    pressure: combined ? '' : diskPressure(st, usage.availBytes),
    lowOtherDisks: all.filter(d => d !== current && diskPressure(st, d.available_bytes)),
  };
}

export function diskCategoryBreakdown(
  st: LiveState,
  scan: HostScanView | null,
): {
  envBytes: number;
  envCount: number;
  runningEnvs: number;
  tmpBytes: number;
  tmpCount: number;
  safeTmpBytes: number;
  cacheBytes: number;
  cacheCount: number;
  cacheEstimate: number;
  unestimatedCaches: number;
  vaultBytes: number;
  vaultCount: number;
} {
  const vaultBytes = st.quarantine_bytes;
  const vaultCount = st.quarantine_count;

  if (!scan) {
    return {
      envBytes: 0,
      envCount: 0,
      runningEnvs: 0,
      tmpBytes: 0,
      tmpCount: 0,
      safeTmpBytes: 0,
      cacheBytes: 0,
      cacheCount: 0,
      cacheEstimate: 0,
      unestimatedCaches: 0,
      vaultBytes,
      vaultCount,
    };
  }

  const { envs, tmp_entries: tmps, caches, env_total_bytes: envBytes, tmp_total_bytes: tmpBytes } = scan;
  const cacheBytes = caches.reduce((sum, c) => sum + c.size_bytes, 0);
  const cacheEstimate = caches.reduce((sum, c) => sum + c.cleanable_bytes, 0);

  return {
    envBytes,
    envCount: envs.length,
    runningEnvs: envs.filter((e) => e.status === 'running').length,
    tmpBytes,
    tmpCount: tmps.length,
    safeTmpBytes: tmps
      .filter((t) => t.disposition === 'reclaimable' && !t.busy && !t.protected && t.deletable)
      .reduce((s, x) => s + x.size_bytes, 0),
    cacheBytes,
    cacheCount: caches.length,
    cacheEstimate,
    unestimatedCaches: caches.filter(c => c.cleanable && !c.cleanable_bytes).length,
    vaultBytes,
    vaultCount,
  };
}

// Even in All volumes, pin each file action to its reviewed device. Only
// an explicit whole-vault purge uses the complete set of confirmed IDs.
export function volumeArgs(target?: string) {
  const disks = ui.live?.disks ?? [];
  let disk = selectedVolume(disks, ui.selectedDiskKey);
  if (!disk && target) {
    const dev = ui.hostScan?.envs.find(e => e.path === target)?.dev_id
      ?? ui.hostScan?.tmp_entries.find(t => t.path === target)?.dev_id
      ?? ui.hostScan?.caches.find(c => c.id === target)?.dev_id
      ?? ui.live?.quarantine_items.find(q => q.id === target)?.dev_id;
    disk = disks.find(d => d.dev_id === dev) ?? null;
    if (!disk && disks.some(d => d.volume_key)) throw new Error(tr('无法确认磁盘，请重新扫描。', 'Cannot verify volume. Rescan first.'));
  }
  return disk?.volume_key ? { volume_key: disk.volume_key } : {};
}

export function scopeLabel() {
  return ui.live && (ui.live.disks?.length ?? 0) > 1 ? ' · ' + activeDiskInfo(ui.live).name : '';
}
