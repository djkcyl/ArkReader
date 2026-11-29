import { invoke } from '@tauri-apps/api/core';
import { isMobile, isNative, isWeb } from './platform';

type Owner = 'catalog' | 'player';
const owners = new Set<Owner>();
let attempted = false,
  ownedFullscreen = false,
  wanted = false,
  locked = false;
let pending: Promise<void> | undefined;
let nativeRevision = 0,
  nativeQueue = Promise.resolve();
const orientation = () =>
  screen.orientation as ScreenOrientation & {
    lock?: (mode: string) => Promise<void>;
  };
const notify = () => window.dispatchEvent(new Event('arkreader-mobile-screen'));
const unlock = () => {
  if (locked) orientation()?.unlock();
  locked = false;
};
async function exitOwned(): Promise<void> {
  unlock();
  if (ownedFullscreen && document.fullscreenElement === document.documentElement) {
    await document.exitFullscreen().catch(() => {});
  }
  ownedFullscreen = false;
  notify();
}

/** Catalog browsing and playback share the screen, but retain separate lifetimes. */
export const mobileScreen = {
  get supported() {
    return (
      isWeb &&
      isMobile &&
      typeof document.documentElement.requestFullscreen === 'function' &&
      document.fullscreenEnabled !== false
    );
  },
  get full() {
    return document.fullscreenElement === document.documentElement;
  },
  get pending() {
    return !!pending;
  },
  enter(owner: Owner, request = true): void {
    if (!isMobile) return;
    if (!owners.size) attempted = false;
    const changed = !owners.has(owner);
    owners.add(owner);
    document.body.classList.toggle('mobile-catalog-mode', owners.has('catalog'));
    if (changed && owner === 'catalog' && isNative) this.nativeCatalog(true);
    if (request) void this.request();
    notify();
  },
  async leave(owner: Owner): Promise<void> {
    if (!isMobile) return;
    const changed = owners.delete(owner);
    document.body.classList.toggle('mobile-catalog-mode', owners.has('catalog'));
    if (changed && owner === 'catalog' && isNative) this.nativeCatalog(false);
    if (!owners.size) {
      wanted = false;
      await exitOwned();
    }
    notify();
  },
  nativeCatalog(active: boolean): void {
    const revision = ++nativeRevision;
    nativeQueue = nativeQueue
      .then(async () => {
        if (revision === nativeRevision) await invoke('app_catalog_mode', { active });
      })
      .catch(console.warn);
  },
  request(force = false): Promise<void> {
    if (
      !this.supported ||
      !owners.size ||
      navigator.userActivation?.isActive === false ||
      (attempted && !force)
    )
      return Promise.resolve();
    wanted = true;
    if (pending || this.full) return pending ?? Promise.resolve();
    attempted = true;
    let requested: Promise<void>;
    try {
      // This call must remain in the user's click, before any resource awaits.
      requested = document.documentElement.requestFullscreen({ navigationUI: 'hide' });
    } catch {
      return Promise.resolve();
    }
    pending = requested
      .then(async () => {
        ownedFullscreen = true;
        if (!wanted || !owners.size) {
          await exitOwned();
          return;
        }
        if (this.full && orientation()?.lock) {
          try {
            await orientation().lock!('landscape');
            locked = true;
          } catch {
            /* Use page rotation. */
          }
        }
        if (!wanted || !owners.size) await exitOwned();
      })
      .catch(() => {
        /* The page remains filled and can rotate without system fullscreen. */
      })
      .finally(() => {
        pending = undefined;
        notify();
      });
    notify();
    return pending;
  },
  async toggle(): Promise<void> {
    if (this.full) {
      wanted = false;
      unlock();
      await document.exitFullscreen().catch(() => {});
      ownedFullscreen = false;
      notify();
    } else await this.request(true);
  },
};

if (isWeb && isMobile)
  document.addEventListener('fullscreenchange', () => {
    if (!mobileScreen.full) {
      wanted = false;
      ownedFullscreen = false;
      unlock();
    }
    notify();
  });
