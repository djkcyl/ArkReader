import { StoryAudio } from '../player/audio';
import { abortable } from '../player/asset-load';
import { resourceRequest, releasePreparedResources } from './resource-api';
import { transferSpeed } from './transfer-labels';
import './home-music.css';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isDesktop, isWeb } from './platform';
import { audioLevels } from './audio-levels';
import { syncApplicationControl } from './native-controls';
import { directoryChapter } from './directory-music';
import { PopupMotion } from './popup-motion';
import {
  chooseChapterMusic,
  chapterClockDelay,
  chapterOptionAvailable,
  type ChapterTrack,
  type ChapterSelection,
  type ChapterAutoMemory,
} from './chapter-music';
import { parseShelf, type ProgressLedger } from './reading-state';

import {
  musicSettings,
  saveMusicSettings,
  prepareMusic,
  type MusicCatalog,
  type MusicPack,
  type MusicSettings,
} from './home-music-source';
import type { PreparedStartupMusic } from './home-music-boot';
interface Pending {
  id: string;
  abort: AbortController;
  audio?: StoryAudio;
  chapter?: string;
  option?: string;
  name?: string;
}

export class HomeMusic {
  private enabled = true;
  private volume = 0.25;
  private selected = '';
  private followChapter = true;
  private chapters?: ChapterTrack[];
  private chaptersPending?: Promise<void>;
  private chaptersError = false;
  private chapterSettings: MusicSettings['chapters'];
  private reading: ProgressLedger = {};
  private selection?: ChapterSelection;
  private selectionChapter?: string;
  private automaticMemory?: ChapterAutoMemory;
  private clockTimer?: ReturnType<typeof setTimeout>;
  private tracksIdentity = '';
  private retiring?: { audio: StoryAudio; pack: MusicPack; timer: ReturnType<typeof setTimeout> };
  private storyActive = false;
  private disposed = false;
  private minimized = false;
  private backgrounded = false;
  private windowRevision = 0;
  private unlisten: (() => void)[] = [];
  private state = 'loading';
  private detail = '读取曲目…';
  private catalog?: MusicCatalog;
  private catalogPending?: Promise<void>;
  private pending?: Pending;
  private failedTarget?: string;
  private current?: { id: string; audio: StoryAudio; pack: MusicPack };
  private audioState = Promise.resolve();
  private selectionTimer?: ReturnType<typeof setTimeout>;
  private popup?: PopupMotion;
  private button = document.createElement('button');
  private panel = document.createElement(
    typeof HTMLElement.prototype.showPopover === 'function' ? 'section' : 'dialog',
  );
  constructor(header: HTMLElement, prepared?: PreparedStartupMusic) {
    const settings = musicSettings();
    this.enabled = settings.enabled;
    this.volume = audioLevels.get('theme') / 100;
    this.selected = settings.track;
    this.followChapter = settings.followChapter;
    this.chapterSettings = settings.chapters;
    try {
      this.reading = parseShelf(localStorage.getItem('arkreader.shelf')).progress;
    } catch {}
    this.button.id = 'home-music-button';
    this.button.type = 'button';
    this.button.title = '主页音乐';
    this.button.setAttribute('aria-label', '主页音乐');
    this.button.setAttribute('aria-controls', 'home-music-panel');
    this.button.setAttribute('aria-expanded', 'false');
    this.button.innerHTML =
      '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 17V5l11-2v12M9 9l11-2"/><ellipse cx="6" cy="18" rx="3" ry="2"/><ellipse cx="17" cy="16" rx="3" ry="2"/></svg><span>主页音乐</span>';
    header.insertBefore(this.button, header.querySelector('.window-controls'));
    this.panel.id = 'home-music-panel';
    if (!(this.panel instanceof HTMLDialogElement)) this.panel.setAttribute('popover', 'manual');
    this.panel.setAttribute('aria-labelledby', 'home-music-title');
    this.panel.innerHTML =
      '<header><h2 id="home-music-title">主页音乐</h2><button id="home-music-close" type="button" aria-label="关闭音乐面板">×</button></header><label class="home-music-switch"><span>播放音乐</span><input id="home-music-enabled" type="checkbox"></label><label class="home-music-volume" for="home-music-volume"><span>音量</span><output id="home-music-volume-value"></output><input id="home-music-volume" type="range" min="0" max="100" aria-label="主页音乐音量"></label><p id="home-music-status" role="status"></p><progress id="home-music-progress" max="1" value="0" hidden></progress><button id="home-music-retry" type="button" hidden>重试</button><div id="home-music-tracks" role="radiogroup" aria-label="主页音乐曲目"></div>';
    document.getElementById('app')!.append(this.panel);
    const follow = document.createElement('label');
    follow.className = 'home-music-switch';
    follow.innerHTML =
      '<span>跟随章节目录</span><input id="home-music-follow-chapter" type="checkbox">';
    this.el('home-music-status').before(follow);
    const scope = document.createElement('p');
    scope.id = 'home-music-scope';
    const rule = document.createElement('p');
    rule.id = 'home-music-rule';
    this.el('home-music-tracks').before(scope, rule);
    const readingChanged = (event: Event) => {
      this.reading = (event as CustomEvent<ProgressLedger>).detail;
      if (this.wanted) this.reconcile();
    };
    document.addEventListener('arkreader-reading-progress', readingChanged);
    this.unlisten.push(() =>
      document.removeEventListener('arkreader-reading-progress', readingChanged),
    );
    this.el<HTMLInputElement>('home-music-follow-chapter').onchange = (event) => {
      this.followChapter = (event.target as HTMLInputElement).checked;
      this.save();
      this.reconcile();
    };
    for (const event of [
      'arkreader-directory-music',
      'arkreader-application-page',
      'library-tab-changed',
    ])
      document.addEventListener(event, () => this.reconcile());
    const syncOpen = () => {
      const open =
        this.panel instanceof HTMLDialogElement
          ? this.panel.open
          : this.panel.matches(':popover-open');
      this.panel.dataset.open = String(open);
      this.button.setAttribute('aria-expanded', String(open));
      if (open && !this.catalog) void this.loadCatalog();
      if (open)
        this.panel
          .querySelector<HTMLInputElement>('#home-music-tracks input:checked')
          ?.scrollIntoView({ block: 'nearest' });
    };
    this.popup = new PopupMotion(
      this.panel,
      () => {
        if (this.panel instanceof HTMLDialogElement) this.panel.showModal();
        else this.panel.showPopover();
      },
      () => {
        if (this.panel instanceof HTMLDialogElement) this.panel.close();
        else if (this.panel.matches(':popover-open')) this.panel.hidePopover();
      },
      syncOpen,
    );
    const close = () => {
      void this.popup?.hide();
    };
    this.button.onclick = () => {
      if (this.popup?.visible) close();
      else void this.popup?.show();
    };
    this.el('home-music-close').onclick = close;
    this.panel.addEventListener('arkreader-close', close);
    this.panel.addEventListener('toggle', syncOpen);
    if (this.panel instanceof HTMLDialogElement) {
      const dialog = this.panel;
      dialog.addEventListener('cancel', (event) => {
        event.preventDefault();
        close();
      });
      dialog.addEventListener('close', syncOpen);
      dialog.addEventListener('pointerdown', (event) => {
        const rect = dialog.getBoundingClientRect();
        if (
          event.target === dialog &&
          (event.clientX < rect.left ||
            event.clientX > rect.right ||
            event.clientY < rect.top ||
            event.clientY > rect.bottom)
        )
          close();
      });
    }
    const outside = (event: PointerEvent) => {
      const target = event.target as Element;
      if (
        this.popup?.visible &&
        !this.panel.contains(target) &&
        !this.button.contains(target) &&
        !target.closest?.('.app-scrollbar')
      )
        close();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || !this.popup?.visible) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
      this.button.focus({ preventScroll: true });
    };
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('keydown', escape, true);
    this.unlisten.push(
      () => document.removeEventListener('pointerdown', outside, true),
      () => document.removeEventListener('keydown', escape, true),
    );
    this.el<HTMLInputElement>('home-music-enabled').onchange = (event) => {
      this.enabled = (event.target as HTMLInputElement).checked;
      this.save();
      if (this.enabled && !this.catalog) void this.loadCatalog();
      else this.reconcile();
    };
    this.el<HTMLInputElement>('home-music-volume').oninput = (event) => {
      audioLevels.set('theme', Number((event.target as HTMLInputElement).value));
    };
    this.unlisten.push(
      audioLevels.subscribe((channel, value) => {
        if (channel !== 'theme' || this.disposed) return;
        this.volume = value / 100;
        this.current?.audio.setVolume(this.wanted ? this.volume : 0);
        this.retiring?.audio.setVolume(this.wanted ? this.volume : 0);
        this.render();
      }),
    );
    this.el('home-music-retry').onclick = () => {
      this.failedTarget = undefined;
      if (this.chaptersError && this.followChapter && directoryChapter()) {
        this.chaptersError = false;
        void this.loadChapters();
      } else if (this.catalog?.tracks.length) this.reconcile();
      else void this.loadCatalog();
    };
    document.addEventListener('arkreader-playback-state', (event) => {
      this.storyActive = (event as CustomEvent).detail.playing;
      if (this.storyActive && this.panel.dataset.open === 'true') close();
      this.reconcile();
    });
    document.addEventListener('visibilitychange', () => this.reconcile());
    if (isWeb) {
      const unlock = () => {
        if (!this.wanted) return;
        for (const audio of [this.current?.audio, this.pending?.audio])
          if (audio?.context.state === 'suspended')
            void audio
              .unlock()
              .then(() => this.render())
              .catch(console.warn);
      };
      document.addEventListener('pointerdown', unlock, { passive: true });
      document.addEventListener('keydown', unlock);
      this.unlisten.push(
        () => document.removeEventListener('pointerdown', unlock),
        () => document.removeEventListener('keydown', unlock),
      );
    }
    window.addEventListener('arkreader-native-background', () => {
      this.backgrounded = true;
      this.reconcile();
    });
    window.addEventListener('arkreader-native-foreground', () => {
      this.backgrounded = false;
      this.reconcile();
    });
    document.addEventListener('arkreader-before-close', () => this.dispose());
    window.addEventListener('pagehide', () => this.dispose());
    document.addEventListener('arkreader-resource-idle', () => {
      if (this.enabled && !this.catalog?.tracks.length && !this.disposed) void this.loadCatalog();
    });
    if (isDesktop) {
      const appWindow = getCurrentWindow();
      const syncWindow = async () => {
        const revision = ++this.windowRevision;
        try {
          const minimized = await appWindow.isMinimized();
          if (this.disposed || revision !== this.windowRevision) return;
          if (this.minimized !== minimized) {
            this.minimized = minimized;
            this.reconcile();
          }
        } catch (error) {
          console.warn('Home music window state:', error);
        }
      };
      for (const listener of [
        appWindow.onResized(() => void syncWindow()),
        appWindow.onFocusChanged(() => void syncWindow()),
      ])
        void listener
          .then((stop) => {
            if (this.disposed) stop();
            else this.unlisten.push(stop);
          })
          .catch((error) => console.warn(error));
      void syncWindow();
    }
    if (prepared?.catalog) this.catalog = prepared.catalog;
    if (prepared?.audio && prepared.pack && this.enabled) {
      prepared.audio.music(prepared.pack.intro, prepared.pack.loop, prepared.pack.volume, 0.025, 0);
      this.current = { id: prepared.pack.id, audio: prepared.audio, pack: prepared.pack };
    } else if (prepared?.audio) {
      void prepared.audio.close();
      releasePreparedResources(prepared.pack);
    }
    if (this.catalog) {
      this.renderTracks();
      this.reconcile();
    } else if (this.enabled) {
      this.render();
      void this.loadCatalog();
    } else {
      this.state = 'off';
      this.render();
    }
  }
  private el<T extends HTMLElement = HTMLElement>(id: string) {
    return this.panel.querySelector<T>('#' + id)!;
  }
  private get wanted() {
    return (
      !this.disposed &&
      this.enabled &&
      !this.storyActive &&
      !this.minimized &&
      !this.backgrounded &&
      !document.hidden
    );
  }
  private save() {
    saveMusicSettings({
      enabled: this.enabled,
      followChapter: this.followChapter,
      volume: this.volume,
      track: this.selected,
      chapters: this.chapterSettings,
    });
  }
  private get chapter() {
    const id = this.followChapter ? directoryChapter() : undefined;
    return id ? this.chapters?.find((t) => t.id === id) : undefined;
  }
  private get target() {
    const chapter = this.chapter;
    const option = this.option;
    return chapter && option && option.state !== 'unconfigured'
      ? `chapter:${JSON.stringify([chapter.id, option.id])}`
      : this.selected;
  }
  private get option() {
    const chapter = this.chapter;
    return (
      chapter &&
      (this.selectionChapter === chapter.id
        ? this.selection?.option
        : chapter.options.find((v) => v.id === 'default'))
    );
  }
  private updateChapterSelection() {
    const chapter = this.chapter;
    if (!chapter) {
      this.selection = undefined;
      this.selectionChapter = undefined;
      this.automaticMemory = undefined;
      return;
    }
    if (this.selectionChapter !== chapter.id)
      this.automaticMemory = this.chapterSettings.automatic[chapter.id]
        ? { seen: this.chapterSettings.automatic[chapter.id].seen }
        : undefined;
    const manual = this.chapterSettings.choices[chapter.id];
    this.selection = chooseChapterMusic(
      chapter,
      manual,
      this.reading,
      Date.now(),
      this.automaticMemory,
    );
    this.selectionChapter = chapter.id;
    if (this.selection.memory) {
      this.automaticMemory = this.selection.memory;
      if (
        JSON.stringify(this.chapterSettings.automatic[chapter.id]) !==
        JSON.stringify(this.automaticMemory)
      ) {
        this.chapterSettings.automatic[chapter.id] = this.automaticMemory;
        this.save();
      }
    }
    const delay = !manual ? chapterClockDelay(chapter.automatic, Date.now()) : undefined;
    if (delay !== undefined) this.clockTimer = setTimeout(() => this.reconcile(), delay);
  }
  private async loadChapters() {
    if (this.chaptersPending || this.chaptersError) return;
    this.chaptersPending = (async () => {
      try {
        const data = await resourceRequest<{ tracks: ChapterTrack[] }>('/api/chapter-music');
        if (!this.disposed) this.chapters = data.tracks;
      } catch (error) {
        this.chaptersError = true;
        console.warn('Chapter music:', error);
      }
    })();
    await this.chaptersPending;
    this.chaptersPending = undefined;
    this.reconcile();
  }
  private async loadCatalog() {
    if (this.catalogPending) return this.catalogPending;
    this.catalogPending = (async () => {
      this.state = 'loading';
      this.detail = '读取曲目…';
      this.render();
      try {
        this.catalog = await resourceRequest<MusicCatalog>('/api/home-music');
        if (this.disposed) return;
        if (!this.catalog.tracks.some((t) => t.id === this.selected)) {
          this.selected = this.catalog.default ?? '';
          this.save();
        }
        this.renderTracks();
        this.reconcile();
      } catch (error) {
        if (!this.disposed) {
          this.state = 'error';
          this.detail = '主页音乐暂时不可用，请重试。';
          console.warn('Home music catalog:', error);
          this.render();
        }
      }
    })();
    try {
      await this.catalogPending;
    } finally {
      this.catalogPending = undefined;
    }
  }
  private cancel() {
    const pending = this.pending;
    this.pending = undefined;
    pending?.abort.abort();
    void pending?.audio?.close().catch(() => {});
  }
  private finishRetiring() {
    if (!this.retiring) return;
    clearTimeout(this.retiring.timer);
    releasePreparedResources(this.retiring.pack);
    void this.retiring.audio.close().catch(() => {});
    this.retiring = undefined;
  }
  private release(fade = 0, delay = 0) {
    this.finishRetiring();
    const previous = this.current;
    this.current = undefined;
    if ((fade > 0 || delay > 0) && previous && previous.audio.context.state === 'running') {
      previous.audio.stopMusic(fade, delay);
      const timer = setTimeout(
        () => {
          if (this.retiring?.audio === previous.audio) this.finishRetiring();
        },
        (delay + fade) * 1000 + 50,
      );
      this.retiring = { ...previous, timer };
      return;
    }
    releasePreparedResources(previous?.pack);
    void previous?.audio.close().catch(() => {});
  }
  private reconcile() {
    if (this.disposed) return;
    clearTimeout(this.clockTimer);
    if (!this.wanted) {
      this.cancel();
      this.finishRetiring();
      if (!this.enabled) this.release();
      else this.updateAudioState();
      this.state = this.enabled ? 'paused' : 'off';
      this.render();
      return;
    }
    this.updateChapterSelection();
    if (this.failedTarget !== this.target) this.failedTarget = undefined;
    if (this.followChapter && directoryChapter() && !this.chapters) {
      this.cancel();
      this.updateAudioState();
      this.state = this.chaptersError ? 'error' : 'loading';
      this.detail = this.chaptersError ? '章节音乐配置暂时不可用，请重试。' : '读取章节音乐配置…';
      this.render();
      void this.loadChapters();
      return;
    }
    if (this.option?.state === 'unavailable' || this.option?.state === 'silent') {
      this.cancel();
      if (this.option.state === 'silent') {
        if (this.current) this.release(this.current.pack.crossfade ?? 0.25);
      } else this.updateAudioState();
      this.state = 'unavailable';
      this.detail = this.option.reason;
      this.render();
      return;
    }
    if (!this.catalog?.tracks.length) {
      this.state = 'empty';
      this.detail = this.catalog ? '暂无可用曲目' : '读取曲目…';
      this.render();
      return;
    }
    if (this.current?.id === this.target) {
      this.cancel();
      this.failedTarget = undefined;
      this.state = 'playing';
      this.updateAudioState();
      this.render();
      return;
    }
    this.updateAudioState();
    if (this.failedTarget === this.target) {
      this.state = 'error';
      this.render();
      return;
    }
    if (this.pending?.id === this.target) return;
    this.cancel();
    this.failedTarget = undefined;
    const chapter = this.option && this.option.state !== 'unconfigured' ? this.chapter : undefined;
    const pending: Pending = {
      id: this.target,
      abort: new AbortController(),
      chapter: chapter?.id,
      option: chapter ? this.option?.id : undefined,
      name: chapter ? `${chapter.name} · ${this.option?.name}` : undefined,
    };
    this.pending = pending;
    this.state = 'loading';
    this.detail = '准备音乐…';
    this.render();
    void this.load(pending);
  }
  private async load(pending: Pending) {
    const signal = pending.abort.signal;
    try {
      const chapter = !!pending.chapter;
      const id = pending.chapter ?? pending.id;
      const pack = await prepareMusic(
        id,
        signal,
        (value) => {
          if (this.pending !== pending || signal.aborted) return;
          const t = value.transfers,
            name =
              pending.name ??
              this.catalog?.tracks.find((track) => track.id === id)?.name ??
              '主页音乐';
          this.detail =
            name +
            ' · ' +
            value.message +
            (t?.totalFiles
              ? ` ${t.readyFiles}/${t.totalFiles} · ${transferSpeed(t.bytesPerSecond)}`
              : '');
          const progress = this.el<HTMLProgressElement>('home-music-progress');
          progress.hidden = false;
          progress.value = value.overallProgress ?? 0;
          this.render();
        },
        chapter,
        pending.option,
      );
      signal.throwIfAborted();
      const audio = new StoryAudio();
      pending.audio = audio;
      audio.setVolume(0);
      this.detail = '准备播放…';
      this.render();
      await audio.load(pack, signal);
      signal.throwIfAborted();
      // Do not retire the audible track until the replacement can actually run.
      await abortable(audio.unlock(), signal);
      signal.throwIfAborted();
      if (this.pending !== pending || !this.wanted || this.target !== pending.id)
        throw new DOMException('已取消', 'AbortError');
      const delay = Math.max(0, pack.delay ?? 0.025),
        fade = Math.max(0, pack.crossfade ?? 0.25);
      audio.music(pack.intro, pack.loop, 0, delay, 0);
      audio.musicVolume(pack.volume, fade, delay);
      audio.setVolume(this.volume);
      this.release(fade, delay);
      this.current = { id: pending.id, audio, pack };
      this.pending = undefined;
      this.state = 'playing';
      this.updateAudioState();
      this.render();
      document.dispatchEvent(new Event('arkreader-cache-finished'));
    } catch (error) {
      if (!signal.aborted && this.pending === pending) {
        this.pending = undefined;
        this.state = 'error';
        this.failedTarget = pending.id;
        this.detail = '音乐暂时未能播放，请重试。';
        console.warn('Home music:', error);
        this.render();
      }
    } finally {
      if (this.pending === pending) this.pending = undefined;
      if (!pending.audio || this.current?.audio !== pending.audio) pending.abort.abort();
      if (pending.audio && this.current?.audio !== pending.audio)
        await pending.audio.close().catch(() => {});
    }
  }
  private updateAudioState() {
    const audio = this.current?.audio;
    if (!audio) return;
    if (!this.wanted) audio.setVolume(0);
    this.audioState = this.audioState
      .then(async () => {
        if (this.current?.audio !== audio || this.disposed) return;
        const active = this.wanted;
        audio.setVolume(active ? this.volume : 0);
        await (active ? audio.context.resume() : audio.context.suspend());
        this.render();
      })
      .catch((error) => {
        if (this.current?.audio === audio && !this.disposed) {
          this.state = 'error';
          this.detail = '音乐未能播放，请关闭后重新开启。';
          console.warn(error);
          this.render();
        }
      });
  }
  private render() {
    this.renderTracks();
    this.button.dataset.state = this.state;
    this.button.hidden = this.storyActive;
    this.el<HTMLInputElement>('home-music-enabled').checked = this.enabled;
    this.el<HTMLInputElement>('home-music-follow-chapter').checked = this.followChapter;
    syncApplicationControl(this.el('home-music-follow-chapter'));
    this.el<HTMLInputElement>('home-music-volume').value = String(Math.round(this.volume * 100));
    syncApplicationControl(this.el('home-music-volume'));
    syncApplicationControl(this.el('home-music-enabled'));
    this.el('home-music-volume-value').textContent = Math.round(this.volume * 100) + '%';
    const name =
      this.chapter && this.option?.state !== 'unconfigured'
        ? this.chapter.name
        : this.catalog?.tracks.find((t) => t.id === this.selected)?.name;
    const contextual = this.chapter && this.option?.state !== 'unconfigured';
    this.el('home-music-title').textContent = contextual ? '章节音乐' : '主页音乐';
    this.button.querySelector('span')!.textContent = contextual ? '章节音乐' : '主页音乐';
    this.button.setAttribute('aria-label', contextual ? '章节音乐' : '主页音乐');
    this.el('home-music-status').textContent =
      isWeb &&
      this.wanted &&
      (this.current?.audio ?? this.pending?.audio)?.context.state === 'suspended'
        ? '点击页面启用音乐'
        : this.state === 'playing'
          ? `正在播放 · ${this.current?.pack.name ?? name}`
          : this.state === 'off'
            ? '音乐已关闭'
            : this.state === 'paused'
              ? '音乐已暂停'
              : this.detail + (this.current ? ` · 继续播放 ${this.current.pack.name}` : '');
    this.el('home-music-progress').hidden = this.state !== 'loading' || !this.pending;
    this.el('home-music-retry').hidden = this.state !== 'error';
    this.button.title = name ? `${contextual ? '章节音乐' : '主页音乐'} · ${name}` : '主页音乐';
  }
  private renderTracks() {
    const chapter = this.chapter;
    const contextual = chapter && chapter.options.some((v) => v.state !== 'unconfigured');
    const list = this.el('home-music-tracks');
    const identity = contextual
      ? JSON.stringify([
          chapter.id,
          chapter.options.map((v) => [v.id, v.name, v.state]),
          chapter.automatic.kind,
        ])
      : JSON.stringify(this.catalog?.tracks.map((t) => t.id));
    this.el('home-music-scope').textContent = contextual ? chapter.name : '主页曲目';
    this.el('home-music-rule').textContent = contextual
      ? ((this.selectionChapter === chapter.id ? this.selection?.note : undefined) ??
        chapter.automatic.description)
      : '用于主页和没有独立音乐配置的目录';
    list.setAttribute('aria-label', contextual ? '本章曲目' : '主页音乐曲目');
    if (identity !== this.tracksIdentity) {
      this.tracksIdentity = identity;
      list.replaceChildren();
      const entries = contextual
        ? [
            ...(chapter.options.length > 1
              ? [
                  {
                    id: 'auto',
                    name: '自动（原版规则）',
                    caption: chapter.automatic.description,
                    disabled: false,
                  },
                ]
              : []),
            ...chapter.options.map((v) => ({
              id: v.id,
              name: v.name,
              caption: !chapterOptionAvailable(v)
                ? v.reason
                : v.state === 'historical'
                  ? '历史资源'
                  : '',
              disabled: !chapterOptionAvailable(v),
            })),
          ]
        : (this.catalog?.tracks ?? []).map((t) => ({
            id: t.id,
            name: t.name,
            caption: t.backgrounds.join(' / '),
            disabled: false,
          }));
      for (const entry of entries) {
        const label = document.createElement('label');
        label.className = 'home-music-track';
        const radio = document.createElement('input');
        radio.type = 'radio';
        radio.name = contextual ? 'chapter-music-track' : 'home-music-track';
        radio.value = entry.id;
        radio.disabled = entry.disabled;
        radio.setAttribute('aria-label', entry.name);
        const text = document.createElement('span'),
          title = document.createElement('strong'),
          caption = document.createElement('small');
        title.textContent = entry.name;
        caption.textContent = entry.caption;
        text.append(title, caption);
        radio.onchange = () => {
          if (!radio.checked) return;
          if (contextual) {
            if (entry.id === 'auto') delete this.chapterSettings.choices[chapter.id];
            else this.chapterSettings.choices[chapter.id] = entry.id;
          } else this.selected = entry.id;
          this.save();
          this.cancel();
          this.failedTarget = undefined;
          clearTimeout(this.selectionTimer);
          this.reconcile();
        };
        label.append(radio, text);
        list.append(label);
      }
      if (!entries.length) {
        const empty = document.createElement('p');
        empty.textContent = '暂无可用曲目';
        list.append(empty);
      }
    }
    const choice = contextual
      ? (this.chapterSettings.choices[chapter.id] ??
        (chapter.options.length > 1 ? 'auto' : 'default'))
      : this.selected;
    for (const radio of list.querySelectorAll<HTMLInputElement>('input[type=radio]'))
      radio.checked = radio.value === choice;
  }
  dispose() {
    this.disposed = true;
    void this.popup?.hide(true);
    clearTimeout(this.selectionTimer);
    clearTimeout(this.clockTimer);
    for (const stop of this.unlisten) stop();
    this.unlisten = [];
    this.cancel();
    this.release();
  }
}
