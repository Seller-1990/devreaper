import { submitEntry } from '../actions/management.ts';
import { setFilter } from '../actions/navigation.ts';
import { runUpdateConfig, setRootDraft, submitProjectRootDraft, syncRootDraft } from '../actions/settings.ts';
import { ui } from '../console/store.ts';
import { render } from '../views/workspace.ts';
import { bindPicker } from './pickers.ts';

export function bindFormControls(root: HTMLElement) {
  root.querySelectorAll<HTMLDetailsElement>('.session-picker, .disk-picker').forEach(bindPicker);
  const capacity = root.querySelector<HTMLButtonElement>('.rail-capacity');
  if (capacity) {
    const reset = () => delete capacity.dataset.tipDismissed;
    capacity.onpointerleave = reset;
    capacity.onblur = reset;
    capacity.onclick = () => { capacity.dataset.tipDismissed = ''; };
  }

  const searchInput = document.getElementById('view-search') as HTMLInputElement | null;
  if (searchInput) {
    searchInput.oninput = () => {
      ui.searchQuery = searchInput.value;
      render();
    };
  }

  const detail = root.querySelector<HTMLSelectElement>('#cleanup-detail');
  if (detail) {
    detail.onchange = () => {
      detail.blur();
      setFilter(detail.value);
    };
  }

  const form = root.querySelector<HTMLFormElement>('.entry-modal');
  const draft = ui.pendingAction;
  if (form && draft?.kind === 'entry') {
    form.oninput = ev => {
      const input = ev.target;
      if (!(input instanceof HTMLInputElement)) return;
      if (input.name === 'target' || input.name === 'name' || input.name === 'note') draft[input.name] = input.value;
      draft.error = '';
      form.querySelector('#entry-error')!.textContent = '';
      form.querySelector<HTMLButtonElement>('[type="submit"]')!.disabled = Boolean(ui.busyKey) || !draft.target.trim();
    };
    form.onsubmit = ev => {
      ev.preventDefault();
      void submitEntry(draft);
    };
  }

  const rootInput = document.getElementById('project-root-input') as HTMLInputElement | null;
  if (rootInput) {
    if (rootInput.value !== ui.projectRootDraft) rootInput.value = ui.projectRootDraft;
    syncRootDraft(rootInput);
    rootInput.oninput = () => {
      setRootDraft(rootInput.value);
      syncRootDraft(rootInput);
    };
    rootInput.onkeydown = (e) => {
      if (e.key === 'Enter' && !e.isComposing && !e.repeat) {
        e.preventDefault();
        void submitProjectRootDraft();
      }
    };
  }

  document.querySelectorAll<HTMLInputElement>('.setting-input[data-cfg-key]').forEach((inp) => {
    inp.onchange = () => {
      const key = inp.dataset.cfgKey;
      const orig = inp.dataset.orig ?? '';
      const raw = inp.value.trim();
      if (!key) return;
      if (!raw || raw === orig) {
        inp.value = orig;
        return;
      }
      void runUpdateConfig(key, raw).then((ok) => {
        if (!ok) {
          inp.value = orig;
        }
      });
    };
    inp.onkeydown = (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        inp.blur();
      }
    };
  });
}
