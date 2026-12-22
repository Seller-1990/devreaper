import { vaultPeriod } from '../management.ts';
import { volumeId } from '../volumes.ts';
import { fmtBytes, relativeTime, shortTime, tr } from './format.ts';
import { ui } from './store.ts';
import type { LiveState } from './types.ts';
import { activeDiskInfo, diskCategoryBreakdown, freeSpaceLabel } from './volume.ts';
import { otherDiskUsage } from '../views/overview.ts';

export function updatedLabel(st: LiveState) {
  const time = shortTime(st.generated_at);
  return tr(`更新于 ${time}`, `Updated ${time}`);
}

export function needsClockUpdate(previous: LiveState, next: LiveState) {
  if (ui.activeView !== 'tmp' && ui.activeView !== 'vault') return false;
  const before = Date.parse(previous.generated_at);
  const now = Date.parse(next.generated_at);
  if (Math.floor(before / 60000) !== Math.floor(now / 60000)) return true;
  return ui.activeView === 'vault' &&
    next.quarantine_items.some(item => vaultPeriod(item, before) !== vaultPeriod(item, now));
}

// Mutate the existing Text node, preserving siblings such as the "free" unit.
function updateText(el: Element | null, text: string) {
  const node = el?.firstChild;
  if (node instanceof Text && node.data !== text) node.data = text;
}

export function updateLiveMetrics(previous: LiveState, next: LiveState) {
  updateText(document.getElementById('ws-updated'), updatedLabel(next));
  if (ui.activeView === 'sessions') {
    document.querySelectorAll<HTMLTimeElement>('.usage-project time').forEach(el => {
      updateText(el, relativeTime(el.dateTime));
    });
  }
  const spaceChanged = previous.lowest_free_bytes !== next.lowest_free_bytes ||
    next.disks?.some((d, i) => d.available_bytes !== previous.disks?.[i]?.available_bytes ||
      d.capacity?.available_bytes !== previous.disks?.[i]?.capacity?.available_bytes);
  if (!spaceChanged) return;

  const disk = activeDiskInfo(next);
  const free = fmtBytes(disk.availBytes);
  document.querySelectorAll('[data-disk-free]').forEach((el) => updateText(el, free));
  updateText(document.querySelector('.m-disk-chip'), freeSpaceLabel(disk.availBytes));

  const pct = `${Math.round(disk.usedPct)}%`;
  document.querySelectorAll('[data-disk-pct]').forEach(el => updateText(el, pct));
  updateText(document.querySelector('[data-disk-used]'), fmtBytes(disk.usedBytes));
  const meter = document.querySelector<HTMLElement>('.rail-meter > span');
  if (meter) meter.style.width = `${disk.usedPct}%`;
  document.querySelector('.ov-donut-fill')?.setAttribute('stroke-dashoffset', String(100 - disk.usedPct));

  if (disk.all.length > 1) {
    document.querySelectorAll<HTMLElement>('.disk-option').forEach(el => {
      const volume = disk.all.find(d => volumeId(d) === el.dataset.devId);
      if (volume) updateText(el.querySelector('.disk-option-free span'), freeSpaceLabel(volume.available_bytes));
    });
    document.querySelectorAll('.ov-vol-pill').forEach((el, i) => {
      const volume = disk.lowOtherDisks[i];
      updateText(el.lastElementChild, `${volume.name} · ${freeSpaceLabel(volume.available_bytes)}`);
    });
  }
  document.querySelectorAll<HTMLElement>('.root-ext-chip').forEach((el) => {
    const volume = disk.all.find((d) => d.mount_point === el.dataset.path);
    if (volume) updateText(el.querySelector('.mono'), freeSpaceLabel(volume.available_bytes));
  });

  const scan = ui.hostScan ?? ui.overviewPreview;
  if (scan && disk.totalBytes) {
    const other = fmtBytes(otherDiskUsage(disk, diskCategoryBreakdown(next, scan)));
    document.querySelectorAll('[data-disk-other]').forEach(el => updateText(el, other));
  }
}
