let ordinary: string | undefined;
let native: string | undefined;
let nativeActive = false;

export function directoryChapter(): string | undefined {
  if (document.body.dataset.desktopPage && document.body.dataset.desktopPage !== 'library') return;
  if (document.querySelector<HTMLElement>('#library-catalog')?.hidden) return;
  return nativeActive ? native : ordinary;
}
export function directoryMusic(source: 'catalog' | 'native', group?: string, active = true) {
  if (source === 'catalog') ordinary = group;
  else {
    native = group;
    nativeActive = active;
  }
  document.dispatchEvent(new Event('arkreader-directory-music'));
}
