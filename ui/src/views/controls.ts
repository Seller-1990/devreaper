import { isSuggestedTemp, type CleanupTier } from '../cleanup.ts';
import { isOrphan, isSuggestedEnv, withoutNested, type HostEnvView } from '../envs.ts';
import { icons } from '../icons.ts';
import { loadingLine } from '../loading.ts';
import type { HostTmpView } from '../volumes.ts';
import { currentLang, esc, fmtBytes, tr } from '../console/format.ts';
import { ui } from '../console/store.ts';
import type { CleanupView, LangPref, SortField } from '../console/types.ts';

function nextLangPref(cur: LangPref): LangPref {
  if (cur === 'auto') return 'zh';
  if (cur === 'zh') return 'en';
  return 'auto';
}

export function renderLangBtn(): string {
  const disabled = ui.busyKey === 'lang' ? 'disabled' : '';
  const next = nextLangPref(ui.configLangPref);
  const label =
    ui.configLangPref === 'auto'
      ? tr('自动', 'Auto')
      : ui.configLangPref === 'zh'
        ? '中'
        : 'EN';
  const tip =
    ui.configLangPref === 'auto'
      ? tr('语言：自动（点击切换为中文）', 'Language: Auto (click for 中文)')
      : ui.configLangPref === 'zh'
        ? tr('语言：中文（点击切换为 EN）', 'Language: 中文 (click for EN)')
        : tr('语言：EN（点击恢复自动）', 'Language: EN (click for Auto)');
  return `<button class="lang-btn" ${disabled} data-action="set-lang" data-lang="${next}" title="${esc(tip)}">${esc(label)}</button>`;
}

export function formatEnvDisplayName(e: HostEnvView): string {
  if (!e.project_name || e.name.includes('/') || e.name === e.project_name) {
    return e.name;
  }
  return `${e.project_name} / ${e.name}`;
}

export function kindChipClass(kind: string): string {
  const k = kind.toLowerCase();
  if (k.includes('py') || k.includes('venv') || k.includes('uv') || k.includes('conda')) return 'k-py';
  if (['web', 'vite', 'dart'].includes(k) || k.includes('node') || k.includes('next') || k.includes('nuxt') || k.includes('pnpm')) return 'k-node';
  if (['cmake', 'make', 'dotnet', 'swift', 'xcode'].includes(k)) return 'k-rust';
  if (k.includes('rust') || k.includes('target') || k.includes('cargo') || k.includes('java') || k.includes('gradle')) return 'k-rust';
  if (k.includes('tmp')) return 'k-tmp';
  return '';
}

export function fmtFileCount(n: number): string {
  if (n >= 10000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

export function renderSortCol(field: SortField, label: string, extraCls = ''): string {
  const active = ui.sortField === field;
  const arrow = active
    ? ui.sortDir === 'asc'
      ? icons.chevronUp(11)
      : icons.chevronDown(11)
    : '';
  return `<div class="${extraCls}"><button class="sort-btn ${active ? 'active' : ''}" data-action="sort" data-field="${field}"><span>${esc(label)}</span>${arrow}</button></div>`;
}

export function tierLabel(tier: CleanupTier, view: CleanupView) {
  if (tier === 'cleanable') return tr('可清理', 'Cleanable');
  if (tier === 'review') return view === 'caches' ? tr('单独清理', 'Individual') : tr('需确认', 'Review');
  return view === 'caches' ? tr('仅统计', 'View only') : tr('暂时保留', 'Keep');
}

function tierIcon(tier: CleanupTier) {
  return tier === 'cleanable' ? icons.check(13) : tier === 'review' ? icons.eye(13) : icons.lock(12);
}

export function decisionBadge(tier: CleanupTier, view: CleanupView, reason = '') {
  const text = tier === 'keep' && reason ? reason : tierLabel(tier, view);
  return `<span class="decision ${tier}">${tierIcon(tier)}${esc(text)}</span>`;
}

export function envReason(e: HostEnvView) {
  if (e.protected) return tr('已保护', 'Protected');
  if (e.status === 'read_only') return tr('仅统计', 'View only');
  if (e.locked || e.status === 'running') return tr('使用中', 'In use');
  if (e.status === 'active') return tr('近期使用', 'Recently used');
  if (e.status === 'rebuildable' && !isSuggestedEnv(e)) return tr('需检查', 'Check first');
  if (isOrphan(e.status)) return tr('孤立或损坏', 'Missing or broken');
  if (e.status === 'stale') return tr('长期闲置', 'Long unused');
  return e.status === 'rebuildable' ? tr('可重建', 'Rebuildable') : tr('未识别', 'Unknown');
}

export function envExplanation(e: HostEnvView) {
  if (e.protected) return tr('白名单保护', 'Allowlisted');
  if (e.status === 'read_only') return tr('需用原工具管理', 'Managed by its tool');
  if (e.locked || e.status === 'running') return tr('程序正在使用', 'Used by a process');
  return envReason(e);
}

export function tempReason(t: HostTmpView) {
  if (t.protected || t.disposition.startsWith('protected_')) return tr('已保护', 'Protected');
  if (t.busy || t.disposition === 'locked_by_process') return tr('使用中', 'In use');
  if (t.disposition === 'cooling_down') return tr('刚更新', 'Recent');
  if (t.disposition === 'keep_latest') return tr('保留最新', 'Latest');
  return isSuggestedTemp(t) ? tr('旧文件', 'Older files') : tr('暂时保留', 'Keep');
}

export function renderCleanupBar<T>(view: CleanupView, rows: T[], classify: (row: T) => CleanupTier,
  placeholder: string, extra: [string, string, number][] = []) {
  const counts = { cleanable: 0, review: 0, keep: 0 };
  for (const row of rows) counts[classify(row)]++;
  const tabs = (['all', 'cleanable', 'review', 'keep'] as const).map(id => {
    const all = id === 'all';
    const count = all ? rows.length : counts[id];
    const active = ui.filterMode === id;
    return `<button class="filter-btn ${id} ${active ? 'active' : ''}" aria-pressed="${active}"
      data-action="set-filter" data-filter="${id}" ${!all && !count && !active ? 'disabled' : ''}>
      ${all ? tr('全部', 'All') : tierIcon(id) + tierLabel(id, view)}<span class="filter-count">${count}</span>
    </button>`;
  }).join('');
  const detail = extra.some(([id, , n]) => n > 0 || ui.filterMode === id);
  const selected = extra.some(([id]) => ui.filterMode === id);
  const more = detail ? `<label class="cleanup-more ${selected ? 'active' : ''}">
    <select id="cleanup-detail" aria-label="${tr('按原因筛选', 'Filter by reason')}">
      <option value="all" ${selected ? '' : 'selected'}>${tr('更多筛选', 'More filters')}</option>
      ${extra.map(([id, label, n]) => `<option value="${id}" ${ui.filterMode === id ? 'selected' : ''} ${!n ? 'disabled' : ''}>${esc(label)} (${n})</option>`).join('')}
    </select>${icons.chevronDown(11)}
  </label>` : '';
  return `<div class="subbar cleanup-bar">
    <div class="filter-group" role="group" aria-label="${tr('按清理方式筛选', 'Filter by cleanup action')}">${tabs}</div>
    <div class="cleanup-tools">${more}${renderSearchBox(placeholder)}</div>
  </div>`;
}

export function renderSearchBox(placeholder: string): string {
  return `<div class="search-box">
    <span class="ic-search">${icons.search(13)}</span>
    <input id="view-search" class="search-field" type="text" value="${esc(ui.searchQuery)}" placeholder="${esc(placeholder)}" autocomplete="off" spellcheck="false" />
    ${
      ui.searchQuery
        ? `<button class="search-clear" data-action="clear-search" title="${esc(tr('清空搜索', 'Clear'))}">${icons.x(11)}</button>`
        : `<span class="kbd-hint">/</span>`
    }
  </div>`;
}

export function renderBatchBar(target: 'tmp' | 'envs', items: Array<{ path: string; size_bytes: number }>): string {
  if (ui.checkedPaths.size === 0 && !ui.batchProgress) return '';
  const marked = items.filter((x) => ui.checkedPaths.has(x.path));
  const selectedItems = target === 'envs' ? withoutNested(marked) : marked;
  const count = selectedItems.length;
  if (count === 0 && !ui.batchProgress) return '';
  const totalBytes = selectedItems.reduce((s, x) => s + x.size_bytes, 0);

  if (ui.batchProgress) {
    return `<div class="batch-bar">
      <div class="batch-info">${icons.refresh(13).replace('class="ic"', 'class="ic spin"')}<span>${esc(ui.batchProgress)}</span></div>
    </div>`;
  }

  return `<div class="batch-bar">
    <div class="batch-info">
      <span class="mono">${count}</span>
      <span>${esc(tr(`项已选中 · 共 ${fmtBytes(totalBytes)}`, `selected · ${fmtBytes(totalBytes)}`))}</span>
    </div>
    <div class="batch-actions">
      <button class="btn btn-xs btn-ghost" data-action="clear-checks">${esc(tr('取消选择', 'Clear'))}</button>
      <button class="btn btn-xs btn-warn" data-action="ask-batch-q" data-target="${target}">${icons.clock(12)}${esc(tr('批量移入隔离仓', 'Quarantine Selected'))}</button>
    </div>
  </div>`;
}

export function renderPathBlock(fullPath: string, showReveal = true, label = tr('完整路径', 'Path')): string {
  const isCopied = ui.copiedPath === fullPath;
  return `<div class="insp-block">
    <div class="insp-label">${esc(label)}</div>
    <div class="path-box">${esc(fullPath)}</div>
    <div class="path-btns">
      <button class="btn btn-xs" data-action="copy-path" data-path="${esc(fullPath)}">
        ${isCopied ? icons.check(12) : icons.copy(12)}
        <span>${esc(isCopied ? tr('已复制', 'Copied') : tr('复制路径', 'Copy Path'))}</span>
      </button>
      ${showReveal ? `<button class="btn btn-xs" data-action="reveal" data-path="${esc(fullPath)}">
        ${icons.folderOpen(12)}
        <span>${esc(tr('在文件管理器中显示', 'Reveal'))}</span>
      </button>` : ''}
    </div>
  </div>`;
}

export function renderInlinePathBar(fullPath: string, showReveal = true): string {
  const isCopied = ui.copiedPath === fullPath;
  return `<div class="inline-path-bar">
    <span class="inline-path-text">${esc(fullPath)}</span>
    <div class="inline-path-acts">
      <button class="btn btn-xs btn-ghost" data-action="copy-path" data-path="${esc(fullPath)}">${isCopied ? icons.check(12) : icons.copy(12)}<span>${esc(isCopied ? tr('已复制', 'Copied') : tr('复制', 'Copy'))}</span></button>
      ${showReveal ? `<button class="btn btn-xs btn-ghost" data-action="reveal" data-path="${esc(fullPath)}">${icons.folderOpen(12)}<span>${esc(tr('访达', 'Reveal'))}</span></button>` : ''}
    </div>
  </div>`;
}

export function infoRow(label: string, value: string) {
  return `<div class="kv-row"><span class="kv-k">${esc(label)}</span><span class="kv-v">${esc(value)}</span></div>`;
}

export function renderHostLoadingOrEmpty(view: 'overview' | 'tmp' | 'envs' | 'caches'): string {
  if (ui.hostScanning) {
    const title = esc(loadingLine(view, ui.scanRound, currentLang()));
    if (view === 'overview') {
      return `<div role="status">
        <div class="empty-title">${title}</div>
        <div class="boot-text">${esc(tr('只读盘点 · 环境、构建产物、缓存和临时目录', 'Read-only scan · environments, builds, caches and temp files'))}</div>
      </div>
      <div class="boot-bar"><div class="boot-bar-fill"></div></div>`;
    }
    const detail = {
      tmp: tr('查一查目录有多大、上次何时改动，还有谁在用。', 'Checking sizes, last changes and which folders are still in use.'),
      envs: tr('给虚拟环境、项目依赖和构建产物挨个称重。', 'Weighing virtual environments, dependencies and build outputs.'),
      caches: tr('只列出本机能用官方工具清理的开发缓存。', 'Looking for caches you can clear with the tools installed here.'),
    }[view];
    return `<div class="empty" role="status">
      <div class="empty-badge t-teal">${icons.disk(18)}</div>
      <div class="empty-title">${title}</div>
      <div class="boot-bar" style="margin:2px 0"><div class="boot-bar-fill"></div></div>
      <div class="empty-desc">${esc(detail)}</div>
    </div>`;
  }
  return `<div class="empty">
    <div class="empty-badge t-blue">${icons.disk(18)}</div>
    <div class="empty-title">${esc(tr('磁盘空间都去哪儿了？', 'Where did the disk space go?'))}</div>
    <div class="empty-desc">${esc(tr('先看看环境、缓存和临时文件各占多少。扫描只读，不会删除文件。', 'See how much space environments, caches and temp files use. This scan is read-only.'))}</div>
    <button class="btn btn-primary" data-action="rescan-host">${icons.refresh(13)}<span>${esc(tr('开始体检', 'Start Audit'))}</span></button>
  </div>`;
}

export function renderScanProcesses(item?: HostEnvView | HostTmpView) {
  if (!item?.processes?.length) return '';
  const rows = item.processes.map(({ name, pid }) => {
    const label = name && name !== 'open-handle' ? name : tr('未知进程', 'Unknown process');
    return `<li><bdi>${esc(label)}</bdi><span class="mono">PID ${pid}</span></li>`;
  });
  const title = tr('扫描时关联的进程', 'Processes at last scan');
  const list = `<ul>${rows.join('')}</ul>`;
  return rows.length > 2
    ? `<details class="scan-processes" data-ui-key="processes:${esc(item.path)}"><summary>${title} (${rows.length})</summary>${list}</details>`
    : `<div class="scan-processes">${title}${list}</div>`;
}
