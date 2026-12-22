import { vaultPeriod, type QuarantineView } from '../management.ts';
import { transport, ui } from './store.ts';
import type { Lang, LangPref, LiveState } from './types.ts';

export function parseLocale(raw?: string | null): Lang | null {
  if (!raw) return null;
  const norm = raw.trim().toLowerCase().replace(/_/g, '-');
  if (!norm || norm === 'auto') return null;
  if (norm.startsWith('zh') || norm === 'chinese' || norm === 'cn') return 'zh';
  return 'en';
}

export function parseLangPref(raw?: string | null): LangPref {
  const norm = (raw ?? '').trim().toLowerCase();
  if (norm === 'zh' || norm.startsWith('zh-')) return 'zh';
  if (norm === 'en' || norm.startsWith('en-')) return 'en';
  return 'auto';
}

export function currentLang(): Lang {
  if (ui.configLangPref === 'zh') return 'zh';
  if (ui.configLangPref === 'en') return 'en';
  const fromHost = parseLocale(ui.hostLocale);
  if (fromHost) return fromHost;
  if (ui.detectedBackendLang) return ui.detectedBackendLang;
  const fromNav =
    typeof navigator !== 'undefined' ? parseLocale(navigator.language) : null;
  return fromNav ?? 'en';
}

export function tr(zh: string, en: string): string {
  return currentLang() === 'zh' ? zh : en;
}

export function syncLangFromState(sc: LiveState) {
  if (sc.config_language) ui.configLangPref = parseLangPref(sc.config_language);
  if (sc.detected_language) ui.detectedBackendLang = parseLocale(sc.detected_language);
  if (transport.shell !== 'mcp' && ui.busyKey !== 'cfg:theme' && sc.settings?.theme) {
    const t = sc.settings.theme.trim().toLowerCase();
    ui.manualTheme = t === 'light' || t === 'dark' ? t : null;
  }
}

export function fmtBytes(b: number): string {
  const K = 1024;
  const M = K * 1024;
  const G = M * 1024;
  const T = G * 1024;
  if (b >= T) return `${(b / T).toFixed(2)} TiB`;
  if (b >= G) return `${(b / G).toFixed(2)} GiB`;
  if (b >= M) return `${(b / M).toFixed(1)} MiB`;
  if (b >= K) return `${(b / K).toFixed(0)} KiB`;
  return `${b} B`;
}

export function fmtBytesCompact(b: number): string {
  const K = 1024;
  const M = K * 1024;
  const G = M * 1024;
  const T = G * 1024;
  if (b >= T) return `${(b / T).toFixed(2)}T`;
  if (b >= G) return `${(b / G).toFixed(1)}G`;
  if (b >= M) return `${(b / M).toFixed(0)}M`;
  if (b >= K) return `${(b / K).toFixed(0)}K`;
  return `${b}B`;
}

export function sizeTier(b: number): '' | 'lg' | 'xl' {
  const G = 1024 * 1024 * 1024;
  if (b >= 5 * G) return 'xl';
  if (b >= G) return 'lg';
  return '';
}

export function esc(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export function shortTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const loc = currentLang() === 'zh' ? 'zh-CN' : 'en-US';
  return d.toLocaleTimeString(loc, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

export function shortDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const loc = currentLang() === 'zh' ? 'zh-CN' : 'en-US';
  return d.toLocaleString(loc, {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

export function relativeTime(iso?: string | null): string {
  if (!iso) return '—';
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return '—';
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return tr('刚刚', 'just now');
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return tr(`${mins} 分钟前`, `${mins}m ago`);
  const hrs = Math.floor(mins / 60);
  if (hrs < 48) return tr(`${hrs} 小时前`, `${hrs}h ago`);
  const days = Math.floor(hrs / 24);
  return tr(`${days} 天前`, `${days}d ago`);
}

export function vaultTime(q: QuarantineView, now: number) {
  const period = vaultPeriod(q, now);
  if (period === 'unknown') return tr('未设到期时间', 'No expiry');
  if (period === 'expired') return tr('已到期', 'Expired');
  const minutes = Math.ceil((Date.parse(q.expires_at!) - now) / 60000);
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return tr(`剩 ${h ? h + ' 小时 ' : ''}${m ? m + ' 分' : ''}`.trim(),
    `${h ? h + 'h ' : ''}${m ? m + 'm ' : ''}left`);
}

export function sizeSharePct(bytes: number, maxBytes: number): number {
  if (maxBytes <= 0 || bytes <= 0) return 0;
  return Math.max(4, Math.min(100, Math.round((bytes / maxBytes) * 100)));
}

export function isWideDesktop(): boolean {
  return typeof window !== 'undefined' && window.innerWidth >= 1200;
}

export function sourceMeta(src: string): { text: string; tone: '' | 'ok' | 'warn' } {
  if (src === 'created_in_session') return { text: tr('会话新建', 'Created'), tone: 'warn' };
  if (src === 'active_in_cmd') return { text: tr('命令用过', 'Used'), tone: 'ok' };
  return { text: tr('仅检测到', 'Detected'), tone: '' };
}

export function confMeta(c: string): { text: string; tone: '' | 'warn' } {
  if (c === 'exact') return { text: tr('明确路径', 'Exact'), tone: '' };
  return { text: tr('推测关联', 'Inferred'), tone: 'warn' };
}

export function retentionHours(st?: LiveState | null): number {
  return st?.settings?.quarantine_retention_hours ?? 24;
}
