import { isBuildOutput } from './envs.ts';
export { isBuildOutput };

export interface EnvView {
  dev_id?: number;
  path: string;
  short_path: string;
  name: string;
  kind: string;
  size_bytes: number;
  source: string;
  exists: boolean;
  protected: boolean;
}

export interface TempView {
  dev_id?: number;
  path: string;
  name: string;
  group_key: string;
  size_bytes: number;
  is_dir: boolean;
  confidence: string;
  origin_tool: string;
  exists: boolean;
  protected: boolean;
}

export interface Growth {
  project: string;
  path: string;
  added_bytes: number;
  samples: number;
  skipped: number;
}

export interface SessionView {
  growth?: Growth[];
  conversation_id: string;
  agent?: string | null;
  agent_inferred?: boolean;
  workspace_label: string;
  workspace_paths: string[];
  project_roots?: Record<string, string>;
  updated_at: string;
  live_env_bytes: number;
  live_temp_bytes: number;
  live_env_count: number;
  live_temp_count: number;
  envs: EnvView[];
  temps: TempView[];
}

export interface Link {
  session: SessionView;
  source: string;
  tool?: string;
}

export type LinkedEnv = EnvView & { links: Link[] };
export type LinkedTemp = TempView & { links: Link[] };

interface Filters {
  projects: ReadonlySet<string>;
  agent: string;
  conversation: string;
  query: string;
  hideCleaned: boolean;
  kind: string;
  exclusivePaths?: ReadonlySet<string>;
  sharedPaths?: ReadonlySet<string>;
  cleanPaths?: ReadonlySet<string>;
}

export function agentName(agent: string | null | undefined, unknown: string) {
  switch (agent) {
    case 'antigravity': return 'Antigravity';
    case 'claude': return 'Claude Code';
    case 'cursor': return 'Cursor';
    case 'grok': return 'Grok Build';
    case 'muse': return 'Muse Code';
    case 'codex': return 'Codex';
    case 'opencode': return 'OpenCode';
    case 'pi': return 'Pi';
    case 'dsh': return 'DeepSeek Harness';
    default: return !agent || agent === 'unknown' ? unknown : agent;
  }
}

function recordedWorkspaces(s: SessionView) {
  const paths = new Set([...s.workspace_paths, ...(s.growth || []).map(g => g.project)]);
  return paths.size ? [...paths] : [s.workspace_label || 'workspace'];
}

function projectRoot(s: SessionView, path: string) {
  return s.project_roots?.[path] ?? path;
}

function roots(s: SessionView) {
  return [...new Set(recordedWorkspaces(s).map(path => projectRoot(s, path)))];
}

export function groupSessions(sessions: SessionView[], filters: Filters) {
  const projects = new Map<string, { name: string; count: number }>();
  const repeatedNames = new Set<string>();
  const seenNames = new Set<string>();
  for (const s of sessions) {
    for (const path of roots(s)) {
      const existing = projects.get(path);
      if (existing) {
        existing.count++;
        continue;
      }
      const name = path.split(/[\\/]/).filter(Boolean).pop() || path;
      if (seenNames.has(name)) repeatedNames.add(name);
      seenNames.add(name);
      projects.set(path, { name, count: 1 });
    }
  }
  for (const [path, project] of projects) {
    if (repeatedNames.has(project.name)) project.name = path;
  }
  const projectSessions = sessions.filter(s =>
    !filters.projects.size || roots(s).some(p => filters.projects.has(p)),
  );
  const agents = new Map<string, number>();
  for (const s of projectSessions) {
    const id = s.agent || 'unknown';
    agents.set(id, (agents.get(id) || 0) + 1);
  }
  const choices = projectSessions.filter(s => !filters.agent || (s.agent || 'unknown') === filters.agent);
  const current = choices.find(s => s.conversation_id === filters.conversation);
  const scope = filters.conversation ? (current ? [current] : []) : choices;
  const query = filters.query.trim().toLowerCase();
  const matches = (...fields: string[]) => fields.some(v => v.toLowerCase().includes(query));
  const envMap = new Map<string, LinkedEnv>();
  const tempMap = new Map<string, LinkedTemp>();
  const confirmedOnly = ['current', 'recorded', 'clean', 'shared', 'exclusive'].includes(filters.kind);
  for (const s of scope) {
    const whole = !query || matches(s.conversation_id, s.workspace_label, ...s.workspace_paths,
      agentName(s.agent, 'unknown'), s.agent || '未记录');
    for (const e of s.envs) {
      if (confirmedOnly && !directlyLinked(e)) continue;
      if (filters.hideCleaned && !e.exists) continue;
      if (!whole && !matches(e.name, e.path, e.kind)) continue;
      const row: LinkedEnv = envMap.get(e.path) ?? { ...e, links: [] };
      row.protected ||= e.protected;
      row.links.push({ session: s, source: e.source });
      envMap.set(e.path, row);
    }
    for (const t of s.temps) {
      if (confirmedOnly && !directlyLinked(t)) continue;
      if (filters.hideCleaned && !t.exists) continue;
      if (!whole && !matches(t.name, t.path, t.group_key, t.origin_tool)) continue;
      const row: LinkedTemp = tempMap.get(t.path) ?? { ...t, links: [] };
      row.protected ||= t.protected;
      row.links.push({ session: s, source: t.confidence, tool: t.origin_tool });
      tempMap.set(t.path, row);
    }
  }
  // An environment inside a temp root may also have been tracked as a temp item.
  // Keep a single action target and retain both sets of attribution evidence.
  for (const [path, env] of envMap) {
    const temp = tempMap.get(path);
    if (temp) {
      env.links.push(...temp.links);
      env.protected ||= temp.protected;
      tempMap.delete(path);
    }
  }
  const bySize = (a: EnvView | TempView, b: EnvView | TempView) =>
    Number(b.exists) - Number(a.exists) || b.size_bytes - a.size_bytes || a.path.localeCompare(b.path);
  const visible = (row: EnvView | TempView) => {
    if (filters.kind === 'current') return row.exists && (filters.exclusivePaths?.has(row.path) || filters.sharedPaths?.has(row.path));
    if (filters.kind === 'exclusive') return row.exists && filters.exclusivePaths?.has(row.path);
    if (filters.kind === 'shared') return row.exists && filters.sharedPaths?.has(row.path);
    if (filters.kind === 'clean') return row.exists && filters.cleanPaths?.has(row.path);
    return true;
  };
  const envs = filters.kind === 'tmp' ? [] : [...envMap.values()].filter(visible).sort((a, b) =>
    Number(isBuildOutput(a)) - Number(isBuildOutput(b)) || bySize(a, b));
  const temps = filters.kind === 'envs' ? [] : [...tempMap.values()].filter(visible).sort(bySize);
  const sum = (rows: (EnvView | TempView)[]) => rows.reduce((n, r) => n + (r.exists ? r.size_bytes : 0), 0);
  const envBytes = sum(envs);
  const tempBytes = sum(temps);
  return {
    projects, agents, choices, current, envs, temps, envBytes, tempBytes, bytes: envBytes + tempBytes,
    sessionCount: sessions.length,
    projectCount: new Set(scope.flatMap(roots).filter(p => !filters.projects.size || filters.projects.has(p))).size,
    conversationCount: scope.length,
    envCount: envMap.size, tempCount: tempMap.size,
  };
}

export type SessionListing = ReturnType<typeof groupSessions>;

interface AgentSetup {
  id: string;
  name: string;
  detected: boolean;
  supports_hook: boolean;
  hook_configured: boolean;
  mcp_configured: boolean;
}

// The filter reflects recorded sessions. Configured integrations with no matches
// are context for the user, never synthetic sessions or selectable empty filters.
export function sessionAgentSources(
  setups: AgentSetup[], sessions: SessionView[], matching: ReadonlyMap<string, number>,
  recordedAgents: string[] = [],
) {
  const recorded = new Set([...recordedAgents, ...sessions.map(s => s.agent)]);
  const other = setups
    .filter(a => a.supports_hook && (a.detected || a.hook_configured || recorded.has(a.id)) && !matching.has(a.id))
    .map(a => ({
      name: a.name,
      status: recorded.has(a.id) ? 'outside' : a.hook_configured ? 'empty' : 'off',
    }));
  const mcpOnly = setups
    .filter(a => !a.supports_hook && a.mcp_configured && !recorded.has(a.id))
    .map(a => a.name);
  return { other, mcpOnly };
}

export interface UsageGroup {
  key: string;
  project: string;
  agents: Set<string>;
  sessions: SessionView[];
  added: number | null;
  partial: boolean;
  current: number;
  exclusive: number;
  exclusivePaths: Set<string>;
  shared: number;
  sharedPaths: Set<string>;
  clean: number;
  cleanPaths: Set<string>;
}

function directlyLinked(file: EnvView | TempView) {
  return 'source' in file
    ? file.source === 'active_in_cmd' || file.source === 'created_in_session'
    : file.confidence === 'exact';
}

function occupiesSpace(file: EnvView | TempView) {
  return file.exists && file.size_bytes > 0 && directlyLinked(file);
}

function usageGroup(project?: string): UsageGroup {
  return {
    key: project == null ? 'shared' : `project:${project}`,
    project: project ?? '', agents: new Set(), sessions: [], added: null, partial: false, current: 0,
    exclusive: 0, exclusivePaths: new Set(), shared: 0, sharedPaths: new Set(),
    clean: 0, cleanPaths: new Set(),
  };
}

function addGrowth(row: UsageGroup, s: SessionView) {
  const growth = s.growth ?? [];
  const measured = new Set<string>();
  for (const g of growth) {
    if (g.skipped) row.partial = true;
    if (!g.samples) continue;
    measured.add(g.path);
    row.added = (row.added ?? 0) + g.added_bytes;
  }
  if (!measured.size || [...s.envs, ...s.temps].some(file =>
    directlyLinked(file) && !measured.has(file.path))) row.partial = true;
}

function addFile(row: UsageGroup, kind: 'exclusive' | 'shared', path: string, bytes: number, cleanable: boolean) {
  const paths = kind === 'shared' ? row.sharedPaths : row.exclusivePaths;
  if (paths.has(path)) return;
  paths.add(path);
  row.current += bytes;
  row[kind] += bytes;
  if (cleanable) {
    row.cleanPaths.add(path);
    row.clean += bytes;
  }
}

export function selectUsageConversation(row: UsageGroup, id: string): UsageGroup {
  return conversationUsage(row, row.sessions.find(s => s.conversation_id === id));
}

export function conversationUsage(row: UsageGroup, session: SessionView | undefined): UsageGroup {
  const selected = usageGroup(row.key === 'shared' ? undefined : row.project);
  selected.sessions = row.sessions; // Keep all choices available in the conversation picker.
  if (!session) return selected;
  selected.agents.add(session.agent || 'unknown');
  if (row.key !== 'shared') addGrowth(selected, session);
  for (const file of [...session.envs, ...session.temps]) {
    if (!occupiesSpace(file)) continue;
    const kind = row.sharedPaths.has(file.path) ? 'shared' : 'exclusive';
    if (kind === 'exclusive' && !row.exclusivePaths.has(file.path)) continue;
    addFile(selected, kind, file.path, file.size_bytes, row.cleanPaths.has(file.path));
  }
  return selected;
}

interface Owner { project: string; agent: string }
type PathOwners = Map<string, Map<string, Owner>>;

// The agent breakdown is informational. Cleanup permissions belong to the
// project (or the cross-project list), never to an individual agent.
export function summarizeAgents(project: UsageGroup, owners: PathOwners) {
  const byAgent = new Map<string, UsageGroup>();
  for (const s of project.sessions) {
    const agent = s.agent || 'unknown';
    const row = byAgent.get(agent) ?? usageGroup(project.project);
    byAgent.set(agent, row);
    row.agents.add(agent);
    row.sessions.push(s);
    addGrowth(row, s);
    for (const file of [...s.envs, ...s.temps]) {
      if (!occupiesSpace(file)) continue;
      const linked = owners.get(file.path);
      if (!linked) continue;
      addFile(row, linked.size === 1 ? 'exclusive' : 'shared', file.path, file.size_bytes, false);
    }
  }
  return [...byAgent].map(([agent, usage]) => ({agent, usage}))
    .sort((a, b) => (b.usage.added ?? -1) - (a.usage.added ?? -1) || a.agent.localeCompare(b.agent));
}

function under(path: string, project: string) {
  return path === project || path.startsWith(project.replace(/[\\/]+$/, '') + (project.includes('\\') ? '\\' : '/'));
}

// Resolve attribution against the original workspaces first. Merge their
// project roots before counting sessions or deciding which paths are shared.
function splitProjects(s: SessionView) {
  const workspaces = recordedWorkspaces(s).sort((a, b) => b.length - a.length);
  const projects = new Set(workspaces.map(path => projectRoot(s, path)));
  const growth = s.growth?.map(g => ({ ...g, project: projectRoot(s, g.project) }));
  const projectOf = (path: string, project: string) => {
    const measured = growth?.filter(g => g.path === path);
    if (measured?.length) return measured.some(g => g.project === project);
    const origin = workspaces.find(p => under(path, p));
    // An old temp item without a known origin stays unassigned.
    return origin ? projectRoot(s, origin) === project : workspaces.length === 1;
  };
  const slices: SessionView[] = [];
  for (const project of projects) {
    const envs = s.envs.filter(e => projectOf(e.path, project));
    const temps = s.temps.filter(t => projectOf(t.path, project));
    slices.push({ ...s, workspace_paths: [project], envs, temps,
      growth: growth?.filter(g => g.project === project) });
  }
  return slices;
}

export function summarizeSessions(
  sessions: SessionView[], filters: Pick<Filters, 'agent' | 'projects'>,
  eligible: ReadonlySet<string> | null,
) {
  // Project and agent ownership are separate. Keep global owners even while
  // filtering, so a filter never makes a cross-project path safe to remove.
  const groups = new Map<string, UsageGroup>();
  const owners: PathOwners = new Map();
  const projectRoots = new Set<string>();
  const matches = ({ agent, project }: Owner) => (!filters.agent || filters.agent === agent)
    && (!filters.projects.size || filters.projects.has(project));
  const sizes = new Map<string, number>();
  const protectedPaths = new Set<string>();
  const usageSessions: SessionView[] = [];
  for (const session of sessions) {
    const included: SessionView[] = [];
    for (const s of splitProjects(session)) {
      const files = [...s.envs, ...s.temps];
      for (const file of files) {
        if (file.protected) protectedPaths.add(file.path);
      }
      // A confirmed live byte will be either exclusive or shared. Exclude empty
      // project slices before counting conversations, including in the pickers.
      const occupied = files.filter(occupiesSpace);
      if (!occupied.length && !s.growth?.some(g => g.samples > 0 && g.added_bytes > 0)) continue;
      included.push(s);
      const project = s.workspace_paths[0];
      projectRoots.add(project);
      const agent = s.agent || 'unknown';
      const owner = { project, agent };
      if (matches(owner)) {
        const row = groups.get(project) ?? usageGroup(project);
        groups.set(project, row);
        row.agents.add(agent);
        row.sessions.push(s);
        addGrowth(row, s);
      }
      const ownerKey = JSON.stringify([project, agent]);
      for (const file of occupied) {
        const linked = owners.get(file.path) ?? new Map<string, Owner>();
        linked.set(ownerKey, owner);
        owners.set(file.path, linked);
        sizes.set(file.path, file.size_bytes);
      }
    }
    // A conversation spanning several visible projects still counts only once.
    if (included.length === 1) usageSessions.push(included[0]);
    else if (included.length > 1) {
      usageSessions.push({
        ...session,
        workspace_paths: included.flatMap(s => s.workspace_paths),
        growth: included.flatMap(s => s.growth ?? []),
        envs: [...new Set(included.flatMap(s => s.envs))],
        temps: [...new Set(included.flatMap(s => s.temps))],
      });
    }
  }
  const sharedRow = usageGroup();
  for (const [path, linked] of owners) {
    const bytes = sizes.get(path)!;
    const cleanable = !!eligible?.has(path) && !protectedPaths.has(path);
    const projects = new Set([...linked.values()].map(owner => owner.project));
    const visible = new Set([...linked.values()].filter(matches).map(owner => owner.project));
    for (const project of visible) {
      const row = groups.get(project)!;
      if (projects.size === 1) {
        addFile(row, 'exclusive', path, bytes, cleanable);
      } else {
        // addFile counts a shared path once per project and once in the total.
        addFile(row, 'shared', path, bytes, false);
        addFile(sharedRow, 'shared', path, bytes, cleanable);
      }
    }
  }
  const rows = [...groups.values()].sort((a, b) =>
    b.current - a.current || b.clean - a.clean || (b.added ?? -1) - (a.added ?? -1) ||
    b.sessions.length - a.sessions.length || a.project.localeCompare(b.project));
  if (sharedRow.sharedPaths.size) {
    const inShared = (f: EnvView | TempView) => occupiesSpace(f) && sharedRow.sharedPaths.has(f.path);
    for (const s of usageSessions) {
      const envs = s.envs.filter(inShared);
      const temps = s.temps.filter(inShared);
      if (envs.length || temps.length) {
        sharedRow.sessions.push({ ...s, envs, temps, growth: s.growth?.filter(g => sharedRow.sharedPaths.has(g.path)) });
      }
    }
    rows.push(sharedRow);
  }
  const exclusive = rows.reduce((sum, r) => sum + r.exclusive, 0);
  return {
    rows,
    usageSessions,
    projectRoots,
    current: exclusive + sharedRow.shared,
    exclusive,
    shared: sharedRow.shared,
    owners,
    clean: eligible ? rows.reduce((sum, r) => sum + r.clean, 0) : null,
  };
}
