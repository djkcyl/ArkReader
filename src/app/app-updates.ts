import { invoke } from '@tauri-apps/api/core';
import { setControlLabel } from '../player/control-label';
import './app-updates.css';

interface AppUpdate {
  currentVersion: string;
  version: string;
  available: boolean;
  packageId: string;
  downloadUrl: string;
  releaseUrl: string;
}
const cacheKey = 'arkreader.appUpdate';
const dismissedKey = 'arkreader.dismissedAppUpdate';
const checkInterval = 6 * 60 * 60 * 1000;

/** Application releases are separate from the resource-version notice. */
export class AppUpdates {
  private card = document.createElement('article');
  private banner = document.createElement('aside');
  private latest?: AppUpdate;
  private busy = false;
  private dismissed = '';
  private checkedAt = 0;
  constructor(
    about: HTMLElement,
    private rail: HTMLElement,
    show: () => void,
  ) {
    this.card.id = 'app-update-card';
    this.card.className = 'desktop-card app-update-card';
    this.card.innerHTML = `<div><h2>程序更新</h2><p data-update-status role="status">启动后自动检查新版本。</p>
      <p data-update-version>当前版本：v${__APP_VERSION__}</p><small data-update-time></small>
      <p data-update-hint hidden></p></div><div class="app-update-actions">
      <button type="button" data-update-check>检查更新</button>
      <button type="button" data-update-download hidden>前往下载页</button>
      <button type="button" data-update-notes hidden>更新说明</button></div>`;
    about.querySelector('.desktop-page-heading')!.after(this.card);
    this.banner.className = 'app-update-banner';
    this.banner.hidden = true;
    this.banner.setAttribute('role', 'status');
    this.banner.innerHTML =
      '<span></span><button type="button" data-update-view>查看更新</button><button type="button" data-update-dismiss>稍后再说</button>';
    document.querySelector('.library-tabs')!.after(this.banner);
    this.button('check').onclick = () => void this.check();
    this.button('download').onclick = () => void this.open(this.latest?.downloadUrl);
    this.button('notes').onclick = () => void this.open(this.latest?.releaseUrl);
    this.banner.querySelector<HTMLButtonElement>('[data-update-view]')!.onclick = () => {
      show();
      this.card.scrollIntoView({ block: 'start', behavior: 'smooth' });
    };
    this.banner.querySelector<HTMLButtonElement>('[data-update-dismiss]')!.onclick = () => {
      this.dismissed = this.latest?.version ?? '';
      this.banner.hidden = true;
      try {
        localStorage.setItem(dismissedKey, this.dismissed);
      } catch {
        /* Storage is optional. */
      }
    };
    try {
      this.dismissed = localStorage.getItem(dismissedKey) ?? '';
      const saved = JSON.parse(localStorage.getItem(cacheKey) ?? 'null');
      if (
        saved &&
        this.valid(saved.update) &&
        Number.isFinite(saved.checkedAt) &&
        saved.checkedAt <= Date.now()
      ) {
        this.checkedAt = saved.checkedAt;
        this.render(saved.update);
      }
    } catch {
      /* Check again if a saved result cannot be read. */
    }
    if (Date.now() - this.checkedAt >= checkInterval)
      setTimeout(() => {
        if (Date.now() - this.checkedAt >= checkInterval) void this.check();
      }, 1500);
  }
  private button(action: string) {
    return this.card.querySelector<HTMLButtonElement>(`[data-update-${action}]`)!;
  }
  private valid(value: AppUpdate | undefined): value is AppUpdate {
    return (
      !!value &&
      value.currentVersion === __APP_VERSION__ &&
      /^\d+\.\d+\.\d+$/.test(value.version) &&
      typeof value.available === 'boolean' &&
      (value.downloadUrl === 'https://ar.aunly.cn/?page=downloads' ||
        value.downloadUrl === value.releaseUrl) &&
      value.releaseUrl === `https://github.com/djkcyl/ArkReader/releases/tag/v${value.version}`
    );
  }
  private render(update: AppUpdate): void {
    this.latest = update;
    this.card.querySelector('[data-update-status]')!.textContent = update.available
      ? `发现新版本 v${update.version}`
      : '当前版本无需更新';
    this.card.querySelector('[data-update-version]')!.textContent =
      `当前版本：v${__APP_VERSION__} · 最新正式版：v${update.version}`;
    this.card.querySelector('[data-update-time]')!.textContent =
      `上次检查：${new Date(this.checkedAt).toLocaleString('zh-CN')}`;
    const hint = this.card.querySelector<HTMLElement>('[data-update-hint]')!;
    hint.hidden = !update.available;
    hint.textContent =
      (update.packageId === 'android-universal.apk' ? '此设备请选择通用 APK。' : '') +
      '覆盖安装新版会保留资料库、设置和阅读记录。';
    this.button('download').hidden = this.button('notes').hidden = !update.available;
    this.banner.querySelector('span')!.textContent = `ArkReader v${update.version} 已发布`;
    this.banner.hidden = !update.available || this.dismissed === update.version;
    const entry = this.rail.querySelector<HTMLButtonElement>('[data-page="about"]')!;
    entry.toggleAttribute('data-app-update', update.available);
    entry.title = update.available ? `应用信息 · 有新版本 v${update.version}` : '应用信息';
  }
  private async open(url: string | undefined): Promise<void> {
    if (!url) return;
    try {
      await invoke('plugin:opener|open_url', { url });
    } catch {
      this.card.querySelector('[data-update-status]')!.textContent = '未能打开浏览器，请稍后重试。';
    }
  }
  private async check(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    const button = this.button('check');
    button.disabled = true;
    setControlLabel(button, '正在检查…');
    const status = this.card.querySelector<HTMLElement>('[data-update-status]')!;
    status.textContent = '正在检查程序更新…';
    status.title = '';
    try {
      const update = await invoke<AppUpdate>('app_check_update');
      if (!this.valid(update)) throw Error('程序更新信息无效。');
      this.checkedAt = Date.now();
      this.render(update);
      try {
        localStorage.setItem(cacheKey, JSON.stringify({ update, checkedAt: this.checkedAt }));
      } catch {
        /* A successful check does not require storage. */
      }
    } catch (error) {
      status.textContent = '暂时无法检查更新，请稍后重试。';
      status.title = String(error);
    } finally {
      this.busy = false;
      button.disabled = false;
      setControlLabel(button, '检查更新');
    }
  }
}
