import { batchCaches, isBatchCache, type HostCacheView } from './caches.ts';
import { canQuarantineEnv, isSuggestedEnv, withoutNested, type HostEnvView } from './envs.ts';
import type { UsageGroup } from './sessions.ts';

export type CleanupScope = 'all' | 'tmp' | 'envs' | 'caches';

interface TempItem {
  path: string;
  disposition: string;
  size_bytes: number;
  deletable: boolean;
  protected: boolean;
  busy: boolean;
}

export function canQuarantineTemp(t: TempItem) {
  return t.deletable && !t.protected && !t.busy;
}

export function isSuggestedTemp(t: TempItem) {
  return t.disposition === 'reclaimable' && canQuarantineTemp(t);
}

// Classify original scan rows, before the preview drops nested paths or
// replaces cache occupancy with estimated savings.
export type CleanupTier = 'cleanable' | 'review' | 'keep';

export function tempTier(t: TempItem): CleanupTier {
  return isSuggestedTemp(t) ? 'cleanable' : canQuarantineTemp(t) ? 'review' : 'keep';
}

export function envTier(e: HostEnvView): CleanupTier {
  return isSuggestedEnv(e) ? 'cleanable' : canQuarantineEnv(e) ? 'review' : 'keep';
}

export function cacheTier(c: HostCacheView): CleanupTier {
  return isBatchCache(c) ? 'cleanable' : c.cleanable && c.category === 'development' ? 'review' : 'keep';
}

const priority = { cleanable: 0, review: 1, keep: 2 };
export function cleanupOrder<T extends { size_bytes: number }>(
  a: T, b: T, tier: (row: T) => CleanupTier, ascending = true,
) {
  const diff = priority[tier(a)] - priority[tier(b)];
  return (ascending ? diff : -diff) || b.size_bytes - a.size_bytes;
}

export function sumBytes(items: { size_bytes: number }[]) {
  return items.reduce((sum, item) => sum + item.size_bytes, 0);
}

// Preserve the confirmed order and exact selection. Dependencies and temp
// items retain their individual operations and backup policies.
export function quarantineGroups(paths: string[], envs: HostEnvView[]) {
  const builds = new Map(envs.filter(e => e.status === 'rebuildable' && isSuggestedEnv(e)).map(e => [e.path, e.dev_id]));
  const groups: string[][] = [];
  let group: string[] = [];
  for (const path of paths) {
    if (!builds.has(path)) {
      groups.push([path]);
      group = [];
    } else {
      if (group.length === 32 || builds.get(group[0]) !== builds.get(path)) group = [];
      if (!group.length) groups.push(group);
      group.push(path);
    }
  }
  return groups;
}

export function cleanupCandidates<T extends TempItem>(
  scan: { tmp_entries: T[]; envs: HostEnvView[]; caches: HostCacheView[] } | null,
) {
  const bySize = (a: { size_bytes: number }, b: { size_bytes: number }) => b.size_bytes - a.size_bytes;
  const tmp = scan?.tmp_entries.filter(isSuggestedTemp).sort(bySize) ?? [];
  const envs = withoutNested(scan?.envs.filter(isSuggestedEnv) ?? []).sort(bySize);
  const caches = batchCaches(scan?.caches ?? []).sort(bySize);
  return { tmp, envs, caches, total: sumBytes(tmp) + sumBytes(envs) + sumBytes(caches) };
}

// A project's preview can only narrow a verified host list. Never infer
// membership from path prefixes, which miss temp files and nested projects.
export function projectCandidates<T extends TempItem>(
  candidates: ReturnType<typeof cleanupCandidates<T>>,
  project: Pick<UsageGroup, 'key' | 'cleanPaths' | 'exclusivePaths'>,
  visible?: ReadonlySet<string>,
) {
  const include = ({path}: {path: string}) => project.key !== 'shared'
    && project.exclusivePaths.has(path) && project.cleanPaths.has(path)
    && (!visible || visible.has(path));
  const envs = candidates.envs.filter(include);
  const seen = new Set(envs.map(e => e.path));
  const tmp = candidates.tmp.filter(t => include(t) && !seen.has(t.path));
  return { tmp, envs, caches: [], total: sumBytes(tmp) + sumBytes(envs) };
}

export type FileState = 'checking' | 'removed' | 'protected' | 'shared' | 'eligible' |
  'running' | 'active' | 'read_only' | 'cooling' | 'latest' | 'unverified';

export function projectFileStates(scan: { envs: HostEnvView[]; tmp_entries: TempItem[] } | null) {
  const reasons = new Map<string, FileState>();
  for (const t of scan?.tmp_entries ?? []) {
    reasons.set(t.path, t.protected || t.disposition.startsWith('protected_') ? 'protected'
      : t.busy || t.disposition === 'locked_by_process' ? 'running'
      : t.disposition === 'keep_latest' ? 'latest'
      : t.disposition === 'cooling_down' ? 'cooling' : 'unverified');
  }
  for (const e of scan?.envs ?? []) {
    reasons.set(e.path, e.protected ? 'protected' : e.status === 'read_only' ? 'read_only'
      : e.locked || e.status === 'running' ? 'running'
      : e.status === 'active' ? 'active' : 'unverified');
  }
  return (row: UsageGroup, path: string): FileState => {
    if (row.key !== 'shared' && row.sharedPaths.has(path)) return 'shared';
    if (!scan) return 'checking';
    if (row.cleanPaths.has(path)) return 'eligible';
    return reasons.get(path) ?? 'unverified';
  };
}

// A preview is a fixed list. A scan finishing in the background must not
// change the scope or the selected paths while the user is reviewing them.
export function cleanupPreview<T extends TempItem>(
  candidates: ReturnType<typeof cleanupCandidates<T>>, scope: CleanupScope,
) {
  const tmp = scope === 'all' || scope === 'tmp' ? candidates.tmp : [];
  const envs = scope === 'all' || scope === 'envs' ? candidates.envs : [];
  const caches = scope === 'all' || scope === 'caches' ? candidates.caches : [];
  return {
    scope,
    candidates: { tmp, envs, caches },
    selectedTmp: new Set(tmp.map(t => t.path)),
    selectedEnvs: new Set(envs.map(e => e.path)),
    // Official cache commands cannot be undone. Leave them opt-in globally.
    selectedCaches: new Set(scope === 'caches' ? caches.map(c => c.id) : []),
  };
}
