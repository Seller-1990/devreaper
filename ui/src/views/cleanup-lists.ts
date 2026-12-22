import { cacheTier, canQuarantineTemp, envTier, isSuggestedTemp, tempTier } from '../cleanup.ts';
import { canQuarantineEnv, isSuggestedEnv } from '../envs.ts';
import { icons } from '../icons.ts';
import { esc, fmtBytes, relativeTime, sizeSharePct, tr } from '../console/format.ts';
import {
  filteredCaches, filteredEnvs, filteredTmpEntries, matchingCache, matchingEnv, matchingTemp,
} from '../console/selectors.ts';
import { ui } from '../console/store.ts';
import {
  decisionBadge, envExplanation, envReason, formatEnvDisplayName, kindChipClass, renderBatchBar,
  renderCleanupBar, renderHostLoadingOrEmpty, renderSortCol, tempReason,
} from './controls.ts';
import {
  cacheEstimateLabel, cachePolicy, renderCacheInspectorBody, renderFileInspector,
} from './inspectors.ts';

export function renderTmpView(): { subbar: string; batch: string; body: string } {
  if (!ui.hostScan) {
    return { subbar: '', batch: '', body: renderHostLoadingOrEmpty('tmp') };
  }
  const all = ui.hostScan.tmp_entries.filter(matchingTemp);
  const items = filteredTmpEntries();
  const cleanableVisible = items.filter(canQuarantineTemp);
  const suggested = items.filter(isSuggestedTemp);
  const allChecked =
    suggested.length > 0 && suggested.every((t) => ui.checkedPaths.has(t.path));
  const maxBytes = items.reduce((m, x) => Math.max(m, x.size_bytes), 0);

  const subbar = renderCleanupBar('tmp', all, tempTier, tr('搜索目录或路径', 'Search folders or paths'), [
    ['keep_latest', tr('保留最新', 'Latest'), all.filter(t => t.disposition === 'keep_latest').length],
    ['cooling_down', tr('刚更新', 'Recent'), all.filter(t => t.disposition === 'cooling_down').length],
    ['running', tr('使用中', 'In use'), all.filter(t => t.busy || t.disposition === 'locked_by_process').length],
    ['protected', tr('已保护', 'Protected'), all.filter(t => t.protected || t.disposition === 'protected_system').length],
  ]);
  const batch = renderBatchBar('tmp', cleanableVisible);

  if (items.length === 0) {
    const filtered = Boolean(ui.searchQuery.trim() || ui.filterMode !== 'all');
    return {
      subbar,
      batch,
      body: `<div class="empty">
        <div class="empty-badge t-teal">${icons.folder(18)}</div>
        <div class="empty-title">${esc(
          filtered
            ? tr('这片筛选下干干净净', 'Nothing matches here')
            : tr('/tmp 干净得不像程序员的电脑', '/tmp is suspiciously spotless'),
        )}</div>
        <div class="empty-desc">${esc(
          filtered
            ? tr('没翻到匹配的临时目录，切回「全部」或清空搜索再看看。', 'Try switching back to All or clearing the search filter.')
            : tr('暂时没发现需要打理的临时目录，继续保持。', 'No temp clutter spotted right now. Impressive discipline.'),
        )}</div>
      </div>`,
    };
  }

  const rows = items
    .map((t) => {
      const key = `tmp:${t.path}`;
      const isSel = ui.selectedKey === key;
      const tier = tempTier(t);
      const reason = tempReason(t);
      const protectPattern = t.matched_pattern || t.name;
      const isBusy =
        ui.busyKey === `q:${t.path}` || ui.busyKey === `pt:${t.path}` || ui.busyKey === `p:${protectPattern}`;
      const canClean = !isBusy && canQuarantineTemp(t);
      const checked = ui.checkedPaths.has(t.path);

      return `<div class="grid-row cols-6 tier-${tier} ${isSel ? 'selected' : ''}" data-row-key="${esc(key)}">
        <div class="col-check">
          <input class="cb" type="checkbox" data-action="toggle-check" aria-label="${esc(t.name)}" data-path="${esc(t.path)}" ${checked ? 'checked' : ''} ${canClean ? '' : 'disabled'} />
        </div>
        <div>
          <div class="cell-primary">
            <div class="cell-name-row">
              <span class="cell-name" title="${esc(t.path)}">${esc(t.name)}</span>
              <span class="cell-kind k-tmp hide-narrow">${esc(t.root_label)}</span>
              ${t.protected ? `<span class="shield-inline" title="${esc(tr('白名单保护', 'Protected'))}">${icons.shieldCheck(12)}</span>` : ''}
            </div>
            <div class="decision-mobile">${decisionBadge(tier, 'tmp', reason)}${tier !== 'keep' ? `<span>${esc(reason)}</span>` : ''}</div>
            <div class="cell-sub" title="${esc(t.path)}">${esc(t.path)}</div>
          </div>
        </div>
        <div class="col-status">
          ${decisionBadge(tier, 'tmp', reason)}
          ${tier === 'review' ? `<span class="compact-reason">${esc(reason)}</span>` : ''}
        </div>
        <div class="col-meta">
          <div class="meta-cell" title="${esc(t.reason)}">${tier === 'review' ? esc(reason) + ' · ' : ''}${esc(relativeTime(t.modified_at))}</div>
        </div>
        <div class="col-num">
          <div class="size-cell">
            <span class="size-num">${fmtBytes(t.size_bytes)}</span>
            <div class="size-track"><div class="size-fill" style="width:${sizeSharePct(t.size_bytes, maxBytes)}%"></div></div>
          </div>
        </div>
        <div class="col-act">
          <div class="row-acts">
            <button class="icon-btn" title="${esc(tr('在访达中显示', 'Reveal'))}" data-action="reveal" data-path="${esc(t.path)}">${icons.folderOpen(13)}</button>
            <button class="icon-btn ${t.protected ? 'active-ok' : ''}" ${isBusy ? 'disabled' : ''} title="${esc(t.protected ? tr('移出保护', 'Unprotect') : tr('加入保护', 'Protect'))}" data-action="protect-tmp" data-pattern="${esc(protectPattern)}">${t.protected ? icons.shieldCheck(13) : icons.shield(13)}</button>
            ${tier === 'keep' ? '' : `<button class="btn btn-xs decision-action ${tier}" ${canClean ? '' : 'disabled'} data-action="ask-q-tmp" data-row-key="${esc(key)}" data-path="${esc(t.path)}" data-name="${esc(t.name)}" data-size="${t.size_bytes}">${esc(tr('隔离', 'Vault'))}</button>`}
          </div>
        </div>
      </div>${isSel ? `<div class="inline-detail">${renderFileInspector(t, true)}</div>` : ''}`;
    })
    .join('');

  const body = `<div class="grid-table cleanup-table">
    <div class="grid-head cols-6">
      <div class="col-check"><input class="cb" type="checkbox" data-action="toggle-check-all" title="${tr('只勾选建议清理项', 'Select suggested items only')}" aria-label="${tr('只勾选建议清理项', 'Select suggested items only')}" data-target="tmp" data-indeterminate="${!allChecked && suggested.some(t => ui.checkedPaths.has(t.path)) ? 1 : 0}" ${allChecked ? 'checked' : ''} ${suggested.length === 0 ? 'disabled' : ''} /></div>
      ${renderSortCol('name', tr('目录 / 路径', 'Directory'))}
      ${renderSortCol('status', tr('清理建议', 'Action'), 'col-status')}
      ${renderSortCol('time', tr('最近更新', 'Modified'), 'col-meta')}
      ${renderSortCol('size', tr('占用空间', 'Size'), 'col-num')}
      <div class="col-act">${esc(tr('操作', 'Actions'))}</div>
    </div>
    ${rows}
  </div>`;

  return { subbar, batch, body };
}

export function renderEnvsView(): { subbar: string; batch: string; body: string } {
  if (!ui.hostScan) {
    return { subbar: '', batch: '', body: renderHostLoadingOrEmpty('envs') };
  }
  const all = ui.hostScan.envs.filter(matchingEnv);
  const items = filteredEnvs();
  const cleanableVisible = items.filter(canQuarantineEnv);
  const suggested = items.filter(isSuggestedEnv);
  const allChecked =
    suggested.length > 0 && suggested.every((e) => ui.checkedPaths.has(e.path));
  const maxBytes = items.reduce((m, x) => Math.max(m, x.size_bytes), 0);

  const subbar = renderCleanupBar('envs', all, envTier, tr('搜索项目、类型或路径', 'Search projects, types or paths'), [
    ['running', tr('运行中', 'Running'), all.filter(e => e.status === 'running').length],
    ['read_only', tr('仅统计', 'View only'), all.filter(e => e.status === 'read_only').length],
    ['no_manifest', tr('无依赖清单', 'No manifest'), all.filter(e => !e.has_manifest).length],
    ['protected', tr('已保护', 'Protected'), all.filter(e => e.protected).length],
  ]);
  const batch = renderBatchBar('envs', cleanableVisible);

  if (items.length === 0) {
    const filtered = Boolean(ui.searchQuery.trim() || ui.filterMode !== 'all');
    return {
      subbar,
      batch,
      body: `<div class="empty">
        <div class="empty-badge t-blue">${icons.box(18)}</div>
        <div class="empty-title">${esc(
          filtered
            ? tr('没找到符合条件的环境', 'No matching environments')
            : tr('工作区轻装上阵', 'Not a single bloated env in sight'),
        )}</div>
        <div class="empty-desc">${esc(
          filtered
            ? tr('换个关键词，或者切回「全部」看整机环境。', 'Try another query or switch back to All.')
            : tr('没扫到多余的虚拟环境或构建产物，磁盘松了口气。', 'No virtualenvs or heavy build directories found under scan roots.'),
        )}</div>
      </div>`,
    };
  }

  const rows = items
    .map((e) => {
      const key = `env:${e.path}`;
      const isSel = ui.selectedKey === key;
      const tier = envTier(e);
      const reason = envReason(e);
      const isBusy =
        ui.busyKey === `qe:${e.path}` || ui.busyKey === `pe:${e.path}` || ui.busyKey === `p:${e.path}`;
      const canClean = !isBusy && canQuarantineEnv(e);
      const checked = ui.checkedPaths.has(e.path);

      const displayName = formatEnvDisplayName(e);
      return `<div class="grid-row cols-6 tier-${tier} ${isSel ? 'selected' : ''}" data-row-key="${esc(key)}">
        <div class="col-check">
          <input class="cb" type="checkbox" data-action="toggle-check" aria-label="${esc(displayName)}" data-path="${esc(e.path)}" ${checked ? 'checked' : ''} ${canClean ? '' : 'disabled'} />
        </div>
        <div>
          <div class="cell-primary">
            <div class="cell-name-row">
              <span class="cell-name" title="${esc(e.path)}">${esc(displayName)}</span>
              <span class="cell-kind ${kindChipClass(e.kind)}">${esc(e.kind)}</span>
              ${e.protected ? `<span class="shield-inline" title="${esc(tr('白名单保护', 'Protected'))}">${icons.shieldCheck(12)}</span>` : ''}
            </div>
            <div class="decision-mobile">${decisionBadge(tier, 'envs', reason)}${tier !== 'keep' ? `<span>${esc(reason)}</span>` : ''}</div>
            <div class="cell-sub" title="${esc(e.path)}">${esc(e.short_path)}</div>
          </div>
        </div>
        <div class="col-status">
          ${decisionBadge(tier, 'envs', reason)}
          ${tier !== 'keep' ? `<span class="compact-reason">${esc(reason)}</span>` : ''}
        </div>
        <div class="col-meta">
          <div class="meta-cell" title="${esc(e.manifest_summary)}">${esc(envExplanation(e))}</div>
        </div>
        <div class="col-num">
          <div class="size-cell">
            <span class="size-num">${fmtBytes(e.size_bytes)}</span>
            <div class="size-track"><div class="size-fill" style="width:${sizeSharePct(e.size_bytes, maxBytes)}%"></div></div>
          </div>
        </div>
        <div class="col-act">
          <div class="row-acts">
            <button class="icon-btn" title="${esc(tr('在访达中显示', 'Reveal'))}" data-action="reveal" data-path="${esc(e.path)}">${icons.folderOpen(13)}</button>
            <button class="icon-btn ${e.protected ? 'active-ok' : ''}" ${isBusy ? 'disabled' : ''} title="${esc(e.protected ? tr('移出保护', 'Unprotect') : tr('加入保护', 'Protect'))}" data-action="protect-env" data-path="${esc(e.path)}">${e.protected ? icons.shieldCheck(13) : icons.shield(13)}</button>
            ${tier === 'keep' ? '' : `<button class="btn btn-xs decision-action ${tier}" ${canClean ? '' : 'disabled'} data-action="ask-q-env" data-row-key="${esc(key)}" data-path="${esc(e.path)}" data-name="${esc(e.name)}" data-size="${e.size_bytes}">${esc(tr('隔离', 'Vault'))}</button>`}
          </div>
        </div>
      </div>${isSel ? `<div class="inline-detail">${renderFileInspector(e, true)}</div>` : ''}`;
    })
    .join('');

  const body = `<div class="grid-table cleanup-table">
    <div class="grid-head cols-6">
      <div class="col-check" title="${suggested.length ? tr(`全选当前列表的 ${suggested.length} 项可清理内容`, `Select all ${suggested.length} suggested items`) : tr('当前列表没有可一键清理的项目', 'No suggested items in this list')}"><input class="cb" type="checkbox" data-action="toggle-check-all" aria-label="${tr('全选可清理项', 'Select all suggested items')}" data-target="envs" data-indeterminate="${!allChecked && suggested.some(e => ui.checkedPaths.has(e.path)) ? 1 : 0}" ${allChecked ? 'checked' : ''} ${suggested.length === 0 ? 'disabled' : ''} /></div>
      ${renderSortCol('name', tr('项目 / 环境', 'Environment'))}
      ${renderSortCol('status', tr('清理建议', 'Action'), 'col-status')}
      <div class="col-meta">${esc(tr('原因', 'Reason'))}</div>
      ${renderSortCol('size', tr('占用空间', 'Size'), 'col-num')}
      <div class="col-act">${esc(tr('操作', 'Actions'))}</div>
    </div>
    ${rows}
  </div>`;

  return { subbar, batch, body };
}

export function renderCachesView(): { subbar: string; batch: string; body: string } {
  if (!ui.hostScan) {
    return { subbar: '', batch: '', body: renderHostLoadingOrEmpty('caches') };
  }
  const all = ui.hostScan.caches;
  const items = filteredCaches();
  const maxBytes = items.reduce((m, x) => Math.max(m, x.size_bytes), 0);
  const subbar = renderCleanupBar('caches', all.filter(matchingCache), cacheTier, tr('搜索工具或路径', 'Search tools or paths'));

  if (items.length === 0) {
    return {
      subbar,
      batch: '',
      body: `<div class="empty">
        <div class="empty-badge t-amber">${icons.layers(18)}</div>
        <div class="empty-title">${esc(all.length ? tr('没搜到这份缓存', 'No matching caches') : tr('缓存这次没上清理清单', 'No caches made the cleanup list'))}</div>
        <div class="empty-desc">${esc(all.length ? tr('试试其他工具名称或路径。', 'Try a different tool or path.') : tr('这里只显示至少 10 MiB 的开发缓存和共享依赖。', 'Only caches and shared dependencies of at least 10 MiB are listed.'))}</div>
      </div>`,
    };
  }

  const rows = items
    .map((c) => {
      const key = `cache:${c.id}`;
      const isSel = ui.selectedKey === key;
      const isBusy = ui.busyKey === `cache:${c.id}`;
      const tier = cacheTier(c);

      return `<div class="grid-row cols-cache tier-${tier} ${isSel ? 'selected' : ''}" data-row-key="${esc(key)}">
        <div>
          <div class="cell-primary">
            <div class="cell-name-row">
              <span class="cell-name">${esc(c.name)}</span>
            </div>
            <div class="decision-mobile">${decisionBadge(tier, 'caches')}</div>
            <div class="cell-sub" title="${esc(c.path)}">${esc(c.short_path)}</div>
          </div>
        </div>
        <div class="col-status" title="${esc(c.clean_hint)}">${decisionBadge(tier, 'caches')}</div>
        <div class="col-num">
          <div class="size-cell">
            <span class="size-num">${fmtBytes(c.size_bytes)}</span>
            <div class="size-track"><div class="size-fill" style="width:${sizeSharePct(c.size_bytes, maxBytes)}%"></div></div>
          </div>
        </div>
        <div class="col-num cache-estimate ${c.cleanable_bytes ? 'cache-known' : ''}" title="${esc(cachePolicy(c.clean_hint))}">
          ${tier === 'keep' ? '—' : cacheEstimateLabel(c)}
        </div>
        <div class="col-act">
          <div class="row-acts">
            <button class="icon-btn" title="${esc(tr('在文件管理器中显示', 'Reveal'))}" data-action="reveal" data-path="${esc(c.path)}">${icons.folderOpen(13)}</button>
            ${tier !== 'keep' ? `<button class="btn btn-xs decision-action ${tier}" ${isBusy ? 'disabled' : ''} data-action="ask-clean-cache" data-row-key="${esc(key)}" data-id="${esc(c.id)}" data-name="${esc(c.name)}" data-size="${c.cleanable_bytes}" data-hint="${esc(c.clean_hint)}">${icons.clean(12)}${esc(tr('清理', 'Clean'))}</button>` : ''}
          </div>
        </div>
      </div>${isSel ? `<div class="inline-detail">${renderCacheInspectorBody(c, true)}</div>` : ''}`;
    })
    .join('');

  const body = `<div class="grid-table cleanup-table">
    <div class="grid-head cols-cache">
      ${renderSortCol('name', tr('开发缓存', 'Cache'))}
      ${renderSortCol('status', tr('清理建议', 'Action'), 'col-status')}
      ${renderSortCol('size', tr('实际占用', 'On disk'), 'col-num')}
      <div class="col-num">${tr('预计可释放', 'Est. savings')}</div>
      <div class="col-act">${esc(tr('操作', 'Actions'))}</div>
    </div>
    ${rows}
  </div>`;

  return { subbar, batch: '', body };
}
