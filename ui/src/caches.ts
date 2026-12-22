export interface HostCacheView {
  category: string;
  cleanable_bytes: number;
  id: string;
  name: string;
  path: string;
  short_path: string;
  dev_id?: number;
  size_bytes: number;
  cleanable: boolean;
  clean_hint: string;
}

const selective = new Set(['pnpm store prune', 'uv cache prune', 'brew cleanup']);

// Older MCP hosts may send the entire store, or even a read-only inventory.
// Keep occupancy available for the inspector and estimates separate everywhere.
export function cacheInventory(rows: HostCacheView[]) {
  const caches = rows.flatMap((c) => {
    if (c.category === 'shared' && !c.cleanable && c.size_bytes > 0) {
      return [{ ...c, cleanable_bytes: 0 }];
    }
    if (c.category !== 'development' || !c.cleanable || !(c.size_bytes > 0)) return [];
    if (c.clean_hint === 'pnpm store prune' && !/[\\/]v\d+[\\/]?$/.test(c.path)) return [];
    if (c.clean_hint === 'npm cache clean --force' && !/[\\/]_cacache[\\/]?$/.test(c.path)) return [];
    const manual = selective.has(c.clean_hint);
    const cleanable_bytes = manual ? 0 : Math.min(c.cleanable_bytes, c.size_bytes);
    return manual || cleanable_bytes > 0 ? [{ ...c, cleanable_bytes }] : [];
  }).sort((a, b) => b.size_bytes - a.size_bytes);
  // Recompute from supported rows even when connected to an older MCP process.
  return {
    caches,
    cache_occupied_bytes: caches.reduce((sum, c) => sum + c.size_bytes, 0),
    cache_cleanable_bytes: caches.reduce((sum, c) => sum + c.cleanable_bytes, 0),
  };
}

export function isBatchCache(c: HostCacheView) {
  return c.cleanable && c.category === 'development' && c.cleanable_bytes > 0;
}

export function batchCaches(caches: HostCacheView[]) {
  return caches.filter(isBatchCache)
    .map((c) => ({ ...c, size_bytes: c.cleanable_bytes }));
}

export interface CacheResult {
  ok: boolean;
  message?: string;
  freed_bytes?: number;
}

export function measuredFreed(result?: CacheResult) {
  const bytes = result?.freed_bytes;
  return result?.ok && typeof bytes === 'number' && Number.isSafeInteger(bytes) && bytes >= 0
    ? bytes : undefined;
}
