import { icons } from '../icons.ts';
import { esc, tr } from '../console/format.ts';
import { ui } from '../console/store.ts';
import type { AgentIntegrationItem, LiveState, SettingsView } from '../console/types.ts';
import {
  agentPlainDesc, agentStatsOf, connectedLabel, isAgentConfigured, isAgentOn,
} from './agent-status.ts';
import { renderNum, renderSwitch } from './settings-controls.ts';

export function renderAgentSettings(
  st: LiveState, cfg: SettingsView, agStats: ReturnType<typeof agentStatsOf>,
) {
  const integrations = st.agent_integrations;
  const realAgents = agStats.real;
  const universalAgent = agStats.universal;
  const connectedCount = agStats.connected.length;

  const binPath = integrations?.binary_path || 'devreaper';
  const primaryAgents = realAgents.filter((a) => a.detected || isAgentOn(a));
  const otherAgents = realAgents.filter((a) => !a.detected && !isAgentOn(a));
  const visibleAgents = ui.showAllAgents || primaryAgents.length === 0 ? realAgents : primaryAgents;

  const renderAgentRow = (a: AgentIntegrationItem): string => {
    const busy =
      ui.busyKey === `setup:${a.id}` ||
      ui.busyKey === 'setup:all' ||
      ui.busyKey === `skill:${a.id}` ||
      ui.busyKey === 'skill:all';
    const on = isAgentOn(a);
    const full = isAgentConfigured(a);
    const partial = on && (!full || !a.skill_up_to_date);
    const pluginLocked = Boolean(a.managed_by_plugin);
    const expanded = ui.expandedAgentId === a.id;

    const trackingBadge = a.supports_hook && a.hook_configured && st.recorded_agents
      ? !cfg.session_enabled
        ? tr('追踪已关闭', 'Tracking off')
        : st.recorded_agents.includes(a.id) ? tr('有会话记录', 'Sessions recorded') : tr('待首次记录', 'Awaiting first session')
      : '';
    const statusBadge = pluginLocked
      ? `<span class="agent-pill ok">${esc(tr('在插件中管理', 'Manage in plugin'))}</span>`
      : partial
        ? `<span class="agent-pill warn">${esc(!full ? tr('待补齐', 'Partial') : tr('可更新', 'Update'))}</span>`
        : !a.detected
          ? `<span class="agent-pill">${esc(tr('本机未检测到', 'Not detected'))}</span>`
          : '';

    const detailItems: string[] = [];
    detailItems.push(
      `<span class="agent-detail-chip ${a.skill_installed && a.skill_up_to_date ? 'ok' : a.skill_installed ? 'warn' : ''}">${esc(
        a.skill_installed
          ? a.skill_up_to_date
            ? tr('Skill 规则 · 已就绪', 'Skill · Ready')
            : tr('Skill 规则 · 有更新', 'Skill · Outdated')
          : tr('Skill 规则 · 未开启', 'Skill · Off'),
      )}</span>`,
    );
    if (a.supports_mcp) {
      detailItems.push(
        `<span class="agent-detail-chip ${a.mcp_configured ? 'ok' : ''}">${esc(
          a.mcp_configured ? tr('MCP 工具 · 已接入', 'MCP Tools · On') : tr('MCP 工具 · 未接入', 'MCP Tools · Off'),
        )}</span>`,
      );
    }
    if (a.supports_hook) {
      detailItems.push(
        `<span class="agent-detail-chip ${a.hook_configured ? 'ok' : ''}">${esc(
          a.hook_configured ? tr('会话 Hook · 已配置', 'Hooks · Configured') : tr('会话 Hook · 未配置', 'Hooks · Not configured'),
        )}</span>`,
      );
    }

    return `<div class="agent-item-wrap ${a.detected || on ? '' : 'undetected'}">
      <div class="agent-row">
        <div class="agent-info">
          <div class="agent-title-line">
            <span class="dot ${full ? 'ok' : partial ? 'warn' : ''}"></span>
            <span class="agent-name">${esc(a.name)}</span>
            ${statusBadge}
            ${trackingBadge ? `<span class="agent-pill">${trackingBadge}</span>` : ''}
          </div>
          <div class="agent-desc">${esc(agentPlainDesc(a))}</div>
        </div>
        <div class="agent-acts">
          ${
            partial && !pluginLocked
              ? `<button class="btn btn-xs btn-warn-soft" ${busy ? 'disabled' : ''} data-action="setup-agent" data-target="${esc(a.id)}">${esc(busy ? tr('同步中…', 'Syncing…') : full ? tr('更新', 'Update') : tr('补齐', 'Complete'))}</button>`
              : ''
          }
          <button class="icon-btn ${expanded ? 'active' : ''}" data-action="toggle-agent-detail" data-target="${esc(a.id)}" title="${esc(tr('查看配置细节与文件位置', 'Inspect setup details & file paths'))}">${expanded ? icons.chevronUp(12) : icons.chevronDown(12)}</button>
          <button
            class="switch ${on ? 'on' : ''}"
            role="switch"
            aria-checked="${on}"
            ${busy || pluginLocked ? 'disabled' : ''}
            data-action="${on ? 'ask-agent-disconnect' : 'setup-agent'}"
            data-target="${esc(a.id)}"
            data-name="${esc(a.name)}"
            title="${esc(
              pluginLocked
                ? tr('由 Antigravity 插件托管，请在插件管理器中启停', 'Managed by Antigravity plugin — toggle in Plugins Manager')
                : on
                  ? tr(`点击安全断开 ${a.name}（保留原有配置）`, `Disconnect ${a.name} safely`)
                  : tr(`点击一键接入 ${a.name}（改前自动备份）`, `Connect ${a.name} with auto-backup`),
            )}"
          ></button>
        </div>
      </div>
      ${
        expanded
          ? `<div class="agent-detail-drawer">
              <div class="agent-detail-chips">${detailItems.join('')}</div>
              <div class="agent-detail-foot">
                <span class="agent-path" title="${esc(a.skill_path)}">${esc(a.skill_short_path)}</span>
                <div class="agent-detail-btns">
                  ${
                    a.skill_installed
                      ? `<button class="btn btn-xs btn-ghost" data-action="reveal" data-path="${esc(a.skill_path)}">${icons.folderOpen(12)}<span>${esc(tr('访达定位', 'Reveal'))}</span></button>`
                      : ''
                  }
                  ${
                    !pluginLocked
                      ? `<button class="btn btn-xs btn-ghost" ${busy ? 'disabled' : ''} data-action="setup-agent" data-target="${esc(a.id)}">${icons.refresh(11)}<span>${esc(tr('重新同步', 'Re-sync'))}</span></button>`
                      : ''
                  }
                </div>
              </div>
            </div>`
          : ''
      }
    </div>`;
  };

  const jsonEscBin = binPath.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
  const snippetCode =
    ui.agentSnippetTab === 'mcp'
      ? `{\n  "mcpServers": {\n    "devreaper": {\n      "command": "${jsonEscBin}",\n      "args": ["mcp"]\n    }\n  }\n}`
      : ui.agentSnippetTab === 'codex'
        ? `[mcp_servers.devreaper]\ncommand = "${jsonEscBin}"\nargs = ["mcp"]`
        : `# 一键为本机已检测到的 Agent 合并配置 Skill + MCP + Hook（自动备份原文件）\ndevreaper setup --dry-run\ndevreaper setup\n\n# 事前工作区环境与 Git Worktree 重复环境诊断\ndevreaper env advise --workspace . --json\n\n# 跨会话全文检索历史实验归档\ndevreaper archive search "sharpe" --json`;
  const snippetCopied = ui.copiedPath === snippetCode;
  const promptCards = [
    {
      tone: 'blue',
      icon: icons.disk(19),
      title: tr('整机磁盘体检', 'Full Disk Audit'),
      tag: tr('只读不删', 'Read-only'),
      prompt: tr(
        '用 DevReaper 帮我检查磁盘余量、临时目录和长期闲置的虚拟环境，先列出清理建议，不要直接删。',
        'Use DevReaper to audit free disk space, temp directories, and stale virtual environments. Show a dry-run plan first without deleting anything.',
      ),
    },
    {
      tone: 'teal',
      icon: icons.search(19),
      title: tr('托管长任务', 'Run an experiment'),
      tag: tr('复用环境', 'Reuse'),
      prompt: tr(
        '先检查可复用的环境和历史结果。按 DevReaper 的托管和归档设置运行这次实验，只归档值得复用的成果。拿不准就保留现场。',
        'Check existing environments and past results. Follow DevReaper’s management and archiving settings for this experiment. Archive only reusable findings. Keep the folder if unsure.',
      ),
    },
    {
      tone: 'amber',
      icon: icons.archive(19),
      title: tr('先归档再清理', 'Archive & Clean'),
      tag: tr('可撤回', 'Reversible'),
      prompt: tr(
        '把这次跑完的临时目录用 DevReaper 归档保存核心结果和结论，再把原目录安全移入隔离仓。',
        'Use DevReaper to archive the key outputs and summary from this temp run directory, then move the original directory into reversible Quarantine.',
      ),
    },
  ];

  const universalOn = Boolean(universalAgent?.skill_installed);
  const universalBusy =
    ui.busyKey === 'setup:agents' || ui.busyKey === 'skill:agents' || ui.busyKey === 'setup:all';
  const skillMdCopied = ui.copiedPath === '__skill_md__';
  const allDetectedReady = agStats.detected.length > 0 && agStats.detectedMissing.length === 0;

  return `<section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title">
          <span class="sg-icon t-accent">${icons.terminal(13)}</span>
          <span>${esc(tr('本机 AI 工具', 'Local AI Tools'))}</span>
          <span class="agent-pill ${connectedCount ? 'ok' : ''}">${connectedLabel(connectedCount)}</span>
        </span>
        <button class="btn btn-xs ${allDetectedReady ? '' : 'btn-primary'}" ${ui.busyKey === 'setup:all' ? 'disabled' : ''} data-action="setup-agent" data-target="all">
          ${allDetectedReady ? icons.refresh(11) : icons.check(12)}
          <span>${esc(
            ui.busyKey === 'setup:all'
              ? tr('正在开启...', 'Connecting...')
              : allDetectedReady
                ? tr('重新同步', 'Re-sync All')
                : tr('全部开启', 'Connect All'),
          )}</span>
        </button>
      </div>
      <div class="settings-card">
        <div class="agent-reassure">${esc(
          tr(
            '接入前会备份配置。支持自动追踪的工具会显示是否已有会话记录。',
            'Connecting backs up your configuration. Tools with tracking show whether any sessions have been recorded.',
          ),
        )}</div>
        ${visibleAgents.map(renderAgentRow).join('')}
        ${
          otherAgents.length > 0 && primaryAgents.length > 0
            ? `<button class="agent-more-toggle" data-action="toggle-all-agents">
                ${ui.showAllAgents ? icons.chevronUp(11) : icons.chevronDown(11)}
                <span>${esc(
                  ui.showAllAgents
                    ? tr('收起未检测到的客户端', 'Hide undetected clients')
                    : tr(`查看其他支持的 AI 客户端 (${otherAgents.length})`, `Show ${otherAgents.length} more supported AI client(s)`),
                )}</span>
              </button>`
            : ''
        }
      </div>
    </section>

    <section class="settings-group prompt-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-ok">${icons.clean(13)}</span>${esc(tr('连完直接这样问 AI', 'Try Asking Your AI'))}</span>
        <span class="settings-group-hint">${esc(
          ui.canSendMessage
            ? tr('点击卡片发送到当前对话', 'Select a card to send it to this chat')
            : tr('点击卡片复制，粘贴到 AI 对话即可', 'Select a card to copy, then paste into your AI chat'),
        )}</span>
      </div>
      <div class="prompt-grid">
        ${promptCards
          .map((p) => {
            const isDone = ui.copiedPath === p.prompt;
            const actionIcon = isDone ? icons.check(14) : ui.canSendMessage ? icons.send(14) : icons.copy(14);
            const actionText = isDone
              ? ui.promptWasSent
                ? tr('已发送', 'Sent')
                : tr('已复制', 'Copied')
              : ui.canSendMessage
                ? tr('发送到对话', 'Send to chat')
                : tr('复制提问', 'Copy prompt');
            return `<button type="button" class="prompt-card t-${p.tone} ${isDone ? 'copied' : ''}" data-action="send-or-copy-prompt" data-prompt="${esc(p.prompt)}">
              <span class="prompt-card-title">${p.icon}${esc(p.title)}</span>
              <span class="prompt-card-body">${esc(p.prompt)}</span>
              <span class="prompt-card-footer">
                <span>${esc(p.tag)}</span>
                <span class="prompt-card-action">${actionIcon}${esc(actionText)}</span>
              </span>
            </button>`;
          })
          .join('')}
      </div>
    </section>

    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-teal">${icons.box(13)}</span>${esc(tr('其他 AI 工具（通用通道）', 'Other AI Tools (Universal)'))}</span>
        <button class="btn btn-xs" ${ui.busyKey === 'copy:skill' ? 'disabled' : ''} data-action="copy-universal-skill">
          ${skillMdCopied ? icons.check(12) : icons.copy(12)}
          <span>${esc(skillMdCopied ? tr('已复制规则', 'Copied') : tr('复制通用规则', 'Copy Universal Rules'))}</span>
        </button>
      </div>
      <div class="settings-card">
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">
              <span>${esc(tr('开启通用技能目录', 'Enable Universal Skill Directory'))}</span>
              <code class="compat-code">~/.agents/skills/</code>
            </span>
            <span class="setting-desc">${esc(
              tr(
                '一份安装多端共享，自动兼容 Windsurf、Cline、Roo Code、Amp、Copilot CLI、Gemini CLI 等工具；未列出工具点右上角「复制通用规则」粘贴到规则即可。',
                'Install once for Windsurf, Cline, Roo Code, Amp, Copilot CLI, Gemini CLI & any client reading ~/.agents/skills/; or click "Copy Universal Rules" for custom tools.',
              ),
            )}</span>
          </div>
          <div class="setting-ctrl">
            <button
              class="switch ${universalOn ? 'on' : ''}"
              role="switch"
              aria-checked="${universalOn}"
              ${universalBusy ? 'disabled' : ''}
              data-action="${universalOn ? 'ask-agent-disconnect' : 'setup-agent'}"
              data-target="agents"
              data-name="${esc(tr('通用技能目录 (~/.agents/skills/)', 'Universal Skill Directory (~/.agents/skills/)'))}"
              title="${esc(universalOn ? tr('点击移除 ~/.agents/skills/devreaper', 'Remove universal skill') : tr('点击写入 ~/.agents/skills/devreaper/SKILL.md', 'Install universal skill'))}"
            ></button>
          </div>
        </div>
        <button class="agent-disclosure-btn" data-action="toggle-manual-config">
          <span>${esc(tr('高级：手动配置代码（CLI 命令 / MCP JSON / Codex 和 Grok TOML）', 'Advanced: Manual Config Snippets (CLI / MCP JSON / Codex and Grok TOML)'))}</span>
          ${ui.showManualAgentConfig ? icons.chevronUp(12) : icons.chevronDown(12)}
        </button>
        ${
          ui.showManualAgentConfig
            ? `<div class="snippet-card-body">
                <div class="snippet-head-inline">
                  <div class="seg-control">
                    <button class="seg-opt ${ui.agentSnippetTab === 'cli' ? 'active' : ''}" data-action="set-agent-snippet" data-tab="cli">CLI</button>
                    <button class="seg-opt ${ui.agentSnippetTab === 'mcp' ? 'active' : ''}" data-action="set-agent-snippet" data-tab="mcp">MCP JSON</button>
                    <button class="seg-opt ${ui.agentSnippetTab === 'codex' ? 'active' : ''}" data-action="set-agent-snippet" data-tab="codex">Codex / Grok TOML</button>
                  </div>
                  <button class="btn btn-xs" data-action="copy-path" data-path="${esc(snippetCode)}">
                    ${snippetCopied ? icons.check(12) : icons.copy(12)}
                    <span>${esc(snippetCopied ? tr('已复制', 'Copied') : tr('复制代码', 'Copy'))}</span>
                  </button>
                </div>
                <div class="code-snippet-wrap">
                  <pre class="code-snippet-pre">${esc(snippetCode)}</pre>
                </div>
              </div>`
            : ''
        }
      </div>
    </section>

    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-blue">${icons.shieldCheck(13)}</span>${esc(tr('自动防护', 'Automatic Safeguards'))}</span>
      </div>
      <div class="settings-card">
        ${renderSwitch(
          'session.enabled',
          cfg.session_enabled,
          tr('自动记录 AI 会话产出', 'Track AI Session Outputs'),
          tr('按对话归因新建的环境与临时文件，方便随时一键清理', 'Group created environments & temp files per chat for easy cleanup'),
        )}
        ${renderSwitch(
          'session.auto_manage_tasks',
          cfg.session_enabled && cfg.session_auto_manage_tasks,
          tr('自动托管长任务', 'Automatically manage long jobs'),
          cfg.session_enabled
            ? tr('由 Agent 判断何时托管回测、训练等任务，复用环境并监测临时文件占用。', 'Let the agent choose which long jobs to manage, reuse environments and monitor temporary storage.')
            : tr('请先开启会话记录。', 'Enable session tracking first.'),
          !cfg.session_enabled,
        )}
        ${renderSwitch(
          'session.auto_archive_tasks',
          cfg.session_auto_archive_tasks,
          tr('智能归档任务成果', 'Smart archiving'),
          cfg.session_auto_archive_tasks
            ? tr('由 Agent 挑选值得复用的成果。仅有临时文件时可直接隔离，拿不准就保留现场。', 'Agents select reusable results to archive. Verified scratch can go straight to quarantine. Uncertain runs stay in place.')
            : tr('保留整个任务目录，不自动归档或隔离。仍可手动归档。', 'Keep the entire task folder without automatic archiving or quarantine. Manual archiving stays available.'),
        )}
        ${renderSwitch(
          'session.guard_duplicate_venv',
          cfg.session_guard_duplicate_venv,
          tr('防重复建 Python 环境', 'Guard Duplicate Python Venvs'),
          tr('项目已有 .venv 时，AI 再新建前先弹窗提醒复用', 'Prompt before an AI creates another venv in the same project'),
        )}
        <button class="agent-disclosure-btn" data-action="toggle-session-thresholds">
          <span>${esc(
            tr(
              `高级阈值（提醒步长 ${cfg.session_temp_delta_hint_mb} MiB · 单会话预警 ${cfg.session_tmp_warn_gb} GiB · 保留 ${cfg.session_retention_days} 天）`,
              `Advanced Thresholds (${cfg.session_temp_delta_hint_mb} MiB delta · ${cfg.session_tmp_warn_gb} GiB warn · ${cfg.session_retention_days}d keep)`,
            ),
          )}</span>
          ${ui.showSessionThresholds ? icons.chevronUp(12) : icons.chevronDown(12)}
        </button>
        ${
          ui.showSessionThresholds
            ? `${renderNum(
                'session.temp_delta_hint_mb',
                cfg.session_temp_delta_hint_mb,
                'MiB',
                5,
                2048,
                5,
                tr('增量提醒阈值', 'Growth Hint Delta'),
                tr('5–2048 MiB · 临时产出每增长一次提醒', '5–2048 MiB · temp growth delta'),
              )}
              ${renderNum(
                'session.session_tmp_warn_gb',
                cfg.session_tmp_warn_gb,
                'GiB',
                0.1,
                100,
                0.5,
                tr('单会话预警上限', 'Session Temp Warn'),
                tr('0.1–100 GiB · 超限提醒归档清理', '0.1–100 GiB · archive & reap reminder'),
              )}
              ${renderNum(
                'session.retention_days',
                cfg.session_retention_days,
                tr('天', 'days'),
                1,
                90,
                1,
                tr('账本保留天数', 'Ledger Retention'),
                tr('1–90 天 · 到期自动清理', '1–90d · auto-prune old ledgers'),
              )}`
            : ''
        }
      </div>
    </section>`;
}
