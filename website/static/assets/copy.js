// A button that copies the command beside it. Without JavaScript or the clipboard API there is no button.
const icon = (path) => `<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>`;
const copy = icon('<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"/>');
const done = icon('<path d="M4 12.5 9.5 18 20 6.5"/>');

if (navigator.clipboard) {
  const status = document.createElement('span');
  status.className = 'visually-hidden';
  status.setAttribute('role', 'status');
  document.body.append(status);

  for (const code of document.querySelectorAll('.install-steps pre > code')) {
    const button = document.createElement('button');
    let timer;
    button.type = 'button';
    button.className = 'copy';
    button.title = 'Copy';
    button.setAttribute('aria-label', `Copy the command: ${code.textContent.trim()}`);
    button.innerHTML = copy;
    button.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(code.textContent.trim());
      } catch {
        // The browser refused: select the text, so that a shortcut copies it.
        getSelection().selectAllChildren(code);
        status.textContent = 'Not copied. The command is selected.';
        return;
      }
      button.innerHTML = done;
      status.textContent = 'Copied';
      clearTimeout(timer);
      timer = setTimeout(() => { button.innerHTML = copy; status.textContent = ''; }, 2000);
    });
    code.parentElement.append(button);
  }
}
