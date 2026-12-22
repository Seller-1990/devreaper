import { cacheTier, envTier, isSuggestedTemp, sumBytes, tempTier, type CleanupTier } from '../cleanup.ts';
import { envReview } from '../envs.ts';
import { icons } from '../icons.ts';
import { loadingLine } from '../loading.ts';
import { isMountCoveredByScanRoots } from '../scan-roots.ts';
import { physicalDriveCount, volumeId, type DiskView } from '../volumes.ts';
import {
  currentLang, esc, fmtBytes, fmtBytesCompact, retentionHours, sizeSharePct, tr,
} from '../console/format.ts';
import { smartCleanCandidates } from '../console/selectors.ts';
import { ui } from '../console/store.ts';
import type { CleanupView, LiveState } from '../console/types.ts';
import {
  activeDiskInfo, diskCategoryBreakdown, diskPressure, freeSpaceLabel, scopeLabel,
  type ActiveDiskInfo,
} from '../console/volume.ts';
import { agentStatsOf, connectedLabel } from './agent-status.ts';
import {
  envReason, fmtFileCount, formatEnvDisplayName, renderHostLoadingOrEmpty, tempReason, tierLabel,
} from './controls.ts';
import { usageProjectCount } from './session-details.ts';

type DiskCategories = ReturnType<typeof diskCategoryBreakdown>;

export function otherDiskUsage(disk: ActiveDiskInfo, diskCats: DiskCategories): number {
  return Math.max(
    0,
    disk.usedBytes -
      diskCats.envBytes -
      diskCats.cacheBytes -
      diskCats.tmpBytes -
      diskCats.vaultBytes,
  );
}

export function diskTotalLabel(disk: ActiveDiskInfo) {
  return fmtBytes(disk.totalBytes).replace(/\.0+ /, ' ');
}

export function volumeCountLabel(disks: DiskView[]) {
  const count = disks.length || 1;
  const drives = physicalDriveCount(disks);
  const volumes = tr(`${count} 个卷`, `${count} ${count === 1 ? 'volume' : 'volumes'}`);
  if (!drives || drives === count) return volumes;
  return tr(`${drives} 块磁盘`, `${drives} ${drives === 1 ? 'drive' : 'drives'}`) + ' · ' + volumes;
}

function volumeNote(disk: DiskView, all: DiskView[]) {
  const pool = disk.capacity;
  if (!pool) return '';
  const peers = all.filter(d => d !== disk && d.capacity?.group === pool.group);
  const names = peers.map(d => d.name).join(tr('、', ', '));
  return [
    names && tr(`与 ${names} 共享${pool.quota_bytes ? '' : '空间'}`, `Shares space with ${names}`),
    pool.quota_bytes > 0 && tr(`配额 ${fmtBytes(pool.quota_bytes)}`, `Quota ${fmtBytes(pool.quota_bytes)}`),
  ].filter(Boolean).join(' · ');
}

export function diskSelector(st: LiveState, disk: ActiveDiskInfo, place: 'rail' | 'overview') {
  const label = `${icons.disk(15)}<bdi>${esc(disk.name)}</bdi>`;
  if (disk.all.length < 2) {
    return `<span class="disk-name" title="${esc(disk.mountPoint)}">${label}</span>`;
  }
  const option = (d: DiskView | null) => {
    const key = d ? volumeId(d) : 'all';
    const name = d ? d.name : tr('全部磁盘', 'All volumes');
    const selected = d === disk.current;
    const pressure = d ? diskPressure(st, d.available_bytes) : '';
    const free = d ? freeSpaceLabel(d.available_bytes) : volumeCountLabel(disk.all);
    const note = d ? volumeNote(d, disk.all) : '';
    const hint = d ? [name, d.mount_point, note].filter(Boolean).join(' · ')
      : tr('全部磁盘 · 共享空间只计算一次', 'All volumes · Shared space is counted once');
    return `<button type="button" class="disk-option ${pressure}" data-action="select-disk"
        data-ui-key="${place}-volume-${esc(key)}" data-dev-id="${esc(key)}"
        aria-pressed="${selected}" title="${esc(hint)}">
      ${selected ? icons.check(13) : '<span></span>'}
      <bdi>${esc(name)}</bdi>
      <span class="disk-option-free">${pressure ? icons.alert(11) : ''}<span>${esc(free)}</span></span>
      ${note ? `<span class="disk-option-note">${esc(note)}</span>` : ''}
    </button>`;
  };
  const warning = disk.lowOtherDisks.length
    ? tr('空间不足', 'Low space') + ' · ' + disk.lowOtherDisks.map(d => d.name).join(tr('、', ', '))
    : '';
  const title = [tr('切换磁盘 (d)', 'Switch volume (d)'), disk.name, disk.mountPoint, warning].filter(Boolean).join(' · ');
  return `<details class="disk-picker" id="${place}-disk-picker">
    <summary class="disk-name" aria-label="${esc(title)}">
      ${label}${warning ? `<span class="dot warn" title="${esc(warning)}"></span>` : ''}${icons.chevronDown(14)}
    </summary>
    <div class="disk-menu">${option(null)}${disk.all.map(option).join('')}</div>
  </details>`;
}

export function diskRows(disk: ActiveDiskInfo, cats: DiskCategories, hours: number) {
  const count = (n: number) => tr(`${n} 项`, `${n} ${n === 1 ? 'item' : 'items'}`);
  const rows = [
    { view: 'envs', name: tr('环境与构建', 'Envs & Builds'), icon: icons.box, bytes: cats.envBytes,
      note: count(cats.envCount) + (cats.runningEnvs ? tr(` · ${cats.runningEnvs} 运行中`, ` · ${cats.runningEnvs} running`) : '') },
    { view: 'tmp', name: tr('临时目录', 'Temp Dirs'), icon: icons.folder, bytes: cats.tmpBytes,
      note: count(cats.tmpCount) + (cats.safeTmpBytes ? tr(` · 可清理 ${fmtBytesCompact(cats.safeTmpBytes)}`, ` · ${fmtBytesCompact(cats.safeTmpBytes)} cleanable`) : '') },
    { view: 'caches', name: tr('开发缓存', 'Dev Caches'), icon: icons.layers, bytes: cats.cacheBytes,
      note: count(cats.cacheCount) + (cats.cacheEstimate
        ? tr(` · 预计可释放 ${fmtBytesCompact(cats.cacheEstimate)}`, ` · Est. savings ${fmtBytesCompact(cats.cacheEstimate)}`)
        : cats.unestimatedCaches ? tr(' · 清理后确定释放量', ' · Savings unknown') : '') },
  ];
  if (cats.vaultCount || cats.vaultBytes) {
    rows.push({ view: 'vault', name: tr(`${hours}h 隔离仓`, `${hours}h Vault`), icon: icons.vault, bytes: cats.vaultBytes,
      note: tr(`${cats.vaultCount} 项可还原`, `${cats.vaultCount} restorable`) });
  }
  if (disk.totalBytes) {
    rows.push({ view: 'used', name: tr('系统及其他', 'System & Other'), icon: icons.disk,
      bytes: otherDiskUsage(disk, cats), note: '' });
  }
  return rows;
}

function renderOverviewDonut(disk: ActiveDiskInfo) {
  return `<div class="ov-donut-wrap">
    ${disk.totalBytes ? `<div class="ov-donut">
      <svg viewBox="0 0 128 128" aria-hidden="true">
        <circle cx="64" cy="64" r="57" stroke="var(--border)"/>
        <circle class="ov-donut-fill" cx="64" cy="64" r="57" pathLength="100" stroke-dasharray="100"
          stroke-dashoffset="${100 - disk.usedPct}" transform="rotate(-90 64 64)"/>
      </svg>
      <div class="ov-donut-center">
        <strong data-disk-pct>${Math.round(disk.usedPct)}%</strong>
        <span>${tr('已使用', 'Used')}</span>
      </div>
    </div>` : ''}
    <span class="ov-donut-free"><strong data-disk-free>${fmtBytes(disk.availBytes)}</strong> ${tr('可用', 'free')}</span>
  </div>`;
}

function overviewStorage(st: LiveState, disk: ActiveDiskInfo, content: string, hint = '') {
  return `<section class="ov-card ov-storage-card ${disk.pressure}" data-ui-key="overview-storage">
    <div class="ov-storage-head">
      ${diskSelector(st, disk, 'overview')}
      ${disk.totalBytes ? `<span class="ov-storage-cap">${tr('已用', 'Used')} <strong data-disk-used>${fmtBytes(disk.usedBytes)}</strong> / ${diskTotalLabel(disk)}</span>` : ''}
    </div>
    <div class="ov-storage-body">
      ${renderOverviewDonut(disk)}
      <div class="ov-storage-info">${content}</div>
    </div>
    ${hint}
  </section>`;
}

function renderOverviewStatus(st: LiveState, disk: ActiveDiskInfo) {
  const { guard, quarantine_count: count, quarantine_bytes: bytes } = st;
  const { connected } = agentStatsOf(st);
  const names = connected.map(a => a.name).join(tr('、', ', '));
  const guardControl = guard?.running
    ? { action: 'ask-guard-uninstall', label: tr('运行中', 'Active'), tone: 'ok' }
    : guard && !guard.installed
      ? { action: 'guard-install', label: tr('未开启 · 点此启用', 'Off · Enable'), tone: 'warn' }
      : { action: 'switch-view', label: guard ? tr('未运行', 'Stopped') : tr('查看设置', 'Settings'), tone: 'warn' };
  const hours = retentionHours(st);
  return `<section class="ov-card ov-status-strip" data-ui-key="overview-status" aria-label="${tr('状态与快捷操作', 'Status and shortcuts')}">
    <div class="ov-status-group">
      <button type="button" class="ov-status-item" data-action="${guardControl.action}"
        ${guardControl.action === 'switch-view' ? 'data-view="settings" data-filter="guard"' : ''}
        ${ui.busyKey === 'guard' ? 'disabled' : ''}>
        <span class="dot ${guardControl.tone}"></span>
        ${tr('后台守卫', 'Guard')}<strong class="${guardControl.tone}">${guardControl.label}</strong>
      </button>
      <button type="button" class="ov-status-item" data-action="switch-view" data-view="vault">
        ${icons.vault(13)}${tr(`${hours}h 隔离仓`, `${hours}h Vault`)}
        <strong>${count} ${tr('项', count === 1 ? 'item' : 'items')}${bytes > 0 ? ` (${fmtBytesCompact(bytes)})` : ''}</strong>
      </button>
      <button type="button" class="ov-status-item" data-action="switch-view" data-view="sessions">
        ${icons.folderOpen(13)}${tr('项目空间', 'Projects')}<strong>${usageProjectCount(st)}</strong>
      </button>
      <button type="button" class="ov-status-item" data-action="switch-view" data-view="settings" data-filter="agent" title="${esc(names)}">
        <span class="dot${connected.length ? ' ok' : ''}"></span>
        ${tr('AI 接入', 'AI setup')}<strong>${connectedLabel(connected.length)}</strong>
      </button>
      <button type="button" class="ov-status-item" data-action="switch-view" data-view="settings" data-filter="guard">
        ${tr('低盘预警红线', 'Low disk alert')}<strong>${st.min_free_gb ?? 30} GiB</strong>
      </button>
    </div>
    ${disk.lowOtherDisks.length ? `<div class="ov-vol-pills">${disk.lowOtherDisks.map(d =>
      `<button class="ov-vol-pill warn" data-action="select-disk" data-dev-id="${esc(volumeId(d))}" title="${esc(tr('点击查看该低空间磁盘', 'Click to inspect low-space volume'))}"><span class="dot err"></span><span>${esc(d.name)} · ${esc(freeSpaceLabel(d.available_bytes))}</span></button>`,
    ).join('')}</div>` : ''}
  </section>`;
}

export function renderOverviewView(st: LiveState): { subbar: string; batch: string; body: string } {
  const disk = activeDiskInfo(st);
  const rh = retentionHours(st);
  const status = renderOverviewStatus(st, disk);
  const scan = ui.hostScan ?? ui.overviewPreview;
  if (!scan) {
    const loading = renderHostLoadingOrEmpty('overview');
    if (!ui.hostScanning) return { subbar: '', batch: '', body: `<div class="ov-page">${loading}${status}</div>` };
    return {
      subbar: '', batch: '',
      body: `<div class="ov-page">${overviewStorage(st, disk, loading)}${status}</div>`,
    };
  }

  const diskCats = diskCategoryBreakdown(st, scan);
  const scanRoots = st.settings?.scan_project_roots ?? [];
  const needExtRootPrompt =
    disk.current !== null && !disk.isPrimary &&
    disk.mountPoint !== '/' &&
    !isMountCoveredByScanRoots(disk.mountPoint, scanRoots);

  const cands = smartCleanCandidates(scan);

  const safeTmpBytes = sumBytes(cands.tmp);
  const safeEnvBytes = sumBytes(cands.envs);
  const safeCacheBytes = sumBytes(cands.caches);
  const totalReclaimable = cands.total;
  const totalReclaimCount = cands.tmp.length + cands.envs.length + cands.caches.length;

  const review = envReview(scan.envs);
  const biggest = <T extends { size_bytes: number }>(items: T[]) =>
    [...items].sort((a, b) => b.size_bytes - a.size_bytes).slice(0, 5);
  type RankedItem = { key: string; name: string; path: string; size: number; detail: string; tier: CleanupTier; status: string };
  const ranking = (view: CleanupView, title: string, icon: string, count: number, rows: RankedItem[]) => {
    const list = rows.map(item => `<button class="ov-rank-row" data-action="jump-item"
      data-view="${view}" data-row-key="${esc(item.key)}" title="${esc(item.path)}">
      <strong dir="auto">${esc(item.name)}</strong><span class="ov-rank-size">${fmtBytes(item.size)}</span>
      <span class="ov-rank-info">${esc(item.detail)}</span>
      <span class="ov-rank-status ${item.tier}">${esc(item.status)}</span>
      <span class="ov-rank-track" aria-hidden="true"><i style="width:${sizeSharePct(item.size, rows[0].size)}%"></i></span>
    </button>`).join('');
    return `<section class="ov-card ov-ranking ${view}">
      <div class="ov-ranking-head">
        <span class="ov-rank-icon">${icon}</span><h2>${esc(title)}</h2>
        <button class="ov-all" data-action="switch-view" data-view="${view}">${tr(`全部 ${count} 项`, `All ${count}`)}${icons.chevronRight(12)}</button>
      </div>
      ${list || `<div class="ov-panel-empty">${tr('暂无记录', 'No items found')}</div>`}
    </section>`;
  };
  const panels = [
    ranking('tmp', tr('临时目录大户', 'Largest temp files'), icons.folder(14), scan.tmp_entries.length,
      biggest(scan.tmp_entries).map(t => ({
        key: 'tmp:' + t.path, name: t.name, path: t.path, size: t.size_bytes, tier: tempTier(t),
        detail: tr(`${fmtFileCount(t.file_count)} 个文件`, `${fmtFileCount(t.file_count)} files`),
        status: isSuggestedTemp(t) ? tierLabel('cleanable', 'tmp') : tempReason(t),
      }))),
    ranking('envs', tr('环境与构建大户', 'Largest builds & envs'), icons.box(14), scan.envs.length,
      biggest(scan.envs).map(e => ({
        key: 'env:' + e.path, name: formatEnvDisplayName(e), path: e.short_path, size: e.size_bytes,
        tier: envTier(e), detail: e.kind,
        status: envTier(e) === 'keep' ? envReason(e) : tierLabel(envTier(e), 'envs') + ' · ' + envReason(e),
      }))),
    ranking('caches', tr('开发缓存占用', 'Largest caches'), icons.layers(14), scan.caches.length,
      biggest(scan.caches).map(c => ({
        key: 'cache:' + c.id, name: c.name, path: c.short_path, size: c.size_bytes, tier: cacheTier(c),
        detail: !c.cleanable ? tr('共享依赖', 'Shared dependencies') : c.cleanable_bytes
          ? tr('可清理', 'Cleanable') : tr('清理后确定释放量', 'Savings unknown'),
        status: c.cleanable_bytes ? tr(`预计释放 ${fmtBytes(c.cleanable_bytes)}`, `Est. ${fmtBytes(c.cleanable_bytes)}`) : tierLabel(cacheTier(c), 'caches'),
      }))),
  ].join('');
  const part = (scope: CleanupView, bytes: number, title: string) => !bytes ? '' :
    `<button class="ov-choice" data-action="open-smart-clean" data-scope="${scope}" ${ui.busyKey ? 'disabled' : ''}>
      <span class="ov-cat-dot ${scope}"></span>${esc(title)}<strong>${fmtBytes(bytes)}</strong>
    </button>`;

  const body = `<div class="ov-page">
    <section class="ov-hero-grid">
      ${overviewStorage(st, disk, `<div class="ov-cat-list">${diskRows(disk, diskCats, rh).map(row => {
        const label = `<span class="ov-cat-icon ${row.view}">${row.icon(15)}</span>
          <span class="ov-cat-text"><span class="ov-cat-name">${esc(row.name)}</span>
            ${row.note ? `<span class="ov-cat-note">${esc(row.note)}</span>` : ''}</span>
          <span class="ov-cat-val" ${row.view === 'used' ? 'data-disk-other' : ''}>${fmtBytes(row.bytes)}</span>`;
        return row.view === 'used'
          ? `<div class="ov-cat-row static">${label}</div>`
          : `<button type="button" class="ov-cat-row" data-action="switch-view" data-view="${row.view}">
              ${label}<span class="ov-cat-chev">${icons.chevronRight(13)}</span>
            </button>`;
      }).join('')}</div>`, needExtRootPrompt
        ? `<div class="ov-ext-root-hint">
            <span>${tr('外接卷尚未纳入项目扫描目录', 'External volume not in project scan roots')}</span>
            <button class="btn btn-xs" ${ui.busyKey !== null ? 'disabled' : ''} data-action="add-project-root-path" data-path="${esc(disk.mountPoint)}">${tr('+ 扫描此卷', '+ Scan Volume')}</button>
          </div>`
        : '')}

      <div class="ov-card ov-reclaim-card ${totalReclaimCount === 0 ? 'clean' : ''}" ${ui.overviewPreview ? 'inert' : ''}>
        <div class="ov-reclaim-top">
          <span class="ov-reclaim-label">${icons.clean(13)}<span>${esc(tr('预计可清理', 'Estimated cleanup') + scopeLabel())}</span></span>
          <span class="ov-safe-pill">${esc(tr('已排除运行项与白名单', 'In-use & protected items excluded'))}</span>
        </div>

        <div class="ov-reclaim-num">${fmtBytes(totalReclaimable)}</div>
        <div class="ov-choices">
          ${part('tmp', safeTmpBytes, tr('临时目录', 'Temp'))}
          ${part('envs', safeEnvBytes, tr('环境与构建', 'Builds & envs'))}
          ${part('caches', safeCacheBytes, tr('缓存（可选）', 'Caches (optional)'))}
          ${!totalReclaimCount ? tr('目前没有适合清理的项目。', 'Nothing needs cleaning right now.') : ''}
        </div>
        ${totalReclaimCount ? `<div class="ov-clean-note">${[
          safeEnvBytes || safeTmpBytes ? tr('默认先隔离，清空后释放空间', 'Quarantined by default. Empty the vault to free space.') : '',
          safeCacheBytes ? tr('缓存需另选，清理后无法还原', 'Cache cleanup is optional and permanent.') : '',
        ].filter(Boolean).join(tr('。', ' '))}</div>` : ''}
        ${review.count ? `<button class="ov-review" data-action="switch-view" data-view="envs" data-filter="review">
          ${icons.eye(14)}<span>${tr(`另有 ${review.count} 项环境需确认`, `${review.count} environments need review`)}
          <small>${tr('近期使用，未计入上方预估', 'Recently used, excluded from the estimate')}</small></span>
          <strong>${fmtBytes(review.bytes)}</strong>${icons.chevronRight(12)}
        </button>` : ''}
        <button class="ov-cta" ${ui.overviewPreview || totalReclaimCount === 0 || ui.busyKey !== null ? 'disabled' : ''} data-action="open-smart-clean" title="${esc(tr('预览并一键清理安全可回收项 (快捷键 c)', 'Preview & clean safe reclaimable items (c)'))}">
          <span class="ov-cta-left">
            <span class="ov-cta-dot"></span>
            <span>${esc(ui.overviewPreview
              ? loadingLine('preview', ui.scanRound, currentLang())
              : totalReclaimCount > 0
                ? tr(`预览清理 ${totalReclaimCount} 项`, `Review ${totalReclaimCount} items`)
                : tr('暂无一键清理项', 'No Smart Clean items'))}</span>
          </span>
          <span class="ov-cta-kbd">c</span>
        </button>
      </div>
    </section>

    ${status}
    <div class="ov-rank-grid" ${ui.overviewPreview ? 'inert' : ''}>${panels}</div>
  </div>`;

  return { subbar: '', batch: '', body };
}
