import { esc } from '../console/format.ts';
import { ui } from '../console/store.ts';

export const renderSwitch = (key: string, checked: boolean, label: string, desc: string, disabled = false): string => {
  const dis = disabled || ui.busyKey === `cfg:${key}` ? 'disabled' : '';
  return `<div class="setting-row">
    <div class="setting-info">
      <span class="setting-label">${esc(label)}</span>
      <span class="setting-desc">${esc(desc)}</span>
    </div>
    <div class="setting-ctrl">
      <button class="switch ${checked ? 'on' : ''}" role="switch" aria-label="${esc(label)}" aria-checked="${checked}" ${dis} data-action="set-config" data-key="${esc(key)}" data-value="${checked ? 'false' : 'true'}"></button>
    </div>
  </div>`;
};

export const renderNum = (
  key: string,
  val: number,
  unit: string,
  min: number,
  max: number,
  step: number,
  label: string,
  desc: string,
): string => {
  const dis = ui.busyKey === `cfg:${key}` ? 'disabled' : '';
  return `<div class="setting-row">
    <div class="setting-info">
      <span class="setting-label">${esc(label)}</span>
      <span class="setting-desc">${esc(desc)}</span>
    </div>
    <div class="setting-ctrl">
      <div class="num-field">
        <input class="setting-input" type="number" data-cfg-key="${esc(key)}" data-orig="${val}" value="${val}" min="${min}" max="${max}" step="${step}" ${dis} />
        <span class="num-unit">${esc(unit)}</span>
      </div>
    </div>
  </div>`;
};
