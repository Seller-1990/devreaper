export interface ProcessUsage {
  pid: number;
  name: string;
  rss_bytes: number | null;
  runtime_seconds: number | null;
  cpu_power_watts: number | null;
  cpu_energy_joules: number | null;
}

export interface ResourceReport {
  memory_used_bytes: number;
  memory_total_bytes: number;
  uptime_seconds: number;
  cpu_percent: number | null;
  sample_seconds: number | null;
  energy_available: boolean;
  cpu_power_watts: number | null;
  projects: Record<string, ProcessUsage[]>;
  last_session_at: Record<string, string>;
}

// An inaccessible process or a process with only one sample is not a zero.
// Show a lower bound when only some of the processes have a reading.
export function processTotal(rows: ProcessUsage[], key: 'rss_bytes' | 'cpu_power_watts',
  format: (n: number) => string) {
  const values = rows.map(p => p[key]).filter(v => v != null);
  if (!values.length) return '—';
  return (values.length < rows.length ? '≥ ' : '') + format(values.reduce((a, b) => a + b, 0));
}

export function formatPower(watts: number) {
  if (watts === 0) return '0 W';
  if (watts < .001) return '<1 mW';
  return watts < 1 ? Math.round(watts * 1000) + ' mW' : watts.toFixed(2) + ' W';
}

export function formatEnergy(joules: number) {
  if (joules === 0) return '0 J';
  if (joules < .01) return '<0.01 J';
  if (joules >= 1000) return (joules / 1000).toFixed(2) + ' kJ';
  return joules.toFixed(2) + ' J';
}

export function formatDuration(seconds: number | null, zh: boolean) {
  if (seconds == null) return '—';
  const d = Math.floor(seconds / 86400);
  const h = Math.floor(seconds / 3600) % 24;
  const m = Math.floor(seconds / 60) % 60;
  const s = Math.floor(seconds) % 60;
  if (d) return zh ? d + ' 天 ' + h + ' 小时' : d + 'd ' + h + 'h';
  if (h) return zh ? h + ' 小时 ' + m + ' 分' : h + 'h ' + m + 'm';
  if (m) return zh ? m + ' 分 ' + s + ' 秒' : m + 'm ' + s + 's';
  return zh ? s + ' 秒' : s + 's';
}

export function latestActivity(sessions: {updated_at: string}[]) {
  let last = '', newest = -Infinity;
  for (const { updated_at } of sessions) {
    const t = Date.parse(updated_at);
    if (t > newest) {
      newest = t;
      last = updated_at;
    }
  }
  return last;
}
