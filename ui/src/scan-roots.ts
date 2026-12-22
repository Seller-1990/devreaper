export interface ProjectRootView {
  raw: string;
  resolved: string;
  exists: boolean;
  dev_id: number;
}

// Display-only comparison. The host still canonicalizes and validates on save.
export function rootKey(path: string): string {
  const windows = /^(?:[a-z]:[\\/]|\\\\)/i.test(path);
  const value = windows ? path.replace(/^\\\\\?\\/, '').replaceAll('\\', '/').toLowerCase() : path;
  return value.replace(/\/+$/, '') || '/';
}

export function alreadyAdded(path: string, roots: ProjectRootView[]): boolean {
  const key = rootKey(path);
  return roots.some(r => rootKey(r.raw) === key || rootKey(r.resolved) === key);
}

// Scanning one folder on a volume still leaves the rest available to add.
export function isMountCoveredByScanRoots(mount: string, roots: ProjectRootView[]): boolean {
  const volume = rootKey(mount);
  return volume === '/' || roots.some(({ resolved }) => {
    const root = rootKey(resolved);
    return root === volume || volume.startsWith(root + '/');
  });
}
