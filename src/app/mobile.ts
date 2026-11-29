import { invoke } from '@tauri-apps/api/core';
import { isMobile, isNative } from './platform';

let mounted = false;
export function mountMobilePlatform(): void {
  if (!isMobile || mounted) return;
  mounted = true;
  document.body.classList.add('mobile-app');
  const applyInsets = (values: Record<string, number>) => {
    for (const edge of ['top', 'right', 'bottom', 'left']) {
      const value = Math.max(0, Number(values[edge]) || 0);
      document.documentElement.style.setProperty(`--safe-${edge}`, `${value}px`);
    }
    viewport();
  };
  window.addEventListener('arkreader-insets', (event) => {
    applyInsets((event as CustomEvent<Record<string, number>>).detail);
  });
  const viewport = () => {
    const height = window.visualViewport?.height ?? window.innerHeight;
    document.documentElement.style.setProperty('--mobile-height', `${height}px`);
    document.documentElement.style.setProperty(
      '--mobile-width',
      `${window.visualViewport?.width ?? innerWidth}px`,
    );
    document.documentElement.style.setProperty(
      '--mobile-left',
      `${window.visualViewport?.offsetLeft ?? 0}px`,
    );
    document.documentElement.style.setProperty(
      '--mobile-top',
      `${window.visualViewport?.offsetTop ?? 0}px`,
    );
    window.dispatchEvent(new Event('arkreader-mobile-viewport'));
  };
  viewport();
  window.visualViewport?.addEventListener('resize', viewport);
  window.visualViewport?.addEventListener('scroll', viewport);
  window.addEventListener('resize', viewport);
  if (isNative)
    void invoke<Record<string, number>>('app_insets').then(applyInsets).catch(console.warn);
}
