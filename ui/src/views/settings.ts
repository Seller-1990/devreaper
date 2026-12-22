import { icons } from '../icons.ts';
import { alreadyAdded, isMountCoveredByScanRoots, rootKey, type ProjectRootView } from '../scan-roots.ts';
import type { DiskView } from '../volumes.ts';
import { esc, fmtBytes, tr } from '../console/format.ts';
import { transport, ui } from '../console/store.ts';
import type { LiveState, SettingsView } from '../console/types.ts';
import { freeSpaceLabel } from '../console/volume.ts';
import { renderAgentSettings } from './agent-settings.ts';
import { agentStatsOf } from './agent-status.ts';
import { renderNum, renderSwitch } from './settings-controls.ts';

function renderScanRoots(roots: ProjectRootView[], disks: DiskView[]) {
  const disabled = ui.busyKey || ui.pickingRoot ? 'disabled' : '';
  const drives = disks.filter(d => !d.is_primary && d.mount_point);
  const choices = drives.filter(d => !isMountCoveredByScanRoots(d.mount_point, roots));
  const entries = roots.map(r => {
    const drive = drives.find(d => rootKey(d.mount_point) === rootKey(r.resolved));
    const name = drive?.name || r.raw.split(/[\\/]/).filter(Boolean).at(-1) || r.raw;
    const reveal = tr('在文件管理器中定位', 'Show in file manager');
    const remove = tr('仅从扫描列表移除，保留所有文件', 'Stop scanning this location and keep its files');
    return `<div class="root-entry-row" data-ui-key="scan-root:${esc(r.raw)}">
      <span class="root-entry-icon">${drive ? icons.disk(18) : icons.folder(18)}</span>
      <div class="setting-info">
        <div class="setting-label">
          <bdi title="${esc(name)}">${esc(name)}</bdi>
          ${r.exists ? '' : `<span class="agent-pill warn">${tr('未连接或不存在', 'Offline or missing')}</span>`}
        </div>
        <span class="root-location mono" title="${esc(r.resolved)}" dir="ltr">${esc(r.resolved)}</span>
      </div>
      <div class="setting-ctrl">
        ${r.exists ? `<button class="icon-btn" data-action="reveal" data-path="${esc(r.resolved)}" title="${reveal}" aria-label="${reveal} · ${esc(name)}">${icons.folderOpen(15)}</button>` : ''}
        <button class="btn btn-xs root-remove" ${disabled} data-action="remove-project-root" data-path="${esc(r.raw)}"
          title="${remove}" aria-label="${tr('移除', 'Remove')} ${esc(name)}">${tr('移除', 'Remove')}</button>
      </div>
    </div>`;
  }).join('');
  const folderTitle = tr('选择文件夹或磁盘', 'Choose a folder or drive');
  const canAdd = !disabled && ui.projectRootDraft.trim() && !alreadyAdded(ui.projectRootDraft.trim(), roots);
  return `<section class="settings-group scan-roots">
    <div class="settings-group-head">
      <span class="settings-group-title"><span class="sg-icon t-accent">${icons.disk(13)}</span>${tr('额外扫描目录', 'Extra scan folders')}</span>
      <span class="settings-group-hint">${tr(`已添加 ${roots.length} 个`, `${roots.length} added`)}</span>
    </div>
    <div class="settings-card">
      ${entries}
      <div class="root-add-block">
        <div class="root-add-row">
          <div class="root-field">
            <input id="project-root-input" class="add-rule-input" type="text" autocomplete="off" spellcheck="false"
              aria-label="${tr('扫描目录路径', 'Scan folder path')}" aria-describedby="root-feedback"
              placeholder="${tr('文件夹或磁盘路径', 'Folder or drive path')}"
              value="${esc(ui.projectRootDraft)}" ${ui.pickingRoot || ui.busyKey?.startsWith('root:') ? 'readonly' : ''}/>
            <button class="root-choose" data-action="pick-project-root" data-kind="folder" ${disabled}
              title="${folderTitle}" aria-label="${folderTitle}">${icons.folderOpen(15)}${ui.pickingRoot === 'folder' ? tr('选择中…', 'Opening…') : tr('选择', 'Browse')}</button>
          </div>
          <button class="btn btn-primary" data-action="add-project-root" ${canAdd ? '' : 'disabled'}>${tr('添加', 'Add')}</button>
        </div>
        <span id="root-feedback" role="status"></span>
        <div class="root-shortcuts">
          <button class="root-from-file" data-action="pick-project-root" data-kind="file" ${disabled}>
            ${icons.file(13)}${ui.pickingRoot === 'file' ? tr('选择中…', 'Opening…') : tr('通过文件定位目录', 'Locate folder by file')}
          </button>
          ${choices.map(d => `<button class="root-ext-chip" ${disabled} data-action="select-root-drive"
            data-path="${esc(d.mount_point)}" title="${esc(d.mount_point)}">
            ${icons.disk(14)}<bdi>${esc(d.name)}</bdi><span class="mono">${freeSpaceLabel(d.available_bytes)}</span>
          </button>`).join('')}
        </div>
      </div>
    </div>
  </section>`;
}

function renderGuardSettings(st: LiveState, cfg: SettingsView) {
  const guard = st.guard;
  const guardOn = Boolean(guard?.running);
  const guardBusy = ui.busyKey === 'guard';
  return `<section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-ok">${icons.shieldCheck(13)}</span>${esc(tr('后台防爆守卫', 'Background Guard'))}</span>
        <span class="settings-group-hint">${esc(tr('保存后自动热重载', 'Hot-reloads on save'))}</span>
      </div>
      <div class="settings-card">
        ${
          guard
            ? `<div class="setting-row guard-hero">
                <div class="setting-info">
                  <span class="setting-label">
                    <span class="status-cell ${guardOn ? 'ok' : ''}" style="padding:1px 7px">
                      <span class="dot ${guardOn ? 'ok' : ''}"></span>
                      <span>${esc(guardOn ? tr('运行中', 'Active') : tr('未开启', 'Off'))}</span>
                    </span>
                    <span>${esc(tr('后台守护进程', 'Guard Daemon'))}</span>
                  </span>
                  <span class="setting-desc mono">${esc(
                    guardOn
                      ? `${guard.manager}${guard.pid ? ` · PID ${guard.pid}` : ''}${guard.rss_bytes ? ` · ${fmtBytes(guard.rss_bytes)}` : ''}`
                      : tr(`${guard.manager} 常驻巡检，超限时自动保护磁盘`, `${guard.manager} daemon for automatic disk protection`),
                  )}</span>
                </div>
                <div class="setting-ctrl">
                  ${
                    guardOn || guard.installed
                      ? `<button class="btn btn-xs btn-danger-ghost" ${guardBusy ? 'disabled' : ''} data-action="ask-guard-uninstall" data-manager="${esc(guard.manager)}">${esc(tr('停用守卫', 'Disable'))}</button>`
                      : `<button class="btn btn-xs btn-primary" ${guardBusy ? 'disabled' : ''} data-action="guard-install">${esc(tr('开启守卫', 'Enable'))}</button>`
                  }
                </div>
              </div>`
            : ''
        }
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">${esc(tr('自动回收方式', 'Auto-Reap Mode'))}</span>
            <span class="setting-desc">${esc(tr('推荐隔离仓，期满前随时一键还原', 'Quarantine recommended for instant undo'))}</span>
          </div>
          <div class="setting-ctrl">
            <div class="seg-control">
              <button class="seg-opt ${cfg.guard_auto_reap_mode === 'quarantine' ? 'active' : ''}" ${ui.busyKey === 'cfg:guard.auto_reap_mode' ? 'disabled' : ''} data-action="set-config" data-key="guard.auto_reap_mode" data-value="quarantine">${esc(tr('隔离仓', 'Quarantine'))}</button>
              <button class="seg-opt ${cfg.guard_auto_reap_mode === 'trash' ? 'active' : ''}" ${ui.busyKey === 'cfg:guard.auto_reap_mode' ? 'disabled' : ''} data-action="set-config" data-key="guard.auto_reap_mode" data-value="trash">${esc(tr('废纸篓', 'Trash'))}</button>
              <button class="seg-opt ${cfg.guard_auto_reap_mode === 'permanent' ? 'active' : ''}" ${ui.busyKey === 'cfg:guard.auto_reap_mode' ? 'disabled' : ''} data-action="set-config" data-key="guard.auto_reap_mode" data-value="permanent">${esc(tr('永久删除', 'Permanent'))}</button>
            </div>
          </div>
        </div>
        ${renderNum(
          'guard.tmp_max_gb',
          cfg.guard_tmp_max_gb,
          'GiB',
          5,
          500,
          1,
          tr('临时盘上限', 'Temp Budget'),
          tr('5–500 GiB · 超出自动清理旧任务', '5–500 GiB · auto-reap when exceeded'),
        )}
        ${renderNum(
          'guard.low_disk_alert_gb',
          cfg.guard_low_disk_alert_gb,
          'GiB',
          5,
          500,
          1,
          tr('低磁盘红线', 'Low Disk Alert'),
          tr('5–500 GiB · 低于此值标红预警', '5–500 GiB · warn below this free space'),
        )}
        ${renderNum(
          'guard.interval_seconds',
          cfg.guard_interval_seconds,
          tr('秒', 'sec'),
          15,
          3600,
          15,
          tr('巡检间隔', 'Poll Interval'),
          tr('15–3600 秒', '15–3600 seconds'),
        )}
      </div>
    </section>

    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-rose">${icons.vault(13)}</span>${esc(tr('延迟隔离仓', 'Quarantine Vault'))}</span>
      </div>
      <div class="settings-card">
        ${renderNum(
          'quarantine.retention_hours',
          cfg.quarantine_retention_hours,
          tr('小时', 'hr'),
          1,
          168,
          1,
          tr('隔离保留期', 'Retention Period'),
          tr('1–168 小时 · 开启守卫后到期自动清理', '1–168h · enable Guard for automatic expiry'),
        )}
        ${renderNum(
          'quarantine.emergency_free_gb',
          cfg.quarantine_emergency_free_gb,
          'GiB',
          5,
          200,
          1,
          tr('急救穿透红线', 'Emergency Floor'),
          tr('5–200 GiB · 空间告急时提前释放最早隔离项', '5–200 GiB · purge oldest early when low'),
        )}
      </div>
    </section>`;
}

function renderScanSettings(st: LiveState, cfg: SettingsView) {
  return `${renderScanRoots(cfg.scan_project_roots ?? [], st.disks ?? [])}

    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-teal">${icons.folder(13)}</span>${esc(tr('临时目录策略', 'Temp Policy'))}</span>
        <span class="settings-group-hint">/private/tmp &amp; $TMPDIR</span>
      </div>
      <div class="settings-card">
        ${renderNum(
          'tmp.keep_latest_per_group',
          cfg.tmp_keep_latest_per_group,
          tr('批', 'runs'),
          1,
          30,
          1,
          tr('保留最新批数', 'Keep Latest Runs'),
          tr('1–30 批 · 同前缀任务保留最新批次', '1–30 runs · per task prefix group'),
        )}
        ${renderNum(
          'tmp.min_idle_minutes',
          cfg.tmp_min_idle_minutes,
          tr('分钟', 'min'),
          5,
          1440,
          5,
          tr('冷却保护期', 'Cooldown Window'),
          tr('5–1440 分钟 · 静默满后才允许回收', '5–1440m · min idle before reclaim'),
        )}
        ${renderNum(
          'tmp.max_keep_age_hours',
          cfg.tmp_max_keep_age_hours,
          tr('小时', 'hr'),
          1,
          720,
          1,
          tr('最长静默保留', 'Max Keep Age'),
          tr('1–720 小时 · 超时后最新批次也转可回收', '1–720h · expire even latest-N runs'),
        )}
      </div>
    </section>

    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-blue">${icons.box(13)}</span>${esc(tr('环境与构建扫描', 'Envs & Builds Scan'))}</span>
      </div>
      <div class="settings-card">
        ${renderSwitch(
          'scan.scan_home_wide',
          cfg.scan_home_wide,
          tr('扫描主目录工作区', 'Home-Wide Scan'),
          tr('自动发现 ~ 下项目环境，跳过系统目录', 'Discover workspaces under ~ safely'),
        )}
        ${renderSwitch(
          'scan.include_node_modules',
          cfg.scan_include_node_modules,
          tr('包含 node_modules', 'Include node_modules'),
          tr('仅盘点带 package.json 校验的目录', 'Requires sibling package.json'),
        )}
        ${renderSwitch(
          'scan.include_build_artifacts',
          cfg.scan_include_build_artifacts,
          tr('包含重型构建产物', 'Include Build Artifacts'),
          tr('包含 Rust、Java、C/C++、.NET、Flutter、Swift、前端构建与 Python 缓存等', 'Includes Rust, Java, C/C++, .NET, Flutter, Swift, web builds and Python caches'),
        )}
        ${renderNum(
          'scan.active_days',
          cfg.scan_active_days,
          tr('天', 'days'),
          1,
          365,
          1,
          tr('活跃判定', 'Active Window'),
          tr('1–365 天内变动视为活跃', '1–365d · marked Active'),
        )}
        ${renderNum(
          'scan.stale_days',
          cfg.scan_stale_days,
          tr('天', 'days'),
          1,
          730,
          1,
          tr('闲置判定', 'Stale Threshold'),
          tr('1–730 天未变动视为长期闲置', '1–730d · marked Stale (>= active)'),
        )}
        ${renderNum(
          'scan.max_depth',
          cfg.scan_max_depth,
          tr('层', 'lvl'),
          1,
          10,
          1,
          tr('扫描深度', 'Max Depth'),
          tr('1–10 层 · 默认 5 层', '1–10 levels'),
        )}
        ${renderNum(
          'scan.max_cleanable_envs',
          cfg.scan_max_cleanable_envs,
          tr('个', 'envs'),
          1,
          200,
          1,
          tr('待清理环境上限', 'Cleanable Cap'),
          tr('1–200 个 · 超出触发预算提示', '1–200 · budget alert threshold'),
        )}
        ${renderNum(
          'scan.max_total_envs',
          cfg.scan_max_total_envs,
          tr('个', 'envs'),
          5,
          500,
          1,
          tr('环境总数上限', 'Total Envs Cap'),
          tr('5–500 个 · 超出提示收敛复用', '5–500 · host total budget cap'),
        )}
      </div>
    </section>`;
}

function renderGeneralSettings(st: LiveState, cfg: SettingsView) {
  const isCopied = ui.copiedPath === cfg.config_full_path;
  const userAllowCnt =
    st.allowlist_user_count ?? (st.allowlist ?? []).filter((a) => !a.builtin).length;

  const themeVal = ui.manualTheme ?? 'auto';
  return `<section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-amber">${icons.settings(13)}</span>${esc(tr('外观、语言与配置', 'General & Config'))}</span>
      </div>
      <div class="settings-card">
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">${esc(tr('界面语言', 'Language'))}</span>
            <span class="setting-desc">${tr('同时应用于终端', 'Also applies to the terminal')}</span>
          </div>
          <div class="setting-ctrl">
            <div class="seg-control">
              <button class="seg-opt ${ui.configLangPref === 'auto' ? 'active' : ''}" ${ui.busyKey === 'lang' ? 'disabled' : ''} data-action="set-lang" data-lang="auto">${esc(tr('自动', 'Auto'))}</button>
              <button class="seg-opt ${ui.configLangPref === 'zh' ? 'active' : ''}" ${ui.busyKey === 'lang' ? 'disabled' : ''} data-action="set-lang" data-lang="zh">中文</button>
              <button class="seg-opt ${ui.configLangPref === 'en' ? 'active' : ''}" ${ui.busyKey === 'lang' ? 'disabled' : ''} data-action="set-lang" data-lang="en">EN</button>
            </div>
          </div>
        </div>
        ${
          transport.shell !== 'mcp'
            ? `<div class="setting-row">
                <div class="setting-info">
                  <span class="setting-label">${esc(tr('外观主题', 'Appearance'))}</span>
                  <span class="setting-desc">${esc(tr('浅色 / 深色 / 跟随系统', 'Light, dark, or OS default'))}</span>
                </div>
                <div class="setting-ctrl">
                  <div class="seg-control">
                    <button class="seg-opt ${themeVal === 'auto' ? 'active' : ''}" data-action="set-theme" data-theme="auto">${esc(tr('跟随系统', 'System'))}</button>
                    <button class="seg-opt ${themeVal === 'light' ? 'active' : ''}" data-action="set-theme" data-theme="light">${esc(tr('浅色', 'Light'))}</button>
                    <button class="seg-opt ${themeVal === 'dark' ? 'active' : ''}" data-action="set-theme" data-theme="dark">${esc(tr('深色', 'Dark'))}</button>
                  </div>
                </div>
              </div>`
            : ''
        }
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">${esc(tr('配置文件', 'Config File'))}</span>
            <span class="setting-desc mono">${esc(cfg.config_path)}</span>
          </div>
          <div class="setting-ctrl">
            <button class="btn btn-xs btn-ghost" data-action="copy-path" data-path="${esc(cfg.config_full_path)}">${isCopied ? icons.check(12) : icons.copy(12)}<span>${esc(isCopied ? tr('已复制', 'Copied') : tr('复制', 'Copy'))}</span></button>
            <button class="btn btn-xs btn-ghost" data-action="reveal" data-path="${esc(cfg.config_full_path)}">${icons.folderOpen(12)}<span>${esc(tr('访达', 'Reveal'))}</span></button>
          </div>
        </div>
      </div>
    </section>
    <section class="settings-group">
      <div class="settings-group-head">
        <span class="settings-group-title"><span class="sg-icon t-ok">${icons.shieldCheck(13)}</span>${tr('保护与归档', 'Protection & archives')}</span>
      </div>
      <div class="settings-card">
        <button class="setting-row setting-link" data-action="switch-view" data-view="allowlist">
          <span class="setting-info">
            <span class="setting-label">${tr('保护白名单', 'Allowlist')}</span>
            <span class="setting-desc">${tr('指定清理时要跳过的环境和临时文件', 'Choose what cleanup always skips')}</span>
          </span>
          <span class="setting-ctrl">${userAllowCnt ? tr(`${userAllowCnt} 条自定义规则`, `${userAllowCnt} custom rule${userAllowCnt === 1 ? '' : 's'}`) : ''}${icons.chevronRight(14)}</span>
        </button>
        <button class="setting-row setting-link" data-action="switch-view" data-view="archives">
          <span class="setting-info">
            <span class="setting-label">${tr('实验归档', 'Archives')}</span>
            <span class="setting-desc">${tr('保存实验结果或查看已归档的文件', 'Save experiment results or browse archived files')}</span>
          </span>
          <span class="setting-ctrl">${st.archive_count ? tr(`${st.archive_count} 份归档`, `${st.archive_count} archive${st.archive_count === 1 ? '' : 's'}`) : ''}${icons.chevronRight(14)}</span>
        </button>
      </div>
    </section>`;
}

export function renderSettingsView(st: LiveState): { subbar: string; batch: string; body: string } {
  const cfg = st.settings ?? {
    config_path: '~/.config/devreaper/config.toml',
    config_full_path: '~/.config/devreaper/config.toml',
    language: st.config_language ?? 'auto',
    quarantine_retention_hours: 24,
    quarantine_emergency_free_gb: 15,
    guard_interval_seconds: 120,
    guard_tmp_max_gb: 20,
    guard_low_disk_alert_gb: st.min_free_gb ?? 30,
    guard_auto_reap_mode: 'quarantine',
    tmp_keep_latest_per_group: 3,
    tmp_min_idle_minutes: 30,
    tmp_max_keep_age_hours: 24,
    scan_home_wide: true,
    scan_project_roots: [],
    scan_include_node_modules: true,
    scan_include_build_artifacts: true,
    scan_active_days: 30,
    scan_stale_days: 60,
    scan_max_depth: 5,
    scan_max_cleanable_envs: 5,
    scan_max_total_envs: 30,
    session_enabled: true,
    session_auto_manage_tasks: true,
    session_auto_archive_tasks: true,
    session_guard_duplicate_venv: true,
    session_temp_delta_hint_mb: 50,
    session_tmp_warn_gb: 1,
    session_retention_days: 7,
  };

  const agStats = agentStatsOf(st);
  const connectedCount = agStats.connected.length;

  const tab =
    ui.filterMode === 'guard' || ui.filterMode === 'scan' || ui.filterMode === 'agent'
      ? ui.filterMode
      : 'general';

  const subbar = `<div class="subbar">
    <div class="filter-group">
      <button class="filter-btn ${tab === 'general' ? 'active' : ''}" data-action="set-filter" data-filter="general">${esc(tr('通用', 'General'))}</button>
      <button class="filter-btn ${tab === 'guard' ? 'active' : ''}" data-action="set-filter" data-filter="guard">${esc(tr('守卫与隔离', 'Guard & Vault'))}</button>
      <button class="filter-btn ${tab === 'scan' ? 'active' : ''}" data-action="set-filter" data-filter="scan">${esc(tr('清理与扫描', 'Policy & Scan'))}</button>
      <button class="filter-btn ${tab === 'agent' ? 'active' : ''}" data-action="set-filter" data-filter="agent">${esc(tr('AI 接入', 'AI Setup'))}<span class="filter-count">${connectedCount}</span></button>
    </div>
    <span class="settings-group-hint">${tr('更改自动保存', 'Changes save automatically')}</span>
  </div>`;

  const section =
    tab === 'guard' ? renderGuardSettings(st, cfg) :
    tab === 'agent' ? renderAgentSettings(st, cfg, agStats) :
    tab === 'scan' ? renderScanSettings(st, cfg) :
    renderGeneralSettings(st, cfg);
  const body = `<div class="settings-page">
    ${section}
  </div>`;

  return { subbar, batch: '', body };
}
