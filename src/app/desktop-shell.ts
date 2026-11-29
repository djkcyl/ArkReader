import { desktop, isMobile, isWeb } from './platform';
import { resourceRequest, prepareRemoteOperation, type OperationStatus } from './resource-api';
import './desktop-shell.css';
import './qol.css';
import { mountWindowChrome } from './window-chrome';
import { VersionNotice, type ResourceUpdate } from './version-notice';
import { AppUpdates } from './app-updates';
import { HomeMusic } from './home-music';
import type { PreparedStartupMusic } from './home-music-boot';
import { AudioPage } from './audio-page';
import { confirmAction } from './action-confirm';
import { mountResourceSource } from './resource-source';
import { DownloadPage, adoptStartupDownloads } from './download-page';
import {
  applicationPages,
  createApplicationRail,
  decorateApplicationHeader,
  markApplicationPage,
  type ApplicationPage,
} from './application-chrome';
import externalArrow from './external-arrow.svg?raw';
interface Status {
  version: string | null;
  stories: number;
  storyPlayerScripts: number;
  resourceUpdate?: ResourceUpdate;
  baseResources?: { ready: boolean; bundleCount?: number; coverCount?: number };
  job: Partial<OperationStatus> & { running: boolean; message: string; error: string | null };
}
interface Storage extends Status {
  dataPath: string;
  runtimePath: string;
  originalBytes: number | null;
  originalFiles: number | null;
  temporaryBytes: number | null;
  reusableBytes: number | null;
  indexBytes: number | null;
  unusedBytes: number | null;
  reclaimableBytes: number | null;
  inUseBytes: number | null;
  scanned: boolean;
}
export function formatBytes(bytes: number | null): string {
  if (bytes === null) return '待统计';
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024,
    index = 0;
  while (value >= 1024 && index < 3) {
    value /= 1024;
    index++;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[index]}`;
}
export function mountDesktopShell(options: {
  leave: () => void;
  reload: () => Promise<void>;
  music?: PreparedStartupMusic;
  suspendForAudio: () => (() => void) | undefined;
  previewUi: () => void;
}): void {
  document.body.classList.add('desktop-app');
  const requestedPage = document.body.dataset.desktopPage as ApplicationPage;
  const initialPage = isWeb && applicationPages.includes(requestedPage) ? requestedPage : 'library';
  document.body.dataset.desktopPage = 'library';
  const rail = createApplicationRail();
  markApplicationPage(rail, 'library');
  document.body.prepend(rail);
  const header = document.querySelector<HTMLElement>('.brand')!;
  header.querySelector('.subtitle')!.textContent = '明日方舟 · 剧情档案';
  const titleLink = header.querySelector<HTMLAnchorElement>('a')!;
  titleLink.onclick = (event) => {
    event.preventDefault();
    show('library');
  };
  decorateApplicationHeader(header);
  mountWindowChrome(header);
  const homeMusic = new HomeMusic(header, options.music);
  const audioPage = new AudioPage(() => show('library'), options.previewUi);
  const downloads = isWeb ? (adoptStartupDownloads() ?? new DownloadPage()) : undefined;
  downloads?.setReady(true);
  let resumeAudioPage: (() => void) | undefined;
  (window as unknown as { arkreaderHomeMusic: HomeMusic }).arkreaderHomeMusic = homeMusic;
  const resources = document.createElement('section');
  resources.id = 'desktop-resources';
  resources.className = 'desktop-page';
  resources.hidden = true;
  resources.innerHTML = /* HTML */ `<div class="desktop-page-heading">
      <div>
        <span class="desktop-eyebrow">YOUR LOCAL LIBRARY</span>
        <h1>资源与资料库</h1>
        <p>按需下载，随时阅读。</p>
      </div>
      <div class="desktop-heading-actions">
        <button id="resource-refresh">刷新统计 ↻</button
        ><button id="resource-story-cache">管理已下载剧情</button>
      </div>
    </div>
    <div class="desktop-storage-grid">
      <article>
        <span>已下载资源</span><strong id="storage-original">待统计</strong
        ><small id="storage-files">原始资源包与内置文件，多个剧情可共用</small>
      </article>
      <article>
        <span>已解包缓存</span><strong id="storage-reusable">待统计</strong
        ><small>已生成的界面、图片和音乐，下次直接复用</small>
      </article>
      <article>
        <span>临时文件</span><strong id="storage-temp">待统计</strong
        ><small id="storage-temp-hint">本次运行生成的文件，退出应用自动清理</small>
      </article>
    </div>
    <p class="desktop-storage-note">
      <span id="storage-stories"></span> · <span id="storage-version"></span> ·
      <span id="storage-index">索引数据：待统计</span>
    </p>
    <p class="storage-protection-note">以下清理均保留设置、收藏和阅读记录。</p>
    <article class="desktop-card library-location">
      <h2>资料库位置</h2>
      <div class="library-path-row">
        <input class="desktop-path" id="storage-path" readonly aria-label="资料库位置" /><button
          id="resource-open"
        >
          打开文件夹 ${externalArrow}
        </button>
      </div>
      <p>资料库保存在系统用户目录，更新程序不影响已下载资源。</p>
    </article>
    <article class="desktop-card cache-policy">
      <div>
        <h2>清理剧情解包缓存</h2>
        <p id="storage-reclaimable">可清理缓存：待统计</p>
        <dl class="cache-policy-scope">
          <div>
            <dt>删除</dt>
            <dd>剧情图片、音频、视频等闲置的解包文件和转换结果。</dd>
          </div>
          <div>
            <dt>保留</dt>
            <dd>原始下载包，以及常用界面、字体、封面和主页音乐的缓存。</dd>
          </div>
        </dl>
        <p class="cache-policy-effect">下次播放或查看图片时，按需从原始包重新生成。</p>
      </div>
      <button id="resource-clear" data-resource-action>清理剧情解包缓存</button>
    </article>
    <article class="desktop-card cache-policy">
      <div>
        <h2>删除不再需要的原始包</h2>
        <p id="storage-unused">可删除原始包：待统计</p>
        <dl class="cache-policy-scope">
          <div>
            <dt>删除</dt>
            <dd>没有任何已下载剧情或常用界面需要的原始包及其校验文件。</dd>
          </div>
          <div>
            <dt>保留</dt>
            <dd>已下载剧情需要的原始包、共用资源，以及已解包的缓存。</dd>
          </div>
        </dl>
        <p class="cache-policy-effect">
          与是否解包、是否看过无关。以后再次需要这些包时会重新下载。
        </p>
      </div>
      <button id="resource-prune" data-resource-action>删除不再需要的原始包</button>
    </article>
    <article class="desktop-card cache-policy">
      <div>
        <h2>清空全部解包缓存</h2>
        <p>用于排查界面、图片或声音异常。</p>
        <dl class="cache-policy-scope">
          <div>
            <dt>删除</dt>
            <dd>界面和播放素材的全部解包缓存，包括字体、封面、音乐、剧情图片和影片。</dd>
          </div>
          <div>
            <dt>保留</dt>
            <dd>所有原始下载包；仍在使用的生成文件在退出应用后释放。</dd>
          </div>
        </dl>
        <p class="cache-policy-effect">
          下次使用时重新解包和转换，加载会变慢。原始包还在就无需重新下载。
        </p>
      </div>
      <button id="resource-rebuild" data-resource-action>清空全部解包缓存</button>
    </article>
    <p class="storage-protection-note">
      要删除某段或整章剧情的下载，请使用上方的“管理已下载剧情”。
    </p>`;
  resources.append(resources.querySelector('.library-location')!);
  const about = document.createElement('section');
  about.id = 'desktop-about';
  about.className = 'desktop-page';
  about.hidden = true;
  about.innerHTML = /* HTML */ `<div class="desktop-page-heading">
      <div>
        <span class="desktop-eyebrow">ARKREADER / APPLICATION</span>
        <h1>ArkReader <span id="desktop-version"></span></h1>
        <p>一个跨平台的《明日方舟》剧情播放器。</p>
        <nav class="app-links" aria-label="项目链接">
          <a href="https://ar.aunly.cn/" target="_blank" rel="noopener noreferrer"
            >官方网站 ${externalArrow}</a
          >
          <a href="https://github.com/djkcyl/ArkReader" target="_blank" rel="noopener noreferrer"
            >GitHub ${externalArrow}</a
          >
          <a
            href="https://github.com/djkcyl/ArkReader/releases"
            target="_blank"
            rel="noopener noreferrer"
            >更新说明 ${externalArrow}</a
          >
          <a
            href="https://github.com/djkcyl/ArkReader/issues"
            target="_blank"
            rel="noopener noreferrer"
            >问题反馈 ${externalArrow}</a
          >
        </nav>
      </div>
    </div>
    <article class="desktop-card">
      <h2>快捷操作</h2>
      <dl class="app-shortcuts">
        ${(isMobile
          ? [
              ['轻点画面', '推进对白'],
              ['长按画面', '快速播放'],
              ['长按后上下滑动', '切换倍速'],
              ['系统返回', '返回或关闭弹窗'],
            ]
          : [
              ['Ctrl / ⌘ + K', '搜索剧情'],
              ['双击剧情', '直接播放'],
              ['空格', '推进对白'],
              ['按住 Ctrl', '32× 快进'],
              ['A', '切换自动播放'],
              ['F10', '窗口全屏'],
              ['Esc', '返回或取消'],
            ]
        )
          .map(([action, description]) => `<div><dt>${action}</dt><dd>${description}</dd></div>`)
          .join('')}
      </dl>
    </article>
    <div class="app-guide">
      <article class="desktop-card">
        <h2>阅读与回顾</h2>
        <h3>继续阅读</h3>
        <p>历史记录保留最高阅读进度。再次打开剧情时，可继续阅读或从头播放。</p>
        <h3>回到某一段</h3>
        <p>点击 LOG 中的台词，或展开“剧情脚本”选择对应行，即可跳转。</p>
        <h3>分享剧情</h3>
        <p>播放器设置中的“复制剧情链接”可生成分享链接，对方可在网页中打开同一段剧情。</p>
      </article>
      <article class="desktop-card">
        <h2>缓存与声音</h2>
        <h3>下载与清理</h3>
        <p>
          在“下载”中查看已下载剧情，按章节筛选、批量下载或删除。常用界面保留复用，其余文件可在“资源”中分类清理。
        </p>
        <h3>分开调节音量</h3>
        <p>“声音”页可分别调节界面音效、主页音乐和剧情播放音量。</p>
        <h3>本地记录</h3>
        <p>
          ${isWeb ? '收藏、阅读记录和资源保存在当前浏览器中。清除网站数据会将它们一并删除。' : '资料库与阅读记录保存在系统用户目录，更新或替换程序不会清除它们。'}
        </p>
      </article>
    </div>
    <article class="desktop-card">
      <h2>关于项目</h2>
      <p>由 djkcyl 开发维护。游戏资源来自官方公开资源及 PRTS 镜像，无需安装游戏或登录账号。</p>
      <p>
        遇到问题时，请在 GitHub 反馈中附上应用版本、设备与浏览器、剧情名称，以及出现问题的位置。
      </p>
    </article>
    <p class="desktop-fineprint">非官方项目。剧情、图像与音频版权归原权利人所有。</p>`;
  const notice = document.createElement('p');
  notice.id = 'resource-message';
  notice.className = 'desktop-toast';
  notice.setAttribute('role', 'status');
  notice.hidden = true;
  header.after(resources, audioPage.root, about);
  if (downloads) header.after(downloads.root);
  document.getElementById('app')!.append(notice);
  const versions = new VersionNotice(resources, () => show('resources'));
  if (!isWeb) new AppUpdates(about, rail, () => show('about'));
  mountResourceSource(
    resources
      .querySelector('.desktop-page-heading')!
      .insertAdjacentElement('afterend', document.createElement('div'))!,
  );
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  let busy = false,
    poll: ReturnType<typeof setTimeout> | undefined,
    jobRunning = false,
    scanBusy = false,
    scanQueued = false,
    storageSeen = false,
    reclaimableBytes: number | null = null,
    unusedBytes: number | null = null,
    refreshGeneration = 0,
    noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function message(value: string, error = false) {
    clearTimeout(noticeTimer);
    notice.textContent = value;
    notice.hidden = !value;
    notice.classList.toggle('is-error', error);
    if (value && !error) noticeTimer = setTimeout(() => (notice.hidden = true), 5000);
  }
  function controls() {
    for (const button of resources.querySelectorAll<HTMLButtonElement>('[data-resource-action]'))
      button.disabled =
        busy ||
        jobRunning ||
        (button.id === 'resource-clear' && reclaimableBytes === 0) ||
        (button.id === 'resource-prune' && unusedBytes === 0);
    $<HTMLButtonElement>('resource-refresh').disabled = scanBusy;
  }
  function show(page: ApplicationPage) {
    if (page === 'downloads' && !downloads) return;
    const previous = document.body.dataset.desktopPage;
    if (page === previous) {
      if (page === 'library' && document.body.matches('.playing,.resource-loading'))
        options.leave();
      return;
    }
    let resume: (() => void) | undefined;
    if (previous === 'audio' && resumeAudioPage) {
      if (page === 'library') resume = resumeAudioPage;
      else options.leave();
      resumeAudioPage = undefined;
    } else if (page === 'audio' && document.body.matches('.playing:not(.resource-loading)')) {
      resumeAudioPage = options.suspendForAudio();
    } else if (document.body.matches('.playing,.resource-loading')) options.leave();
    document.body.dataset.desktopPage = page;
    if (isWeb) {
      const url = new URL(location.href);
      if (page === 'downloads') url.searchParams.set('page', 'downloads');
      else url.searchParams.delete('page');
      history.replaceState(history.state, '', url);
    }
    resources.hidden = page !== 'resources';
    about.hidden = page !== 'about';
    audioPage.root.hidden = page !== 'audio';
    if (downloads) downloads.root.hidden = page !== 'downloads';
    audioPage.setPlaying(!!resumeAudioPage);
    markApplicationPage(rail, page);
    window.scrollTo(0, 0);
    resume?.();
    if (page === 'audio') audioPage.focus();
    if (page === 'resources') void refresh();
  }
  document.addEventListener('arkreader-show-library', () => show('library'));
  if (initialPage !== 'library') show(initialPage);
  for (const button of rail.querySelectorAll<HTMLButtonElement>('button[data-page]'))
    button.onclick = () =>
      show(button.dataset.page as 'library' | 'resources' | 'audio' | 'about' | 'downloads');
  function displayStatus(data: Status) {
    versions.update(data.resourceUpdate);
    $('storage-stories').textContent = `目录共 ${data.storyPlayerScripts.toLocaleString()} 段剧情`;
    $('storage-version').textContent = data.version ? `版本 ${data.version}` : '尚未建立目录';
    jobRunning = data.job.running;
    controls();
  }
  async function monitor(): Promise<void> {
    clearTimeout(poll);
    try {
      const data = await resourceRequest<Status>('/api/status');
      displayStatus(data);
      if (data.job.running) poll = setTimeout(() => void monitor(), 500);
    } catch (error) {
      message(String(error), true);
    }
  }
  function displayStorage(data: Storage) {
    displayStatus(data);
    displayPath(data.dataPath);
    if (!data.scanned && storageSeen) return;
    if (data.scanned) storageSeen = true;
    $('storage-original').textContent = formatBytes(data.originalBytes);
    $('storage-temp').textContent = formatBytes(data.temporaryBytes);
    $('storage-temp-hint').textContent = data.inUseBytes
      ? `其中 ${formatBytes(data.inUseBytes)} 仍在使用，退出应用后释放`
      : '本次运行生成的文件，退出应用自动清理';
    $('storage-reusable').textContent = formatBytes(data.reusableBytes);
    $('storage-index').textContent = '索引数据：' + formatBytes(data.indexBytes);
    $('storage-unused').textContent =
      data.unusedBytes === 0
        ? '暂无可删除的多余原始包'
        : '可删除原始包：' + formatBytes(data.unusedBytes);
    reclaimableBytes = data.reclaimableBytes;
    unusedBytes = data.unusedBytes;
    $('storage-reclaimable').textContent =
      reclaimableBytes === 0
        ? '暂无可清理的剧情解包缓存'
        : '可清理缓存：' + formatBytes(reclaimableBytes);
    controls();
    $('storage-files').textContent =
      data.originalFiles === null
        ? '点击“刷新统计”查看'
        : `${data.originalFiles.toLocaleString()} 个原始文件 · 多段剧情可共用`;
  }
  async function refresh() {
    const generation = ++refreshGeneration;
    try {
      const data = await resourceRequest<Storage>('/api/storage?scan=false');
      if (generation !== refreshGeneration) return;
      displayStorage(data);
      await monitor();
      if (!data.scanned) void scan();
    } catch (error) {
      message(String(error), true);
    }
  }
  async function scan() {
    if (scanBusy) {
      scanQueued = true;
      return;
    }
    scanQueued = false;
    scanBusy = true;
    controls();
    try {
      displayStorage(await resourceRequest<Storage>('/api/storage'));
    } catch (error) {
      message(String(error), true);
    } finally {
      scanBusy = false;
      controls();
      if (scanQueued && document.body.dataset.desktopPage === 'resources') void scan();
    }
  }
  async function action(work: () => Promise<void>) {
    if (busy) return;
    busy = true;
    controls();
    message('');
    try {
      await work();
    } catch (error) {
      message(String(error).replace(/^Error: /, ''), true);
    } finally {
      busy = false;
      controls();
      await refresh();
    }
  }
  $('resource-refresh').onclick = () => void scan();
  $('resource-story-cache').onclick = () =>
    document.dispatchEvent(new Event('arkreader-manage-downloads'));
  $('resource-open').onclick = () =>
    void desktop.openLibrary().catch((error) => message(String(error), true));
  if (isMobile || isWeb) $('resource-open').closest('article')?.setAttribute('hidden', '');
  document.addEventListener('arkreader-cache-finished', () => {
    if (document.body.dataset.desktopPage === 'resources') void scan();
  });
  document.addEventListener('arkreader-storage-error', (event) =>
    message(String((event as CustomEvent).detail), true),
  );
  for (const [id, scope, title, detail, finished] of [
    [
      'resource-clear',
      'optional',
      '清理剧情解包缓存？',
      '删除：剧情图片、音频、视频等闲置的解包文件和转换结果。\n保留：原始下载包、常用界面、字体、封面和主页音乐缓存，以及设置、收藏和阅读记录。\n下次播放或查看图片时，从原始包按需重新生成。',
      '剧情解包缓存已清理，原始下载包和常用界面缓存已保留。',
    ],
    [
      'resource-prune',
      'unused',
      '删除不再需要的原始包？',
      '删除：没有任何已下载剧情或常用界面需要的原始包及其校验文件。\n保留：已下载剧情需要的包、共用资源、已解包缓存，以及设置、收藏和阅读记录。\n与是否解包、是否看过无关。以后再次需要这些包时会重新下载。',
      '多余原始包已删除，已下载剧情需要的包和已解包缓存已保留。',
    ],
    [
      'resource-rebuild',
      'rebuild',
      '清空全部解包缓存？',
      '删除：界面和播放素材的全部解包缓存，包括字体、封面、音乐、剧情图片和影片。\n保留：所有原始下载包，以及设置、收藏和阅读记录。仍在使用的生成文件在退出应用后释放。\n下次使用时重新解包和转换，加载会变慢。原始包还在就无需重新下载。',
      '解包缓存已清空，原始下载包已保留。下次使用时会重新生成。',
    ],
  ] as const)
    $(id).onclick = () =>
      void action(async () => {
        if (!(await confirmAction(title, detail, '确认清理'))) return;
        try {
          const result = await prepareRemoteOperation<{ removedBytes: number }>(
            '/api/storage/cleanup',
            { scope },
            new AbortController().signal,
            (state) => message(state.message),
          );
          message(`已清理 ${formatBytes(result.removedBytes)}。${finished}`);
        } finally {
          // A cancelled or failed cleanup may already have removed some files.
          if (scope !== 'unused')
            document.dispatchEvent(new Event('arkreader-gallery-cache-cleared'));
          document.dispatchEvent(new Event('arkreader-downloads-changed'));
        }
      });
  function displayPath(path: string) {
    const field = $<HTMLInputElement>('storage-path');
    field.value = path.replace(/^\\\\\?\\/, '');
    field.title = field.value;
  }
  void desktop
    .info()
    .then((info) => {
      $('desktop-version').textContent = 'v' + info.version;
      $('rail-version').textContent = 'v' + info.version;
      displayPath(info.library);
      if (info.displayRecovery) message(info.displayRecovery);
    })
    .catch((error) => message(String(error), true));
  void resourceRequest<Status>('/api/status')
    .then(displayStatus)
    .catch((error) => message(String(error), true));
}
