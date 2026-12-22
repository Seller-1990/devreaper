import { icons } from '../icons.ts';
import { tr } from '../console/format.ts';
import type { AgentIntegrationItem, LiveState } from '../console/types.ts';

export function isAgentOn(a: AgentIntegrationItem): boolean {
  return Boolean(a.skill_installed || a.mcp_configured || a.hook_configured);
}

export function isAgentConfigured(a: AgentIntegrationItem): boolean {
  return Boolean(
    a.skill_installed &&
      (!a.supports_mcp || a.mcp_configured) &&
      (!a.supports_hook || a.hook_configured),
  );
}

export function agentStatsOf(st: LiveState | null) {
  const all = st?.agent_integrations?.items ?? [];
  const real = all.filter((a) => a.id !== 'agents');
  const universal = all.find((a) => a.id === 'agents') ?? null;
  const detected = real.filter((a) => a.detected);
  const connected = detected.filter(isAgentConfigured);
  const detectedMissing = detected.filter((a) => !isAgentConfigured(a) || !a.skill_up_to_date);
  return { real, universal, detected, connected, detectedMissing };
}

export function connectedLabel(count: number) {
  return tr(`已接入 ${count} 个`, `${count} connected`);
}

export function renderProjectAI() {
  return `<button type="button" class="btn session-setup" data-action="switch-view" data-view="settings" data-filter="agent">
    ${icons.agent(14)}${tr('AI 接入', 'AI setup')}
  </button>`;
}

export function agentPlainDesc(a: AgentIntegrationItem): string {
  switch (a.id) {
    case 'antigravity':
      return tr(
        '对话查盘与可撤回清理 · 实时记录会话 · 侧边栏面板',
        'Chat audit & safe clean · live session tracking · side panel',
      );
    case 'claude':
      return tr(
        '对话查盘与可撤回清理 · 自动防重复建 Python 环境',
        'Chat audit & safe clean · auto-guard duplicate venvs',
      );
    case 'cursor':
    case 'grok':
    case 'muse':
      return tr(
        '对话查盘、归档和清理。新会话自动追踪项目、环境和临时文件。',
        'Audit, archive and clean in chat. Track projects, environments and temp files in new sessions.',
      );
    case 'codex':
      return tr(
        '自动记录项目、环境和临时文件。首次使用请在 Codex 的 Hooks 设置中确认信任。',
        'Track projects, environments and temp files. Review and trust DevReaper in Codex Hooks first.',
      );
    case 'opencode':
      return tr(
        '自动记录项目空间变化，也能在对话中查占用、归档和清理。',
        'Track project disk usage automatically. Check usage, archive or clean from chat.',
      );
    case 'pi':
      return tr(
        '桌面版和命令行版都能自动记录本机项目的空间变化。接入后请重载 Pi。',
        'Track local project disk usage in Pi Desktop and CLI. Reload Pi after setup.',
      );
    case 'dsh':
      return tr(
        '自动记录本机命令和文件写入带来的空间变化。接入后请重启 DeepSeek Harness。',
        'Track local disk changes from commands and file writes. Restart DeepSeek Harness after setup.',
      );
    default:
      return tr('按需加载 DevReaper 能力', 'On-demand DevReaper skill');
  }
}
