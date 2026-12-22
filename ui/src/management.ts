import type { DiskView } from './volumes.ts';

export interface QuarantineView {
  id: string;
  name: string;
  original_path: string;
  original_occupied?: boolean;
  dev_id?: number;
  size_bytes: number;
  quarantined_at: string;
  expires_at?: string;
}

export interface ArchiveView {
  id: string;
  name: string;
  created_at: string;
  archive_dir: string;
  short_dir: string;
  source_paths?: string[];
  source_file_count?: number;
  total_source_bytes: number;
  total_preserved_bytes: number;
  preserved_count: number;
  note: string;
}

export interface AllowlistEntryView {
  kind: string;
  target: string;
  resolved_path?: string | null;
  exists: boolean;
  matched_count: number;
  builtin: boolean;
}

export type VaultPeriod = 'later' | 'soon' | 'expired' | 'unknown';

export function vaultPeriod(item: QuarantineView, now: number): VaultPeriod {
  const time = Date.parse(item.expires_at ?? '');
  if (!Number.isFinite(time)) return 'unknown';
  if (time <= now) return 'expired';
  return time - now <= 3600000 ? 'soon' : 'later';
}

export function matchesVault(item: QuarantineView, filter: string, now: number) {
  if (filter === 'conflict') return Boolean(item.original_occupied);
  if (filter === 'restorable') return !item.original_occupied;
  return filter === 'all' || vaultPeriod(item, now) === filter;
}

export function canEmptyVault(count: number, items: QuarantineView[], filter: string, query: string) {
  return count > 0 && count === items.length && filter === 'all' && !query.trim();
}

// Names may already contain a project and several directories. Extend from
// the first missing parent, and prefer the volume name over a long shared path.
export function vaultLabels(items: QuarantineView[], disks: DiskView[] = []) {
  const devices = new Map<string, number | undefined>();
  const crossVolume = new Set<string>();
  for (const item of items) {
    if (devices.has(item.name) && devices.get(item.name) !== item.dev_id) crossVolume.add(item.name);
    devices.set(item.name, item.dev_id);
  }
  const names = items.map(item => {
    const disk = crossVolume.has(item.name) && disks.find(d => d.dev_id === item.dev_id);
    const prefix = disk
      ? (disks.some(d => d !== disk && d.name === disk.name) ? disk.mount_point : disk.name) + ' · '
      : '';
    const parts = item.original_path.split(/[\\/]/).filter(Boolean);
    const name = item.name.split(/[\\/]/).filter(Boolean);
    const depth = parts.slice(-name.length).join('/') === name.join('/') ? name.length : 1;
    return { prefix, name: item.name, parents: parts.slice(0, -depth), item };
  });
  // Extend only ambiguous labels. Two versions of one path share a title.
  let changed: boolean;
  do {
    const paths = new Map<string, string | null>();
    for (const { prefix, name, item } of names) {
      const label = prefix + name;
      const path = paths.get(label);
      paths.set(label, path === undefined || path === item.original_path ? item.original_path : null);
    }
    changed = false;
    for (const row of names) {
      if (paths.get(row.prefix + row.name) === null && row.parents.length) {
        row.name = row.parents.pop() + '/' + row.name;
        changed = true;
      }
    }
  } while (changed);
  return new Map(names.map(({ prefix, name, item }) => [item.id, prefix + name]));
}

export function vaultRestorePlan(items: QuarantineView[], disks: DiskView[]) {
  const labels = vaultLabels(items, disks);
  const versions = new Set<string>();
  const latest = new Map<string, QuarantineView>();
  const ready = items.flatMap(item => {
    const key = disks.find(d => d.dev_id === item.dev_id)?.volume_key;
    if (item.original_occupied || !item.dev_id || !key) return [];
    const prior = latest.get(item.original_path);
    if (prior) versions.add(item.original_path);
    if (!prior || Date.parse(item.quarantined_at) > Date.parse(prior.quarantined_at)) {
      latest.set(item.original_path, item);
    }
    return [{ ...item, label: labels.get(item.id)!, volume_key: key }];
  });
  // Exactly one version can be restored to a given destination.
  const defaults = new Map([...latest].map(([path, q]) => [path, q.id]));
  return { ready, versions, defaults, selected: new Map(defaults), skipped: items.length - ready.length };
}

export function matchesRule(rule: AllowlistEntryView, filter: string) {
  if (filter === 'builtin') return rule.builtin;
  if (filter === 'user') return !rule.builtin;
  return filter === 'all' || (!rule.builtin && rule.kind === filter);
}

export function matchesArchive(archive: ArchiveView, filter: string) {
  if (filter === 'files') return archive.preserved_count > 0;
  if (filter === 'record') return archive.preserved_count === 0;
  return true;
}

export function archiveFields(archive: ArchiveView) {
  return [archive.name, archive.short_dir, archive.archive_dir, archive.note, archive.id, ...(archive.source_paths ?? [])];
}

export function skippedFiles(archive: Pick<ArchiveView, 'preserved_count' | 'source_file_count'>) {
  return Math.max(0, (archive.source_file_count ?? archive.preserved_count) - archive.preserved_count);
}

export type EntryMode = 'env' | 'tmp' | 'archive';

export function entryIssue(mode: EntryMode, raw: string, rules: AllowlistEntryView[]) {
  const target = raw.trim();
  if (!target) return 'missing';
  if (mode === 'tmp') {
    if (/[\\/]/.test(target)) return 'name';
  } else if (!/^(?:\/|~[\\/]|[A-Za-z]:[\\/]|\\\\)/.test(target)) {
    return 'path';
  }
  if (mode !== 'archive' && rules.some(r => r.kind === mode && (r.target === target
    || (mode === 'env' && r.resolved_path === target)))) return 'duplicate';
  return null;
}

export function archiveRequest(path: string, title: string, note: string) {
  const source = path.trim();
  return {
    name: title.trim() || source.split(/[\\/]/).filter(Boolean).at(-1) || source,
    from: [source],
    note: note.trim(),
    preview_reap: false,
  };
}
