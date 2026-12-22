import morphdom from 'morphdom';

export function patchScreen(root: HTMLElement, html: string) {
  morphdom(root, `<div>${html}</div>`, {
    childrenOnly: true,
    getNodeKey(node) {
      if (!(node instanceof Element)) return;
      if (node.id) return node.id;
      // Action buttons inside a row repeat its key. Only the row owns it.
      const row = node.getAttribute('data-row-key');
      if (row && node.classList.contains('grid-row')) return 'row:' + row;
      if (row && node.classList.contains('ov-rank-row')) return 'rank:' + row;
      if (node.nodeName === 'OPTION') return 'option:' + node.getAttribute('value');
      if (node.hasAttribute('data-cfg-key')) return 'setting:' + node.getAttribute('data-cfg-key');
      return node.getAttribute('data-ui-key');
    },
    onBeforeElUpdated(current, next) {
      if (current === document.activeElement && current.matches('.setting-input')) return false;
      if (current.matches('.rail-capacity[data-tip-dismissed]') && next.matches('.rail-capacity')) {
        next.setAttribute('data-tip-dismissed', '');
      }
      // Keep the open volume menu, including its focus, across a scan or a live update.
      if (current.matches('.disk-picker[open]') && next.matches('.disk-picker')) next.setAttribute('open', '');
      // Keep the project menu and its search intact as live multi-select updates the list.
      if (current.matches('.session-picker[open]') && next.matches('.session-picker')) {
        if (current.id !== 'project-picker') return false;
        next.setAttribute('open', '');
      }
      if (current.id === 'project-search' && current.closest('details[open]')) return false;
      if (current.matches('.project-more-info[open]') && next.matches('.project-more-info')) next.setAttribute('open', '');
      if (current.matches('.cleanup-details[open]') && next.matches('.cleanup-details')) next.setAttribute('open', '');
      if (current.matches('details.scan-processes[open]') && next.matches('details.scan-processes')) next.setAttribute('open', '');
      return !current.isEqualNode(next);
    },
  });
}

export function interactionInProgress() {
  // :active also matches the ancestors of the pressed row, button or card.
  // Native pickers don't consistently expose :open. Keep the select until change or blur.
  return document.querySelector('#root:active, #root select:is(:focus, :open)') !== null;
}
