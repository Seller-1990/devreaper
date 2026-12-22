export function openPicker() {
  return document.querySelector<HTMLDetailsElement>('.session-picker[open], .disk-picker[open]');
}

// Only one disk name can be hovered at a time. Each open menu has its own
// grace period while the pointer travels to the menu or another selector.
let pendingDiskOpen: number | undefined;

export function cancelDiskHover() {
  clearTimeout(pendingDiskOpen);
  pendingDiskOpen = undefined;
}

export function bindPicker(picker: HTMLDetailsElement) {
  // A disk picker survives live updates. Keep its timer and opening mode with
  // the element, even if a scan replaces the buttons inside it.
  const isDisk = picker.classList.contains('disk-picker');
  if (isDisk && picker.onpointerenter) return;
  let preview = false;
  if (isDisk) {
    let closeTimer: number | undefined;
    picker.onpointerenter = ev => {
      if (ev.pointerType !== 'mouse') return;
      clearTimeout(closeTimer);
      cancelDiskHover();
      if (picker.open || ev.buttons) return;
      pendingDiskOpen = window.setTimeout(() => {
        if (picker.open || !picker.isConnected || !picker.matches(':hover') ||
            picker.closest('[inert]') || document.hidden) return;
        const other = openPicker();
        if (other?.classList.contains('session-picker')) return;
        if (other) other.open = false;
        preview = true;
        picker.open = true;
      }, 200);
    };
    picker.onpointerleave = ev => {
      if (ev.pointerType !== 'mouse') return;
      cancelDiskHover();
      if (!picker.open) return;
      closeTimer = window.setTimeout(() => {
        if (!picker.matches(':hover') && !picker.querySelector('.disk-option:focus-visible')) picker.open = false;
      }, 250);
    };
    // A press should use the native details toggle, even if held past 200 ms.
    picker.onpointerdown = () => cancelDiskHover();
  }
  const input = picker.querySelector<HTMLInputElement>('input[type="search"]');
  const options = picker.querySelector<HTMLElement>('.session-options');
  function filterOptions(resetScroll: boolean) {
    if (!input || !options) return;
    const term = input.value.trim().toLowerCase();
    let any = false;
    options.querySelectorAll<HTMLElement>('[data-match]').forEach(row => {
      row.hidden = !row.dataset.match?.includes(term);
      any ||= !row.hidden;
    });
    options.querySelector<HTMLElement>('.session-no-results')!.hidden = any;
    if (resetScroll) options.scrollTop = 0;
  }
  picker.ontoggle = () => {
    if (!picker.open) preview = false;
    // Looking at another drive must not move focus or scroll the workspace.
    if (preview) return;
    if (picker.open) {
      if (input) input.focus({ preventScroll: true });
      else {
        const selected = picker.querySelector<HTMLButtonElement>('[aria-pressed="true"]');
        selected?.focus({ preventScroll: true });
        if (selected?.classList.contains('disk-option')) selected.scrollIntoView({ block: 'nearest' });
      }
    } else if (input) {
      input.value = '';
      filterOptions(true);
    }
  };
  if (input) {
    input.oninput = () => filterOptions(true);
    if (picker.open) filterOptions(false);
  }
  picker.onkeydown = ev => {
    if (!picker.open || ev.isComposing) return;
    if (ev.key === 'Enter' && input && ev.target === input && input.value.trim()) {
      ev.preventDefault();
      options?.querySelector<HTMLButtonElement>('[data-match]:not([hidden])')?.click();
    }
    if (ev.key !== 'ArrowDown' && ev.key !== 'ArrowUp') return;
    ev.preventDefault();
    const rows = Array.from(picker.querySelectorAll<HTMLButtonElement>(':is(.session-menu, .disk-menu) button:not([hidden])'));
    const index = rows.indexOf(document.activeElement as HTMLButtonElement);
    if (index < 0 && ev.key === 'ArrowDown' && input?.value.trim()) {
      options?.querySelector<HTMLButtonElement>('[data-match]:not([hidden])')?.focus();
    } else if (index === 0 && ev.key === 'ArrowUp' && input) {
      input.focus();
    } else {
      const next = ev.key === 'ArrowDown' ? index + 1 : index <= 0 ? rows.length - 1 : index - 1;
      rows[next % rows.length]?.focus();
    }
  };
}

export function onFocusIn(ev: FocusEvent) {
  const picker = openPicker();
  if (picker && ev.target instanceof Node && !picker.contains(ev.target)) picker.open = false;
}
