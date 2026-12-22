import type { FileState } from '../cleanup.ts';
import { icons } from '../icons.ts';
import { agentName, type Link, type LinkedEnv, type LinkedTemp, type SessionView } from '../sessions.ts';
import { confMeta, esc, fmtBytes, shortDateTime, sourceMeta, tr } from '../console/format.ts';
import { ui } from '../console/store.ts';
import type { LiveState } from '../console/types.ts';
import { renderInlinePathBar, renderPathBlock, renderScanProcesses } from './controls.ts';

export function sessionAgent(s: SessionView) {
  return agentName(s.agent, tr('来源未记录', 'Unknown agent'));
}

export function usageProjectCount(st: LiveState) {
  if (st.sessions.length && ui.usageSummary) return ui.usageSummary.projectRoots.size;
  return st.usage_project_count ?? 0;
}

function sessionProjectNames(s: SessionView) {
  return s.workspace_paths.length
    ? s.workspace_paths.map(path => ui.sessionList?.projects.get(path)?.name || path)
    : [s.workspace_label || tr('未知项目', 'Unknown project')];
}

function sessionProject(s: SessionView) {
  return sessionProjectNames(s).join(' + ');
}

function sessionProvenance(s: SessionView) {
  if (!s.agent) return tr('未记录来源', 'No source recorded');
  return s.agent_inferred ? tr('按本机会话目录匹配', 'Matched local session folder') : tr('由接入工具记录', 'Recorded by hook');
}

function envStatus(links: Link[]) {
  // A session-start scan is weaker evidence than a command referencing this path.
  if (links.some(l => l.source === 'created_in_session')) return sourceMeta('created_in_session');
  if (links.some(l => l.source === 'active_in_cmd')) return sourceMeta('active_in_cmd');
  return sourceMeta('pre_existing');
}

function tempStatus(links: Link[]) {
  return confMeta(links.some(l => l.source === 'exact') ? 'exact' : 'inferred');
}

export function renderSessionOwner(links: Link[], path: string) {
  // Keep other users of this directory visible even inside a single conversation.
  const owners = ui.usageGroup?.exclusivePaths.has(path) || ui.usageGroup?.sharedPaths.has(path)
    ? [...(ui.usageSummary?.owners.get(path)?.values() ?? [])] : [];
  const projects = [...new Set(owners.length
    ? owners.map(o => ui.sessionList?.projects.get(o.project)?.name || o.project.split(/[\\/]/).pop() || o.project)
    : links.flatMap(l => sessionProjectNames(l.session)))];
  const used = links.filter(l => l.source === 'active_in_cmd' || l.source === 'created_in_session');
  const agents = [...new Set(owners.length
    ? owners.map(o => agentName(o.agent, tr('未知来源', 'Unknown agent')))
    : (used.length ? used : links).map(l => sessionAgent(l.session)))].join(' / ');
  const count = new Set(links.map(l => l.session.conversation_id)).size;
  const agentLabel = `Agent · ${agents}`;
  const separator = tr('、', ', ');
  const projectLabel = `${tr('项目', 'Project')} · ${projects.join(separator)}`;
  const countLabel = tr(`${count} 条会话`, `${count} sessions`);
  return `<div class="session-owner">
    <span class="session-agent" title="${esc(agentLabel)}" aria-label="${esc(agentLabel)}">
      ${icons.agent(14)}<span>${esc(agents)}</span>
    </span>
    <span class="session-project" title="${esc(projectLabel)}" aria-label="${esc(projectLabel)}">
      ${icons.folder(14)}<span>${esc(projects[0])}${projects.length > 1
        ? `<span class="project-rest">${esc(separator + projects.slice(1).join(separator))}</span>` : ''}</span>
      ${projects.length > 1 ? `<span class="project-more">+${projects.length - 1}</span>` : ''}
    </span>
    ${count > 1 ? `<span class="session-count" title="${countLabel}">
      <span>${countLabel}</span><span class="session-count-short">${icons.layers(12)} ${count}</span>
    </span>` : ''}
  </div>`;
}

function measuredGrowth(s: SessionView, path?: string) {
  const values = s.growth?.filter(g => g.samples && (!path || g.path === path));
  if (!values?.length) return tr('累计新增未记录', 'No growth data');
  const bytes = values.reduce((sum, g) => sum + g.added_bytes, 0);
  return tr(`累计新增 ${fmtBytes(bytes)}`, `${fmtBytes(bytes)} added in total`);
}

function renderSessionLinks(links: Link[], path: string) {
  const entries = links.map(({ session: s, source, tool }) => {
    const detail = tool == null ? sourceMeta(source).text : [confMeta(source).text, tool].filter(Boolean).join(' · ');
    return `<button class="session-option" data-action="choose-session" data-conversation="${esc(s.conversation_id)}"
        title="${esc([s.workspace_paths.join(', '), s.conversation_id, sessionProvenance(s)].join(' · '))}">
      <span><strong class="session-agent">${esc(sessionAgent(s))}</strong> · ${esc(sessionProject(s))}</span>
      <span>${esc(shortDateTime(s.updated_at))} · ${esc(detail)} · ${measuredGrowth(s, path)}</span>
    </button>`;
  }).join('');
  const inferred = links.some(l => l.session.agent_inferred);
  return `<div class="insp-block session-links">
    <div class="insp-label">${tr('关联会话 · 点击单独查看', 'Linked sessions · Select to filter')}</div>
    <div class="session-links-list">${entries}</div>
    ${links.some(l => l.source === 'pre_existing') ? `<small>${tr('“仅检测到”表示项目里已有这个环境，没有记录到 Agent 使用它。', 'Detected means the environment was present without recorded use by this agent.')}</small>` : ''}
    ${inferred ? `<small>${tr('旧记录的 Agent 通过本机会话 ID 匹配。', 'Agent for older records matched by local session ID.')}</small>` : ''}
  </div>`;
}

function fileGuidance(reason: FileState) {
  switch (reason) {
    case 'checking': return [tr('检查中', 'Checking'), tr('扫描完成后会自动更新可清理范围。', 'Cleanup options appear after the scan.')];
    case 'removed': return [tr('已移除', 'Removed'), tr('文件已不在原路径，历史记录会保留。', 'The file is gone. Its history remains available.')];
    case 'protected': return [tr('已保护', 'Protected'), tr('保护规则会阻止清理这个路径。', 'A protection rule prevents cleanup here.')];
    case 'shared': return [tr('跨项目共用', 'Shared'), tr('其他项目也在用这份文件。请在「跨项目共用」中单独查看。', 'Other projects use these files. Review them in Shared across projects.')];
    case 'running': return [tr('使用中', 'In use'), tr('有进程或定时任务在使用这个路径。使用结束后重新扫描。', 'A process or scheduled task uses this path. Scan again when it is idle.')];
    case 'active': return [tr('近期活跃', 'Recently used'), tr('这个环境近期用过，已从一键清理中排除。', 'This environment was used recently and is excluded from automatic selection.')];
    case 'read_only': return [tr('仅统计', 'View only'), tr('无法确认所有文件都能重新生成，已排除在清理范围外。', 'Some files may be irreplaceable. This directory is excluded from cleanup.')];
    case 'eligible': return [tr('可清理', 'Cleanable'), tr('确认后移入隔离仓，清空前可以还原。', 'After confirmation, you can restore this item until the vault is emptied.')];
    case 'cooling': return [tr('最近写入', 'Recently modified'), tr('文件最近有改动，暂时保留，稍后可重新扫描。', 'Recently changed files are kept. Scan again later.')];
    case 'latest': return [tr('保留最新', 'Latest kept'), tr('这是同组最新的文件，已自动保留。', 'The latest file in this group is kept automatically.')];
    default: return [tr('暂时保留', 'Keep for now'), tr('当前扫描没有确认这个路径可以安全清理。', 'The scan could not confirm that this path is safe to clean.')];
  }
}

export function linkedState(file: LinkedEnv | LinkedTemp): FileState {
  if (!file.exists) return 'removed';
  if (file.protected) return 'protected';
  return ui.usageGroup ? ui.fileState(ui.usageGroup, file.path) : 'unverified';
}

export function stateBadge(reason: FileState) {
  const [title, hint] = fileGuidance(reason);
  const icon = reason === 'protected' ? icons.shieldCheck(13) : reason === 'running' ? icons.lock(12)
    : reason === 'eligible' ? icons.check(13) : reason === 'shared' ? icons.layers(13) : '';
  return `<span class="file-state ${reason}" title="${esc(hint)}">${icon}${esc(title)}</span>`;
}

export function renderLinkedInspector(file: LinkedEnv | LinkedTemp, inline: boolean) {
  const env = 'kind' in file;
  const scanned = file.exists && ui.hostScan
    ? (env ? ui.hostScan.envs : ui.hostScan.tmp_entries).find(item => item.path === file.path)
    : undefined;
  const type = env ? 'env' : 'tmp';
  const reason = linkedState(file);
  const [label, hint] = fileGuidance(reason);
  const path = esc(file.path);
  const name = esc(file.name);
  const disabled = ui.busyKey ? 'disabled' : '';
  const eligible = reason === 'eligible';
  const tools = [...new Set(file.links.map(l => l.tool).filter(Boolean))].join(' / ');
  const association = env ? envStatus(file.links).text : tempStatus(file.links).text;
  const metadata = env ? [file.kind, association] : [tools, file.group_key, association];
  const actions = !file.exists ? '' : `<div class="project-actions">
    ${reason === 'active' && env ? `<button class="btn" data-action="jump-item" data-view="envs" data-row-key="env:${path}">${tr('查看环境', 'Review environment')}${icons.chevronRight(12)}</button>` : ''}
    ${eligible ? `<button class="btn btn-ok" ${disabled} data-action="ask-q-${type}" data-path="${path}" data-name="${name}" data-size="${file.size_bytes}">${icons.vault(13)}${tr('移入隔离仓', 'Quarantine')}</button>` : ''}
    <button class="btn" ${disabled} data-action="protect-${type}" ${env ? `data-path="${path}"` : `data-pattern="${name}"`}>${file.protected ? icons.shieldCheck(13) : icons.shield(13)}${file.protected ? tr('移出保护', 'Unprotect') : tr('保护', 'Protect')}</button>
    ${!env && ui.canSendMessage ? `<button class="btn" ${disabled} data-action="archive" data-path="${path}">${icons.archive(13)}${tr('让 Agent 归档', 'Archive via agent')}</button>` : ''}
  </div>`;
  return `<div class="project-inspector ${inline ? 'inline-detail-inner' : ''}">
    ${inline ? '' : `<div class="insp-head">
      <div class="insp-eyebrow">${stateBadge(reason)}</div>
      <div class="insp-title">${name}</div>
      <div class="insp-size-big">${file.exists ? fmtBytes(file.size_bytes) : esc(label)}</div>
    </div>`}
    <div class="insp-block project-explanation">
      <div>${esc(hint)}</div>${renderScanProcesses(scanned)}${actions}
    </div>
    ${inline ? renderInlinePathBar(file.path, file.exists) : renderPathBlock(file.path)}
    ${renderSessionLinks(file.links, file.path)}
    <details class="project-more-info" data-ui-key="more:${type}:${path}:${inline}">
      <summary>${tr('更多信息与操作', 'More details and actions')}</summary>
      <div>${esc(metadata.filter(Boolean).join(' · '))}</div>
      ${eligible ? `<button class="btn-danger-link" ${disabled} data-action="ask-purge-${type}" data-path="${path}" data-name="${name}" data-size="${file.size_bytes}">${icons.trash(12)}${tr('永久删除…', 'Delete permanently…')}</button>` : ''}
    </details>
  </div>`;
}
