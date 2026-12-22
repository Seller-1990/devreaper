import type { HostCacheView } from '../caches.ts';
import { cacheTier, envTier, isSuggestedTemp, sumBytes, tempTier } from '../cleanup.ts';
import { isSuggestedEnv, viteParent, withoutNested, type HostEnvView } from '../envs.ts';
import { icons } from '../icons.ts';
import type { HostScanView, HostTmpView } from '../volumes.ts';
import { esc, fmtBytes, retentionHours, shortDateTime, tr } from '../console/format.ts';
import { allowlistKey, filteredCaches, filteredEnvs, filteredTmpEntries } from '../console/selectors.ts';
import { ui } from '../console/store.ts';
import type { CleanupView, LiveState } from '../console/types.ts';
import {
  decisionBadge, envReason, formatEnvDisplayName, renderInlinePathBar, renderPathBlock,
  renderScanProcesses, tempReason,
} from './controls.ts';
import {
  renderAllowlistInspectorBody, renderArchiveInspectorBody, renderVaultInspectorBody,
} from './management.ts';
import { renderLinkedInspector } from './session-details.ts';

function cleanupAdvice(item: HostEnvView | HostTmpView) {
  if (item.protected) return tr('已加入保护白名单，清理时会跳过。', 'On the allowlist. Cleanup skips this item.');
  if ('kind' in item) {
    if (item.status === 'read_only') return tr('这里只统计占用。请在对应工具里管理这些文件。', 'Usage only. Manage these files in the original tool.');
    if (item.locked || item.status === 'running') return tr('项目正在运行。退出相关程序后重新扫描。', 'This project is in use. Stop the related process and rescan.');
    if (!isSuggestedEnv(item)) return item.status === 'active'
      ? tr('这个环境近期用过。一键清理会跳过它，确认不再需要后可手动隔离。', 'Recently used. Smart Clean skips it. Quarantine manually only if no longer needed.')
      : tr('无法确认能否重建。隔离前请先核对依赖和备份。', 'Rebuilding may be difficult. Check dependencies and backups before quarantining.');
    if (item.status === 'rebuildable') return tr('构建时会重新生成这些文件。下次构建可能稍慢。', 'The next build regenerates these files and may take longer.');
    return item.status === 'stale'
      ? tr('这个环境已长期闲置。隔离后再次使用时可能需要重装依赖。', 'Long unused. You may need to reinstall dependencies after quarantine.')
      : tr('环境已损坏或找不到原项目。隔离后仍可从隔离仓还原。', 'The environment is broken or its project is missing. Quarantine is reversible.');
  }
  if (item.busy || item.disposition === 'locked_by_process') return tr('程序正在使用这些文件。退出相关程序后重新扫描。', 'A process is using these files. Close it and rescan.');
  if (item.disposition === 'keep_latest') return tr('属于最近保留的几批文件，一键清理会跳过。确认任务结束后可手动隔离。', 'Among the latest files kept for this task. Smart Clean skips them. Review before quarantining.');
  if (item.disposition === 'cooling_down') return tr('文件刚更新，任务可能还没结束。建议稍后再扫描。', 'Recently modified. The task may still be running. Rescan later.');
  return isSuggestedTemp(item) ? tr('已过保留期，未检测到程序占用。可以先移入隔离仓。', 'No longer recent or in use. You can quarantine these files.')
    : tr('该目录受保护，清理时会跳过。', 'Protected. Cleanup skips this directory.');
}

export function renderFileInspector(item: HostEnvView | HostTmpView, inline: boolean) {
  const env = 'kind' in item;
  const view = env ? 'envs' : 'tmp';
  const target = env ? 'env' : 'tmp';
  const tier = env ? envTier(item) : tempTier(item);
  const reason = env ? envReason(item) : tempReason(item);
  const label = env ? item.kind : tr('临时目录', 'Temp directory');
  const name = env ? formatEnvDisplayName(item) : item.name;
  const path = esc(item.path);
  const pattern = env ? item.path : item.matched_pattern || item.name;
  const attrs = `data-path="${path}" data-name="${esc(item.name)}" data-size="${item.size_bytes}"`;
  const disabled = ui.busyKey ? 'disabled' : '';
  const action = tier === 'keep' ? '' : `<button class="btn btn-grow ${tier === 'cleanable' ? 'btn-ok' : 'btn-warn'}"
    ${disabled} data-action="ask-q-${target}" ${attrs}>${icons.vault(13)}
    ${tr(`移入 ${retentionHours(ui.live)}h 隔离仓`, `Quarantine for ${retentionHours(ui.live)}h`)}</button>`;
  const protect = `<button class="btn" ${disabled} data-action="protect-${target}" ${env ? `data-path="${path}"` : `data-pattern="${esc(pattern)}"`}>
    ${item.protected ? icons.shieldCheck(12) : icons.shield(12)}
    ${item.protected ? tr('移出保护', 'Unprotect') : tr('保护', 'Protect')}</button>`;
  const field = (key: string, value: string) => `<div class="kv-row"><span class="kv-k">${esc(key)}</span><span class="kv-v">${esc(value)}</span></div>`;
  const metadata = env ? [
    field(tr('所属项目', 'Project'), item.project_name),
    field(tr('环境类型', 'Kind'), item.kind),
    field(tr('扫描结果', 'Status'), reason),
    field(tr('重建清单', 'Manifest'), item.manifest_summary || (item.has_manifest ? tr('有清单', 'Present') : tr('未找到', 'Missing'))),
  ] : [
    field(tr('来源目录', 'Root'), item.root_label),
    field(tr('任务前缀', 'Group'), item.group_key),
    field(tr('文件数量', 'Files'), item.file_count.toLocaleString()),
    field(tr('最后修改', 'Modified'), item.modified_at ? shortDateTime(item.modified_at) : '—'),
  ];
  if (item.protected) metadata.push(field(tr('保护规则', 'Protection rule'), pattern));
  const diagnostic = env ? item.status_reason : item.reason;
  const more = `<details class="cleanup-details" data-ui-key="diagnostic-${target}-${path}">
    <summary>${tr('扫描详情与更多操作', 'Details and more actions')}</summary>
    <div class="kv-list">${metadata.join('')}</div>
    ${diagnostic ? `<div class="insp-note">${esc(diagnostic)}</div>` : ''}
    ${tier === 'keep' ? '' : `<button class="btn-danger-link" ${disabled} data-action="ask-purge-${target}" ${attrs}>
      ${icons.trash(12)}${tr('跳过隔离仓并永久删除…', 'Delete permanently…')}</button>`}
  </details>`;
  const advice = `<div class="decision-help">${esc(cleanupAdvice(item))}
    ${env && viteParent(item.path) ? tr('占用已计入 node_modules。', 'Included in the node_modules total.') : ''}
    ${env && !item.has_manifest && !item.locked ? tr('未找到依赖清单。', 'No dependency manifest found.') : ''}
    ${renderScanProcesses(item)}
  </div>`;
  const actions = `<div class="insp-primary-row">${action}${protect}</div>`;
  if (inline) return `<div class="inline-detail-inner">${advice}${actions}${renderInlinePathBar(item.path)}${more}</div>`;
  return `<div class="insp-head">
    <div class="insp-eyebrow">${esc(label)}${decisionBadge(tier, view, reason)}</div>
    <div class="insp-title">${esc(name)}</div>
    <div class="insp-size-big">${fmtBytes(item.size_bytes)}</div>
    ${advice}
    ${actions}
  </div>${renderPathBlock(item.path)}${more}`;
}

export function cachePolicy(hint?: string) {
  switch (hint) {
    case 'pnpm store prune':
      return tr('仅清理当前版本存储中未被引用的包。', 'Only unreferenced packages in the active store are pruned.');
    case 'uv cache prune':
      return tr('由 uv 判断哪些缓存已失效或不再使用。', 'uv decides which entries are outdated or unused.');
    case 'brew cleanup':
      return tr('Homebrew 也可能移除旧版软件。仅统计下载缓存的变化。', 'Homebrew may also remove old software versions. Only download cache changes are measured.');
    case 'conda clean --tarballs --yes':
      return tr('只清理下载的压缩包，保留已解压的依赖。', 'Only downloaded archives are included. Extracted packages are kept.');
    case 'go clean -modcache':
      return tr('清理整个模块缓存，包含下载包和已解压的模块。', 'Clears the entire module cache, including downloads and extracted modules.');
    default:
      return '';
  }
}

export function cacheEstimateLabel(c: HostCacheView) {
  if (!c.cleanable) return tr('仅统计', 'Inventory only');
  return c.cleanable_bytes > 0 ? fmtBytes(c.cleanable_bytes) : tr('清理后确定', 'After cleanup');
}

export function cleanupSummary(view: CleanupView, scan: HostScanView, suggestions: { size_bytes: number }[]) {
  const filtered = ui.filterMode !== 'all' || ui.searchQuery.trim();
  const rows: { path: string; size_bytes: number }[] = !filtered
    ? view === 'tmp' ? scan.tmp_entries : scan[view]
    : view === 'tmp' ? filteredTmpEntries() : view === 'envs' ? filteredEnvs() : filteredCaches();
  const usage = filtered ? sumBytes(view === 'envs' ? withoutNested(rows) : rows)
    : view === 'tmp' ? scan.tmp_total_bytes : view === 'envs' ? scan.env_total_bytes : scan.cache_occupied_bytes;
  const occupied = `<strong>${fmtBytes(usage)}</strong>`;
  const summary = tr(`${rows.length} 项 · 实际占用 ${occupied}`, `${rows.length} items · ${occupied} on disk`);
  if (!rows.length) return tr('没有匹配的项目', 'No matching items');
  if (!suggestions.length) {
    if (ui.filterMode === 'review') return summary + (view === 'caches'
      ? tr(' · 清理后确定释放量', ' · Savings measured after cleanup')
      : tr(' · 确认后可手动隔离', ' · Review before quarantining'));
    if (ui.filterMode === 'keep') return summary + tr(' · 不参与清理', ' · Excluded from cleanup');
    return summary + tr(' · 暂无可一键清理项', ' · No Smart Clean items');
  }
  const value = `<strong class="cache-known">${fmtBytes(sumBytes(suggestions))}</strong>`;
  return summary + (view === 'caches'
    ? tr(` · 预计可释放 ${value}`, ` · Estimated savings ${value}`)
    : tr(` · 可清理 ${value}`, ` · Cleanable ${value}`));
}

function renderCacheInspectorEstimate(c: HostCacheView) {
  return `<div class="cache-detail-estimate"><span>${tr('预计可释放', 'Estimated savings')}</span>
    <strong class="${c.cleanable_bytes ? 'cache-known' : ''}">${cacheEstimateLabel(c)}</strong></div>`;
}

export function renderCacheInspectorBody(c: HostCacheView, inline = false): string {
  const tier = cacheTier(c);
  const policy = tier === 'keep'
    ? tr('这些依赖可能由多个项目共用，或包含未发布的本地包。这里只统计占用。', 'Shared or unpublished packages may be stored here. Usage only.')
    : cachePolicy(c.clean_hint);
  const note = tier === 'keep' ? '' : tr('确认后直接清理，无法从隔离仓还原。', 'Cleanup bypasses quarantine and cannot be undone.');
  const advice = `<div class="decision-help">${esc([policy, note].filter(Boolean).join(' '))}</div>`;
  const estimate = tier === 'keep' ? '' : renderCacheInspectorEstimate(c);
  const action = tier === 'keep' ? '' : `<button class="btn ${tier === 'review' ? 'btn-warn' : 'btn-ok'}" ${ui.busyKey ? 'disabled' : ''}
    data-action="ask-clean-cache" data-id="${esc(c.id)}" data-name="${esc(c.name)}" data-size="${c.cleanable_bytes}" data-hint="${esc(c.clean_hint)}">
    ${icons.clean(12)}${tr('清理这项缓存', 'Clean this cache')}</button>`;
  const command = tier === 'keep' ? '' : `<div class="insp-note mono">${esc(c.clean_hint)}</div>`;
  if (inline) return `<div class="inline-detail-inner">
    ${estimate}${advice}${action}${renderInlinePathBar(c.path)}${command}
  </div>`;
  return `<div class="insp-head">
    <div class="insp-eyebrow">${tier === 'keep' ? tr('共享依赖', 'Shared dependencies') : tr('缓存实际占用', 'Cache size on disk')}
      ${decisionBadge(tier, 'caches')}</div>
    <div class="insp-title">${esc(c.name)}</div>
    <div class="insp-size-big">${fmtBytes(c.size_bytes)}</div>
    ${estimate}${advice}${action}
  </div>${renderPathBlock(c.path)}
  ${command ? `<div class="insp-block"><div class="insp-label">${tr('官方命令', 'Official command')}</div>${command}</div>` : ''}`;
}

export function renderRightInspector(st: LiveState): string {
  if (!ui.selectedKey) {
    return `<div class="insp-empty">
      <div class="empty-badge t-accent">${icons.folder(18)}</div>
      <div class="empty-title">${esc(tr('挑一行看看底细', 'Pick a row to inspect'))}</div>
      <div class="empty-desc">${esc(tr('点左侧任意条目，或用 j / k 上下翻阅路径、策略和安全操作。', 'Click any item or press j / k to inspect path, policy & actions.'))}</div>
    </div>`;
  }

  if (ui.selectedKey.startsWith('tmp:') && ui.hostScan) {
    const p = ui.selectedKey.slice(4);
    const item = ui.hostScan.tmp_entries.find((x) => x.path === p);
    if (item) return renderFileInspector(item, false);
  }
  if (ui.selectedKey.startsWith('env:') && ui.hostScan) {
    const p = ui.selectedKey.slice(4);
    const item = ui.hostScan.envs.find((x) => x.path === p);
    if (item) return renderFileInspector(item, false);
  }
  if (ui.selectedKey.startsWith('cache:') && ui.hostScan) {
    const id = ui.selectedKey.slice(6);
    const item = ui.hostScan.caches.find((x) => x.id === id);
    if (item) return renderCacheInspectorBody(item, false);
  }
  if (ui.selectedKey.startsWith('senv:')) {
    const p = ui.selectedKey.slice(5);
    const item = ui.sessionList?.envs.find((x) => x.path === p);
    if (item) return renderLinkedInspector(item, false);
  }
  if (ui.selectedKey.startsWith('stmp:')) {
    const p = ui.selectedKey.slice(5);
    const item = ui.sessionList?.temps.find((x) => x.path === p);
    if (item) return renderLinkedInspector(item, false);
  }
  if (ui.selectedKey.startsWith('vault:')) {
    const id = ui.selectedKey.slice(6);
    const item = st.quarantine_items.find((x) => x.id === id);
    if (item) return renderVaultInspectorBody(item, false);
  }
  if (ui.selectedKey.startsWith('allow:')) {
    const item = (st.allowlist ?? []).find((x) => allowlistKey(x) === ui.selectedKey);
    if (item) return renderAllowlistInspectorBody(item, false);
  }
  if (ui.selectedKey.startsWith('arch:')) {
    const id = ui.selectedKey.slice(5);
    const item = (st.archives ?? []).find((x) => x.id === id);
    if (item) return renderArchiveInspectorBody(item, false);
  }

  return `<div class="insp-empty">
    <div class="empty-badge">${icons.folder(18)}</div>
    <div class="empty-desc">${esc(tr('点左侧任意条目，看看它的路径、策略和安全操作。', 'Select a row on the left to inspect its path, policy & actions.'))}</div>
  </div>`;
}
