export interface ScanProcess {
  pid: number;
  name: string;
}

export interface HostEnvView {
  path: string;
  short_path: string;
  name: string;
  dev_id?: number;
  kind: string;
  project_name: string;
  size_bytes: number;
  status: string;
  status_reason?: string | null;
  locked: boolean;
  processes?: ScanProcess[];
  protected: boolean;
  has_manifest: boolean;
  manifest_summary: string;
}

// Older hosts used "orphan". Rust serializes OrphanOrBroken in snake case.
export function isOrphan(status: string) {
  return status === 'orphan_or_broken' || status === 'orphan';
}

export function canQuarantineEnv(e: HostEnvView) {
  return !e.protected && !e.locked && e.status !== 'running' && e.status !== 'read_only';
}

export function viteParent(path: string) {
  if (!/[\\/]node_modules[\\/]\.vite(?:-temp)?$/.test(path)) return undefined;
  return path.slice(0, Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')));
}

// node_modules includes the cache in its own measurement. A cache selected
// without its parent is still an independent, reversible operation.
export function withoutNested<T extends { path: string }>(items: T[]) {
  const paths = new Set(items.map(e => e.path));
  return items.filter(e => {
    const parent = viteParent(e.path);
    return !parent || !paths.has(parent);
  });
}

// Mirrors EnvKind::is_build_artifact and short_label from the host.
const buildKinds = new Set(['rust', 'java', 'web', 'cmake', 'make', 'dotnet', 'dart',
  'swift', 'xcode', 'vite', 'py-cache']);
export function isBuildOutput(e: {kind: string}) {
  return buildKinds.has(e.kind);
}

export function isSuggestedEnv(e: HostEnvView) {
  if (!canQuarantineEnv(e)) return false;
  // The host checks project processes and the exact manifest/output pair.
  // A recently used dependency directory can also have a manifest.
  if (e.status === 'rebuildable') {
    return e.has_manifest && isBuildOutput(e);
  }
  return e.status === 'stale' || isOrphan(e.status);
}

export function needsEnvReview(e: HostEnvView) {
  return canQuarantineEnv(e) && e.status === 'active';
}

export function envReview(envs: HostEnvView[]) {
  const items = envs.filter(needsEnvReview);
  return { count: items.length, bytes: items.reduce((sum, e) => sum + e.size_bytes, 0) };
}
