import { withoutNested, isSuggestedEnv, type HostEnvView, type ScanProcess } from './envs.ts';
import { sumBytes, isSuggestedTemp } from './cleanup.ts';
import type { HostCacheView } from './caches.ts';
import type { SessionView } from './sessions.ts';
import type { QuarantineView } from './management.ts';
import { rootKey } from './scan-roots.ts';

export interface DiskView {
  name: string;
  mount_point: string;
  volume_key?: string;
  dev_id?: number;
  // Space accounting only. Each mounted volume keeps its own identity and quota.
  capacity?: {
    group: string;
    drives: string[];
    total_bytes: number;
    available_bytes: number;
    quota_bytes: number;
  };
  available_bytes: number;
  total_bytes: number;
  used_bytes: number;
  is_primary: boolean;
}

export interface HostTmpView {
  path: string;
  name: string;
  dev_id?: number;
  root_label: string;
  group_key: string;
  size_bytes: number;
  file_count: number;
  modified_at?: string | null;
  disposition: string;
  busy: boolean;
  processes?: ScanProcess[];
  protected: boolean;
  matched_pattern?: string | null;
  deletable: boolean;
  reason: string;
}

export interface HostScanView {
  refresh_required?: boolean;
  volumes?: Record<string, string>;
  scanned_at: string;
  duration_ms: number;
  tmp_total_bytes: number;
  tmp_reclaimable_bytes: number;
  tmp_entries: HostTmpView[];
  env_total_bytes: number;
  env_reclaimable_bytes: number;
  envs: HostEnvView[];
  cache_occupied_bytes: number;
  cache_cleanable_bytes: number;
  caches: HostCacheView[];
}

export function volumeId(d: DiskView) {
  return d.volume_key ?? String(d.dev_id);
}

export function volumeMap(disks: DiskView[]) {
  return Object.fromEntries(disks.map(d => [d.mount_point, volumeId(d)]));
}

export function sameVolumes(disks: DiskView[], volumes: Record<string, string>) {
  return disks.length === Object.keys(volumes).length &&
    disks.every(d => volumes[d.mount_point] === volumeId(d));
}

export function selectedVolume(disks: DiskView[], key: string | null) {
  // A fresh view starts on All. A missing, previously selected volume
  // falls back to the system volume so an unplug cannot widen the scope.
  if ((key === null || key === 'all') && disks.length > 1) return null;
  return disks.find(d => volumeId(d) === key) ?? disks.find(d => d.is_primary) ?? disks[0] ?? null;
}

export function volumePressure(free: number, alertGiB: number, emergencyGiB: number) {
  if (free >= alertGiB * 1024 ** 3) return '';
  return free < emergencyGiB * 1024 ** 3 ? 'critical' : 'low';
}

// Independent partitions on one drive still contribute separate capacities.
// Only report a physical count when every volume has a known backing device.
export function physicalDriveCount(disks: DiskView[]) {
  const drives = new Set<string>();
  for (const disk of disks) {
    if (!disk.capacity?.drives.length) return null;
    for (const drive of disk.capacity.drives) drives.add(drive);
  }
  return drives.size || null;
}

// A quota is a limit on a volume, not extra capacity in its APFS container.
export function volumeUsage(disks: DiskView[], current: DiskView | null, fallbackFree: number) {
  const groups = new Set<string>();
  const scope = current ? [current] : disks.flatMap<Pick<DiskView, 'total_bytes' | 'available_bytes'>>(d => {
    const pool = d.capacity;
    if (!pool?.group) return [d];
    if (groups.has(pool.group)) return [];
    groups.add(pool.group);
    return [pool];
  });
  const totalBytes = scope.every(d => d.total_bytes > 0)
    ? scope.reduce((sum, d) => sum + d.total_bytes, 0) : 0;
  const availBytes = scope.length ? scope.reduce((sum, d) => sum + d.available_bytes, 0) : fallbackFree;
  const usedBytes = Math.max(0, totalBytes - availBytes);
  const usedPct = totalBytes > 0 ? Math.min(100, usedBytes / totalBytes * 100) : 0;
  return { totalBytes, availBytes, usedBytes, usedPct };
}

function belongsTo(d: DiskView, item: { dev_id?: number }) {
  return item.dev_id ? item.dev_id === d.dev_id : item.dev_id === undefined && d.is_primary;
}

// Scope rows before any search, sort, selection or calculation. Never infer
// the primary disk's occupancy by subtracting other drives from host totals.
export function scanOnVolume(scan: HostScanView | null, disk: DiskView | null): HostScanView | null {
  if (!scan || !disk) return scan;
  const envs = scan.envs.filter(e => belongsTo(disk, e));
  const tmp_entries = scan.tmp_entries.filter(t => belongsTo(disk, t));
  const caches = scan.caches.filter(c => belongsTo(disk, c));
  return {
    ...scan, envs, tmp_entries, caches,
    env_total_bytes: sumBytes(withoutNested(envs)),
    env_reclaimable_bytes: sumBytes(withoutNested(envs.filter(isSuggestedEnv))),
    tmp_total_bytes: sumBytes(tmp_entries),
    tmp_reclaimable_bytes: sumBytes(tmp_entries.filter(isSuggestedTemp)),
    cache_occupied_bytes: sumBytes(caches),
    cache_cleanable_bytes: caches.reduce((sum, c) => sum + c.cleanable_bytes, 0),
  };
}

interface Inventory {
  disks?: DiskView[];
  sessions: SessionView[];
  quarantine_items: QuarantineView[];
  usage_projects_by_device?: Record<string, number>;
}

// Only historical records may use path boundaries. Live cleanup eligibility
// always comes from the current scan's device numbers.
export function liveOnVolume<T extends Inventory>(live: T, disk: DiskView | null): T {
  if (!disk) return live;
  const mounts = (live.disks ?? []).filter(d => !d.is_primary)
    .map(d => ({ d, mount: rootKey(d.mount_point) })).sort((a, b) => b.mount.length - a.mount.length);
  const historical = (path: string) => {
    const p = rootKey(path);
    const owner = mounts.find(({mount}) => p === mount || p.startsWith(mount + '/'));
    if (owner) return owner.d === disk;
    return disk.is_primary && !p.startsWith('/Volumes/');
  };
  const quarantine_items = live.quarantine_items.filter(q => belongsTo(disk, q));
  const sessions = live.sessions.map(session => {
    const devices = new Map([...session.envs, ...session.temps].map(e => [e.path, e.dev_id]));
    const matches = ({path}: {path: string}) => {
      const id = devices.get(path);
      return id ? disk.dev_id === id : historical(path);
    };
    const envs = session.envs.filter(matches);
    const temps = session.temps.filter(matches);
    return { ...session, envs, temps, growth: session.growth?.filter(matches),
      live_env_bytes: sumBytes(envs), live_temp_bytes: sumBytes(temps),
      live_env_count: envs.filter(e => e.exists).length, live_temp_count: temps.filter(t => t.exists).length };
  });
  // The Windows drive hash can exceed JavaScript's safe integer range.
  const deviceKey = disk.volume_key?.split(':')[0] ?? String(disk.dev_id);
  return { ...live, sessions, quarantine_items, quarantine_count: quarantine_items.length,
    quarantine_bytes: sumBytes(quarantine_items),
    ...(live.usage_projects_by_device && { usage_project_count: live.usage_projects_by_device[deviceKey] ?? 0 }),
  };
}
