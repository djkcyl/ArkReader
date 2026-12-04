import type { CatalogData } from '../player/catalog-view';
import { directoryMusic } from './directory-music';
import {
  resourceRequest,
  prepareRemoteOperation,
  releasePreparedResources,
  type OperationStatus,
  type TransferSummary,
} from './resource-api';
import { chapterProgress, type ProgressLedger } from './reading-state';
import {
  NativeCatalogPainter,
  nativeArt,
  nativeImage,
  nativeRect,
  positionNative,
  placeAuthored,
  type NativeArt,
  type NativeCatalogLayout,
  type NativeRect,
} from './native-catalog-art';
import './native-catalog.css';
import { NativeCatalogFlow } from './native-catalog-flow';
import { NativeCatalogParticles } from './native-catalog-particles';
import { NativeCatalogBackdrop } from './native-catalog-backdrop';
import { catalogImageZoom, catalogScroll, type CatalogImagePose } from './native-catalog-gestures';
import { NativeCatalogMotion } from './native-catalog-motion';
import { NativeCatalogFocus } from './native-catalog-focus';
import { renderTransfers, resourceLabel, transferSpeed } from './transfer-labels';
import { renderNativeStoryList, type NativeReview } from './native-story-list';
import { isMobile } from './platform';
import { mobileScreen } from './mobile-screen';
import { CatalogVirtualItems } from './catalog-virtual-items';
import { resumeWarmView, retainWarmView } from './warm-view';
import {
  supplementalDetails,
  supplementalDescription,
  type ChapterDetail as StorySet,
} from './native-catalog-details';
import {
  releaseCatalogImages,
  clearCatalogImages,
  observeCatalogImages,
  cloneCatalogArt,
  catalogImageReady,
  catalogImages,
} from './native-catalog-images';

interface StoryLocation {
  id: string;
  kind: number;
  order: number;
  set?: string;
  splitIcon?: string;
  splitSubtitle?: string;
}
interface StoryLine {
  id: string;
  kind: number;
  order: number;
  name: string;
  icon: string;
  abbr?: string;
  background: string;
  video: boolean;
  locations: StoryLocation[];
}
interface GalleryDisplay {
  id: string;
  name: string;
  description: string;
  pictures: { id: string }[];
  story?: string;
}
interface ImageFile {
  url: string;
  width: number;
  height: number;
}
interface NativeData {
  lines: StoryLine[];
  sets: Record<string, StorySet>;
  collaborations: { name: string; groups: string[] }[];
  galleries: Record<string, GalleryDisplay[]>;
  reviews: Record<string, NativeReview>;
}
interface Prepared {
  images: Record<string, NativeArt>;
  videos: Record<string, { url: string }>;
  pictures: Record<string, ImageFile>;
  summaries: Record<string, string>;
  layout?: NativeCatalogLayout;
}
type Screen = 'lines' | 'overall' | 'detail' | 'collaborations' | 'gallery' | 'inspect' | 'stories';
interface State {
  screen: Screen;
  line: string;
  set?: string;
  focus?: string;
  horizontal: number;
  vertical: number;
  progress: boolean;
  sort?: 'year' | 'line';
  display?: string;
  picture?: number;
  expanded?: boolean;
  group?: string;
  storyScroll?: number;
  story?: string;
}
const MAP = 'panel_zone_group_mixstory',
  DETAIL = 'stage_mix_story_brief_state';
const element = <K extends keyof HTMLElementTagNameMap>(
  tag: K,
  cls: string,
  text?: string,
): HTMLElementTagNameMap[K] => {
  const node = document.createElement(tag);
  node.className = cls;
  if (text) node.textContent = text;
  return node;
};

export class NativeCatalogView {
  readonly root = element('section', 'native-catalog-host');
  private stage = element('div', 'native-catalog-stage');
  private page = element('div', 'native-catalog-page');
  private displayedPage = this.page;
  private background = element('div', 'native-catalog-background');
  private displayedBackground = this.background;
  private canvas = element('div', 'native-catalog-canvas');
  private toolbar = element('div', 'native-catalog-toolbar');
  private displayedCanvas = this.canvas;
  private displayedToolbar = this.toolbar;
  private status = element('div', 'native-catalog-status');
  private data?: NativeData;
  private generatedDetails: Record<string, StorySet> = {};
  private unavailableDetailCovers = new Set<string>();
  private painter?: NativeCatalogPainter;
  private preloaded = false;
  private fullPreloaded = false;
  private preparedViews = new Set<string>();
  private warmController?: AbortController;
  private warming?: Promise<void>;
  private warmTimer?: ReturnType<typeof setTimeout>;
  private videoController?: AbortController;
  private images: Record<string, NativeArt> = {};
  private paintRevision = 0;
  private videos: Record<string, { url: string }> = {};
  private pictures: Record<string, ImageFile> = {};
  private galleryPreviews: Record<string, ImageFile> = {};
  private galleryPreviewSizes: Record<string, number> = {};
  private galleryWanted = new Set<string>();
  private galleryResources: { result: Prepared; preview: boolean }[] = [];
  private galleryWarmController?: AbortController;
  private summaries: Record<string, string> = {};
  private galleryDirty = false;
  private backdropRevision = 0;
  private backgroundKey?: string;
  private backdropFrame = 0;
  private backdropTransitioning = false;
  private backdropReady: Promise<void> = Promise.resolve();
  private backdropStart?: () => void;
  private pendingPoster?: HTMLElement;
  private switchedAway = false;
  private virtualPages = new Map<HTMLElement, CatalogVirtualItems>();
  private navigationBusy = false;
  private painting = false;
  private resizePending = false;
  private rotated = false;
  private catalog: CatalogData = { stories: [] };
  private reading: ProgressLedger = {};
  private progressDirty = false;
  private state: State = {
    screen: 'lines',
    line: 'mainLine',
    horizontal: 0,
    vertical: 0,
    progress: false,
  };
  private trail: State[] = [];
  private controller?: AbortController;
  private resourceLifetime = new AbortController();
  private pending: Promise<void> = Promise.resolve();
  private generation = 0;
  private width = 1280;
  private height = 720;
  private scale = 1;
  private enabled = false;
  private resize: ResizeObserver;
  private scroll?: HTMLElement;
  private effects?: NativeCatalogFlow;
  private particles?: NativeCatalogParticles;
  private galleryParticles?: NativeCatalogParticles;
  private detailEffects?: NativeCatalogParticles;
  private detailBackdrop?: NativeCatalogBackdrop;
  private footerPosition?: { owner: string; value: number };
  private footerFrame = 0;
  private storylineFrame = 0;
  private lineTransition = 0;
  private retiringLinePanel?: HTMLElement;
  private linePanel?: HTMLElement;
  private linePanelSize?: { width: number; height: number; expanded: boolean };
  private lineScroll?: ReturnType<typeof catalogScroll>;
  private motion?: NativeCatalogMotion;
  private lineFocus?: NativeCatalogFocus;
  private lastRendered?: State;
  private displayedDepth = 0;
  private opening = false;
  private retiringPages = new Set<HTMLElement>();
  private returning = false;
  private inspectorAnimating = false;
  private inspectForward = true;
  private overallSort?: { from: number; to: number; began: number };
  private entering = false;
  private chapterSwitch = false;
  private lineSwitch = false;
  private afterPaint: (() => void)[] = [];
  private loadingLabel?: HTMLElement;
  private loadingDetail?: HTMLElement;
  private loadingResource?: HTMLElement;
  private loadingSummary?: HTMLElement;
  private loadingTransfers?: HTMLElement;
  private preparationTransfers?: TransferSummary;
  private loadingMeter?: HTMLProgressElement;
  private imageControl?: { id: string; snapshot: () => CatalogImagePose };
  private savedImagePose?: { id: string; pose: CatalogImagePose };
  private inspectControlsHidden = false;
  private inspectSwitch = false;
  private galleryFocus?: string;
  private showInspectorControls?: () => void;
  constructor(
    private host: HTMLElement,
    private openGroup: (id: string, story?: string) => void,
    private modeChanged: (active: boolean) => void,
  ) {
    this.root.hidden = true;
    this.root.setAttribute('aria-label', '原版剧情目录');
    this.page.append(this.background, this.canvas, this.toolbar);
    this.stage.append(this.page, this.status);
    this.root.append(this.stage);
    host.append(this.root);
    observeCatalogImages(this.root);
    document.addEventListener('arkreader-application-page', (event) => {
      const page = (event as CustomEvent).detail.page;
      if (page !== 'library' && !this.root.hidden) {
        this.switchedAway = true;
        this.hide();
      } else if (page === 'library' && this.switchedAway) {
        this.switchedAway = false;
        void this.show();
      }
    });
    this.root.addEventListener('click', (event) => {
      if (!this.root.hidden && !(event.target as Element).closest('[data-catalog-navigation]'))
        void mobileScreen.request();
    });
    this.resize = new ResizeObserver(() => this.fit());
    this.resize.observe(this.root);
    const visibility = () => {
      const active = !document.hidden && !this.root.hidden && !!this.root.getClientRects().length,
        video = this.background.querySelector('video');
      if (active) {
        if (
          this.galleryDirty &&
          !this.navigationBusy &&
          ['gallery', 'inspect'].includes(this.state.screen)
        )
          void this.navigate();
        if (
          this.progressDirty &&
          !this.navigationBusy &&
          this.state.screen === 'overall' &&
          this.state.progress
        )
          this.render();
        this.effects?.start();
        this.particles?.start(this.width, this.height);
        this.galleryParticles?.start(this.width, this.height);
        this.detailEffects?.start(this.width, this.height);
        this.detailBackdrop?.start();
        if (video) void video.play().catch(() => {});
        else if (!this.navigationBusy && this.state.screen === 'lines' && this.painter && this.data)
          this.mapBackground(this.line());
        this.warmOtherPages();
      } else {
        this.galleryWarmController?.abort();
        clearTimeout(this.warmTimer);
        this.warmController?.abort();
        this.videoController?.abort();
        this.effects?.stop();
        this.particles?.stop();
        this.galleryParticles?.stop();
        this.detailEffects?.stop();
        this.detailBackdrop?.stop();
        video?.pause();
      }
    };
    new IntersectionObserver(visibility).observe(this.root);
    document.addEventListener('visibilitychange', visibility);
    document.addEventListener('arkreader-playback-state', (event) => {
      if ((event as CustomEvent).detail.playing) {
        clearTimeout(this.warmTimer);
        this.warmController?.abort();
        this.videoController?.abort();
      } else this.warmOtherPages();
    });
    try {
      this.enabled = localStorage.getItem('arkreader.catalogMode') === 'native';
      const saved = JSON.parse(localStorage.getItem('arkreader.nativeCatalog') ?? '{}');
      if (typeof saved.line === 'string') this.state.line = saved.line;
      if (typeof saved.focus === 'string') this.state.focus = saved.focus;
    } catch {}
    document.addEventListener(
      'keydown',
      (event) => {
        if (
          this.root.hidden ||
          !this.root.getClientRects().length ||
          event.key !== 'Escape' ||
          document.querySelector(
            'dialog[open],#home-music-panel[data-open="true"],.ark-select-options[data-popup-open="true"]',
          )
        )
          return;
        event.preventDefault();
        event.stopImmediatePropagation();
        this.back();
      },
      true,
    );
  }
  get preferred(): boolean {
    return this.enabled;
  }
  get visible(): boolean {
    return !this.root.hidden;
  }
  handleBack(): boolean {
    if (!this.visible || !this.root.getClientRects().length) return false;
    this.back();
    return true;
  }
  async whenIdle(): Promise<void> {
    await Promise.allSettled([this.pending]);
  }
  setCatalog(data: CatalogData): void {
    if (this.catalog.version && this.catalog.version !== data.version) {
      this.hide(false, false, true);
      this.data = undefined;
      this.preloaded = false;
      this.painter?.dispose();
      this.painter = undefined;
      this.images = {};
      this.pictures = {};
      this.videos = {};
      this.effects?.dispose();
      this.effects = undefined;
      this.state = {
        screen: 'lines',
        line: 'mainLine',
        horizontal: 0,
        vertical: 0,
        progress: false,
      };
      this.trail = [];
      this.lastRendered = undefined;
      this.footerPosition = undefined;
      this.savedImagePose = undefined;
      this.imageControl = undefined;
      delete this.root.dataset.focusSet;
      delete this.root.dataset.lineScroll;
      this.particles?.dispose();
      this.particles = undefined;
      this.galleryParticles?.dispose();
      this.galleryParticles = undefined;
      this.detailEffects?.dispose();
      this.detailEffects = undefined;
      this.detailBackdrop?.dispose();
      this.detailBackdrop = undefined;
    }
    this.catalog = data;
    if (this.data)
      this.generatedDetails = supplementalDetails(data, this.data.sets, this.data.reviews);
  }
  setProgress(reading: ProgressLedger): void {
    this.reading = reading;
    this.progressDirty = true;
    if (
      !this.root.hidden &&
      this.root.getClientRects().length &&
      !this.navigationBusy &&
      this.state.screen === 'overall' &&
      this.state.progress
    )
      this.render();
  }
  async show(group?: string): Promise<void> {
    if (document.body.dataset.desktopPage && document.body.dataset.desktopPage !== 'library') {
      this.switchedAway = true;
      return;
    }
    if (this.root.hidden) this.unavailableDetailCovers.clear();
    resumeWarmView(this);
    const request = ++this.generation;
    this.controller?.abort();
    this.galleryWarmController?.abort();
    this.setBusy(true);
    this.enabled = true;
    this.opening ||= this.root.hidden;
    this.root.hidden = false;
    mobileScreen.enter('catalog');
    this.host.classList.add('native-catalog-open');
    this.host.closest('#library-catalog')?.classList.add('native-catalog-mode');
    this.modeChanged(true);
    this.remember();
    this.fit();
    if (!this.data) {
      this.preparation('正在打开曲谱…', 0);
      try {
        const version = this.catalog.version,
          data = await resourceRequest<NativeData>('/api/native-catalog');
        if (version !== this.catalog.version || request !== this.generation || this.root.hidden)
          return;
        this.data = data;
        this.generatedDetails = supplementalDetails(this.catalog, data.sets, data.reviews);
      } catch (error) {
        if (request === this.generation && !this.root.hidden) this.failure(error);
        return;
      }
    }
    if (!this.data.lines.some((line) => line.id === this.state.line))
      this.state.line = this.data.lines[0]?.id ?? '';
    if (this.state.set && !this.detailSet(this.state.set)) {
      this.state = { ...this.state, screen: 'collaborations', set: undefined, group: undefined };
      this.trail = [];
    }
    if (group) {
      const set = this.detailForGroup(group),
        line = set && this.owner(set.id);
      if (
        set &&
        (line || set.generated) &&
        (this.state.set !== set.id || (set.generated && this.state.screen !== 'detail'))
      ) {
        const root: State = {
          ...this.state,
          screen: line ? 'lines' : 'collaborations',
          line: line?.id ?? this.state.line,
          focus: line ? set.id : this.state.focus,
          set: undefined,
          horizontal: 0,
        };
        this.trail = [root];
        this.state = { ...root, screen: 'detail', set: set.id, group: set.group };
        if (line) this.root.dataset.focusSet = set.id;
      }
    }
    if (
      this.state.screen === 'lines' &&
      this.state.focus &&
      this.owner(this.state.focus)?.id === this.state.line
    )
      this.root.dataset.focusSet = this.state.focus;
    await this.navigate();
  }
  hide(remember = false, forPlayback = false, release = false): void {
    this.galleryWanted.clear();
    this.galleryWarmController?.abort();
    clearTimeout(this.warmTimer);
    this.warmController?.abort();
    this.videoController?.abort();
    if (!forPlayback) directoryMusic('native', undefined, false);
    resumeWarmView(this);
    const keep =
      !release && !forPlayback && this.preloaded && !this.painting && !this.navigationBusy;
    if (!keep) {
      this.resourceLifetime.abort();
      this.resourceLifetime = new AbortController();
    }
    if (!forPlayback) void mobileScreen.leave('catalog');
    if (!this.root.hidden && !this.navigationBusy) this.state = this.snapshot();
    this.resetLines();
    this.generation++;
    this.paintRevision++;
    this.controller?.abort();
    this.backdropRevision++;
    cancelAnimationFrame(this.backdropFrame);
    this.backdropTransitioning = false;
    this.backdropStart = undefined;
    if (this.pendingPoster) releaseCatalogImages(this.pendingPoster);
    this.pendingPoster = undefined;
    this.background.style.opacity = '';
    this.background.style.transform = '';
    this.backgroundKey = undefined;
    this.painting = false;
    this.navigationBusy = false;
    this.resizePending = false;
    this.root.hidden = true;
    this.effects?.stop();
    cancelAnimationFrame(this.footerFrame);
    for (const video of this.stage.querySelectorAll('video')) {
      video.pause();
      video.removeAttribute('src');
      video.load();
      video.remove();
    }
    this.particles?.stop();
    this.galleryParticles?.stop();
    this.detailEffects?.stop();
    this.detailBackdrop?.release();
    this.motion?.clear();
    for (const items of this.virtualPages.values()) items.dispose();
    this.virtualPages.clear();
    for (const page of this.retiringPages) page.remove();
    this.retiringPages.clear();
    if (this.page !== this.displayedPage) this.page.remove();
    this.page = this.displayedPage;
    this.background = this.displayedBackground;
    this.canvas = this.displayedCanvas;
    this.toolbar = this.displayedToolbar;
    if (!keep) {
      this.preloaded = false;
      this.fullPreloaded = false;
      this.preparedViews.clear();
      this.unavailableDetailCovers.clear();
      this.images = {};
      this.pictures = {};
      this.galleryPreviews = {};
      this.galleryPreviewSizes = {};
      this.galleryResources = [];
      this.videos = {};
      this.summaries = {};
      this.painter?.dispose();
      this.painter = undefined;
      this.effects?.dispose();
      this.effects = undefined;
      this.particles?.dispose();
      this.particles = undefined;
      this.galleryParticles?.dispose();
      this.galleryParticles = undefined;
      this.detailEffects?.dispose();
      this.detailEffects = undefined;
      this.detailBackdrop?.dispose();
      this.detailBackdrop = undefined;
    }
    releaseCatalogImages(this.stage);
    if (!keep) clearCatalogImages();
    for (const image of this.stage.querySelectorAll('img')) image.removeAttribute('src');
    this.displayedCanvas.replaceChildren();
    this.displayedBackground.replaceChildren();
    this.displayedToolbar.replaceChildren();
    this.inspectorAnimating = false;
    this.host.classList.remove('native-catalog-open');
    this.host.closest('#library-catalog')?.classList.remove('native-catalog-mode');
    if (remember) {
      this.switchedAway = false;
      this.enabled = false;
      this.remember();
    }
    this.modeChanged(false);
    if (keep)
      retainWarmView(this, () => {
        if (this.root.hidden) this.hide(false, true, true);
      });
  }
  private resetLines(): void {
    this.lineFocus?.clear();
    // The cached row nodes belong to the cleared focus bindings. Recreate them
    // together on re-entry; keep the old canvas only until the new one is ready.
    this.linePanel = undefined;
    this.linePanelSize = undefined;
    this.lineScroll = undefined;
    this.retiringLinePanel = undefined;
    this.lineTransition++;
    cancelAnimationFrame(this.storylineFrame);
  }
  private remember(): void {
    try {
      localStorage.setItem('arkreader.catalogMode', this.enabled ? 'native' : 'standard');
      localStorage.setItem(
        'arkreader.nativeCatalog',
        JSON.stringify({ line: this.state.line, focus: this.state.focus }),
      );
    } catch {}
  }
  private line(): StoryLine {
    return this.data!.lines.find((l) => l.id === this.state.line)!;
  }
  private owner(set: string): StoryLine | undefined {
    return this.data!.lines.find((l) => l.locations.some((n) => n.kind === 0 && n.set === set));
  }
  private detailSet(id: string): StorySet | undefined {
    return this.data?.sets[id] ?? this.generatedDetails[id];
  }
  private detailForGroup(group: string): StorySet | undefined {
    return (
      Object.values(this.data?.sets ?? {}).find((s) => s.group === group) ??
      Object.values(this.generatedDetails).find((s) => s.group === group)
    );
  }
  private openDetail(group: string): void {
    const set = this.detailForGroup(group);
    if (set) this.change('detail', set.id);
    else this.openStories(group);
  }
  private async prepareDetailCovers(signal: AbortSignal): Promise<void> {
    for (const detail of Object.values(this.generatedDetails)) {
      if (this.state.screen !== 'collaborations' && detail.id !== this.state.set) continue;
      const url = detail.generated?.coverUrl,
        key = `reader-cover:${detail.group}`;
      if (!url || this.images[key] || this.unavailableDetailCovers.has(key)) continue;
      signal.throwIfAborted();
      const image = nativeImage(url);
      let abort!: () => void;
      const cancelled = new Promise<never>((_, reject) => {
        abort = () => reject(signal.reason ?? new DOMException('目录已退出', 'AbortError'));
        signal.addEventListener('abort', abort, { once: true });
      });
      try {
        await Promise.race([image.decode(), cancelled]);
        signal.throwIfAborted();
        this.images[key] = this.pictureArt({
          url,
          width: image.naturalWidth,
          height: image.naturalHeight,
        });
      } catch (error) {
        if (signal.aborted) throw error;
        this.unavailableDetailCovers.add(key);
      } finally {
        signal.removeEventListener('abort', abort);
        releaseCatalogImages(image);
      }
    }
  }
  private fit(): void {
    if (this.root.hidden) return;
    const box = this.root.getBoundingClientRect();
    if (!box.width || !box.height) return;
    const previousRotation = this.rotated;
    this.rotated = (isMobile || matchMedia('(pointer: coarse)').matches) && box.height > box.width;
    const width = this.rotated ? box.height : box.width,
      height = this.rotated ? box.width : box.height;
    this.scale = Math.min(width / 1280, height / 720);
    this.root.style.setProperty('--catalog-scale', String(this.scale));
    const next = Math.max(1280, width / this.scale),
      nextHeight = height / this.scale;
    this.stage.style.width = `${next}px`;
    this.stage.style.height = `${nextHeight}px`;
    this.stage.style.transform = this.rotated
      ? `translate(${box.width}px, 0) rotate(90deg) scale(${this.scale})`
      : `scale(${this.scale})`;
    this.root.classList.toggle('native-catalog-rotated', this.rotated);
    if (
      Math.abs(next - this.width) > 1 ||
      Math.abs(nextHeight - this.height) > 1 ||
      previousRotation !== this.rotated
    ) {
      this.width = next;
      this.height = nextHeight;
      if (this.state.screen === 'lines' && this.state.focus)
        this.root.dataset.focusSet = this.state.focus;
      if (this.painting) this.resizePending = true;
      else if (!this.navigationBusy && this.painter && this.data) this.render();
    }
    this.effects?.start();
  }
  private async navigate(): Promise<void> {
    this.galleryWanted.clear();
    this.galleryWarmController?.abort();
    clearTimeout(this.warmTimer);
    this.warmController?.abort();
    this.videoController?.abort();
    this.galleryDirty = false;
    if (this.state.screen !== 'lines' && this.lastRendered?.screen === 'lines') this.resetLines();
    if (this.state.screen === 'lines')
      this.lineFocus?.select(
        this.state.line,
        this.state.expanded !== false && this.lastRendered?.screen === 'lines',
      );
    const generation = ++this.generation,
      version = this.catalog.version;
    this.paintRevision++;
    this.controller?.abort();
    const controller = (this.controller = new AbortController());
    this.setBusy(true);
    this.pending = this.pending
      .catch(() => {})
      .then(async () => {
        await this.warming;
        if (controller.signal.aborted || this.root.hidden) return;
        if (
          this.state.screen === 'lines' &&
          !this.line().locations.some((n) => n.kind === 0 && n.set === this.state.focus)
        ) {
          this.state.focus = this.line().locations.find((n) => n.kind === 0)?.set;
          if (this.state.focus) this.root.dataset.focusSet = this.state.focus;
        }
        const view = {
          screen: this.state.screen,
          line: this.state.line,
          set: this.state.set,
          group: this.state.group ?? this.detailSet(this.state.set ?? '')?.group,
        };
        const viewKey = JSON.stringify(view);
        if (!this.fullPreloaded && !this.preparedViews.has(viewKey)) {
          this.preparation('准备当前原版页面…', 0);
          const result = await prepareRemoteOperation<Prepared>(
            '/api/native-catalog/prepare',
            { view },
            controller.signal,
            (progress) =>
              this.preparation(progress.message, (progress.overallProgress ?? 0) * 0.94, progress),
            false,
            this.resourceLifetime.signal,
          );
          if (
            generation !== this.generation ||
            version !== this.catalog.version ||
            this.root.hidden
          ) {
            releasePreparedResources(result);
            return;
          }
          if (!result.layout) throw Error('原版目录界面尚未完整准备');
          this.preparation('加载界面与特效…', 0.94);
          await this.mergePrepared(result, controller.signal);
          controller.signal.throwIfAborted();
          if (generation !== this.generation || version !== this.catalog.version) return;
          this.preloaded = true;
          this.preparedViews.add(viewKey);
        }
        await this.preparePageEffects(this.state.screen, controller.signal);
        await this.prepareDetailCovers(controller.signal);
        const gallery = ['gallery', 'inspect'].includes(this.state.screen)
          ? this.state.set
          : undefined;
        const picture =
          this.state.screen === 'inspect'
            ? this.selectedDisplay().pictures[this.state.picture ?? 0].id
            : undefined;
        if (gallery && picture && !this.pictures[picture])
          await this.prepareGallery(gallery, [picture], false, controller.signal, true);
        if (generation !== this.generation || version !== this.catalog.version || this.root.hidden)
          return;
        this.render();
        this.remember();
      });
    try {
      await this.pending;
    } catch (error) {
      if (!controller.signal.aborted && generation === this.generation && !this.root.hidden)
        this.failure(error);
    }
  }
  private async mergePrepared(result: Prepared, signal: AbortSignal): Promise<void> {
    signal.throwIfAborted();
    Object.assign(this.images, result.images);
    Object.assign(this.pictures, result.pictures);
    Object.assign(this.summaries, result.summaries);
    Object.assign(this.videos, result.videos);
    if (!result.layout) return;
    if (!this.painter) await this.loadLayout(result.layout, signal);
    else {
      for (const field of ['prefabs', 'fonts', 'animations'] as const)
        for (const [name, value] of Object.entries(result.layout[field]))
          if (!(name in this.painter.layout[field]))
            Object.assign(this.painter.layout[field], { [name]: value });
      await this.painter.loadFonts(signal);
    }
    signal.throwIfAborted();
  }
  private warmOtherPages(): void {
    clearTimeout(this.warmTimer);
    if (
      !this.preloaded ||
      this.fullPreloaded ||
      ['gallery', 'inspect'].includes(this.state.screen) ||
      (this.warmController && !this.warmController.signal.aborted) ||
      (this.videoController && !this.videoController.signal.aborted) ||
      this.root.hidden ||
      this.navigationBusy ||
      document.hidden ||
      document.body.matches('.playing,.resource-loading')
    )
      return;
    const generation = this.generation;
    this.warmTimer = setTimeout(() => {
      if (generation !== this.generation || this.root.hidden) return;
      const controller = new AbortController();
      this.warmController = controller;
      this.warming = (async () => {
        let result: Prepared | undefined;
        try {
          result = await prepareRemoteOperation<Prepared>(
            '/api/native-catalog/prepare',
            { background: true },
            controller.signal,
            undefined,
            true,
            this.resourceLifetime.signal,
          );
          controller.signal.throwIfAborted();
          if (generation !== this.generation || this.root.hidden) {
            releasePreparedResources(result);
            return;
          }
          await this.mergePrepared(result, controller.signal);
          for (const screen of ['overall', 'gallery', 'detail'] as const) {
            await new Promise((resolve) => setTimeout(resolve, 16));
            controller.signal.throwIfAborted();
            await this.preparePageEffects(screen, controller.signal);
          }
          this.fullPreloaded = true;
        } catch (error) {
          if (result) releasePreparedResources(result);
          if (!controller.signal.aborted) console.warn('Catalog preload:', error);
        } finally {
          if (this.warmController === controller) this.warmController = undefined;
        }
      })();
    }, 500);
  }
  private async prepareGallery(
    gallery: string,
    pictures: string[],
    preview: boolean,
    signal: AbortSignal,
    report = false,
    background = false,
    previewSize?: number,
    update?: (state: OperationStatus<Prepared>) => void,
  ): Promise<void> {
    const result = await prepareRemoteOperation<Prepared>(
      '/api/native-catalog/prepare',
      { gallery, pictures, preview, background, preview_size: previewSize },
      signal,
      report
        ? (progress) => this.preparation(progress.message, progress.overallProgress ?? 0, progress)
        : update,
      background,
      this.resourceLifetime.signal,
    );
    signal.throwIfAborted();
    const files = preview ? this.galleryPreviews : this.pictures;
    Object.assign(files, result.pictures);
    if (preview)
      for (const id of Object.keys(result.pictures))
        this.galleryPreviewSizes[id] = previewSize ?? 960;
    for (const entry of [...this.galleryResources]) {
      if (
        entry.preview === preview &&
        !Object.entries(entry.result.pictures).some(([id, file]) => files[id] === file)
      ) {
        releasePreparedResources(entry.result);
        this.galleryResources.splice(this.galleryResources.indexOf(entry), 1);
      }
    }
    this.galleryResources.push({ result, preview });
    this.trimGalleryResources(preview, new Set(pictures));
  }
  private trimGalleryResources(preview: boolean, keep: Set<string>): void {
    if (preview) for (const id of this.galleryWanted) keep.add(id);
    const files = preview ? this.galleryPreviews : this.pictures;
    for (const button of this.stage.querySelectorAll<HTMLElement>(
      '[data-picture][data-ready],[data-picture][data-preparing]',
    ))
      keep.add(button.dataset.picture!);
    if (this.state.screen === 'inspect')
      keep.add(this.selectedDisplay().pictures[this.state.picture ?? 0].id);
    for (const entry of [...this.galleryResources]) {
      if (Object.keys(files).length <= (preview ? 24 : 3)) break;
      if (
        entry.preview !== preview ||
        Object.keys(entry.result.pictures).some((id) => keep.has(id))
      )
        continue;
      for (const [id, file] of Object.entries(entry.result.pictures))
        if (files[id] === file) {
          delete files[id];
          if (preview) delete this.galleryPreviewSizes[id];
        }
      releasePreparedResources(entry.result);
      this.galleryResources.splice(this.galleryResources.indexOf(entry), 1);
    }
  }
  private async loadLayout(layout: NativeCatalogLayout, signal: AbortSignal): Promise<void> {
    const painter = new NativeCatalogPainter(layout);
    const flow = new NativeCatalogFlow(
      this.stage,
      () => !document.hidden && !this.root.hidden && !!this.root.getClientRects().length,
    );
    try {
      const loaded = await Promise.allSettled([
        painter.loadFonts(signal),
        flow.load(
          Object.values(layout.prefabs).flatMap((p) =>
            Object.values(p.nodes).flatMap((n) => (n.flow ? [n.flow] : [])),
          ),
          signal,
        ),
      ]);
      const failed = loaded.find((r): r is PromiseRejectedResult => r.status === 'rejected');
      if (failed) throw failed.reason;
      signal.throwIfAborted();
      this.painter?.dispose();
      this.effects?.dispose();
      this.painter = painter;
      this.effects = flow;
      this.motion?.clear();
      this.motion = new NativeCatalogMotion(layout);
      this.lineFocus?.clear();
      this.lineFocus = new NativeCatalogFocus(
        layout.animations[layout.prefabs.storyline_view.nodes[''].animations!.focusAnimation.name]
          .length,
        () =>
          !this.root.hidden &&
          !document.hidden &&
          !!this.root.getClientRects().length &&
          this.state.screen === 'lines',
      );
      flow.attach(this.page, this.canvas, false);
    } catch (error) {
      painter.dispose();
      flow.dispose();
      throw error;
    }
  }
  private async preparePageEffects(screen: string, signal: AbortSignal): Promise<void> {
    signal.throwIfAborted();
    const layout = this.painter!.layout;
    if (!['overall', 'gallery', 'detail'].includes(screen)) return;
    if (
      (screen === 'overall' && this.particles) ||
      (screen === 'gallery' && this.galleryParticles) ||
      (screen === 'detail' && this.detailEffects)
    )
      return;
    const effect = new NativeCatalogParticles(
      () =>
        this.lastRendered?.screen === screen &&
        !document.hidden &&
        !this.root.hidden &&
        !!this.root.getClientRects().length,
      screen === 'detail',
      screen !== 'detail',
    );
    try {
      if (screen === 'overall') {
        await effect.load(
          layout.decorations,
          {
            animation: layout.animations.stage_mix_story_overall_state_bkg_enter,
            roots: [
              'layer_bkg/image_bkg/group_bkg/uiparticle_fx_bkg',
              'layer_bkg/image_bkg/group_bkg/uiparticle_fx_star',
            ],
          },
          signal,
        );
      } else if (screen === 'gallery') {
        await effect.load(layout.galleryDecorations, undefined, signal);
      } else {
        await effect.load(
          layout.detailEffects,
          {
            animation: [
              layout.animations.stage_mix_story_retro_in,
              layout.animations.stage_mix_story_retro_switch,
            ],
            roots: ['layer_bkg/fx_wipe_in', 'layer_bkg/fx_wipe'],
          },
          signal,
        );
      }
      signal.throwIfAborted();
      if (screen === 'overall') this.particles = effect;
      else if (screen === 'gallery') this.galleryParticles = effect;
      else {
        this.detailEffects = effect;
        this.detailBackdrop = new NativeCatalogBackdrop(
          layout.detailBackground,
          () => this.lastRendered?.screen === 'detail' && !document.hidden && !this.root.hidden,
        );
      }
    } catch (error) {
      effect.dispose();
      throw error;
    }
  }
  private failure(error: unknown): void {
    this.status.hidden = false;
    this.status.dataset.mode = 'error';
    const details = document.createElement('details');
    details.append(
      element('summary', '', '查看错误详情'),
      element('p', '', String(error).replace(/^Error: /, '')),
    );
    this.status.replaceChildren(element('span', '', '曲谱暂时无法打开'), details);
    const retry = element('button', '', '重试'),
      back = element('button', '', '返回目录');
    retry.onclick = () => void this.show();
    back.onclick = () => this.hide(true);
    this.status.append(retry, back);
  }
  private setBusy(busy: boolean): void {
    this.navigationBusy = busy;
    for (const canvas of new Set([this.canvas, this.displayedCanvas])) canvas.inert = busy;
    for (const toolbar of new Set([this.toolbar, this.displayedToolbar]))
      for (const button of toolbar.querySelectorAll<HTMLElement>(
        'button:not([data-catalog-navigation])',
      ))
        button.inert = busy;
  }
  private clearBackdrop(): void {
    this.videoController?.abort();
    this.backdropRevision++;
    cancelAnimationFrame(this.backdropFrame);
    this.backdropTransitioning = false;
    this.backdropStart = undefined;
    this.background.style.opacity = '';
    this.background.style.transform = '';
    this.backdropReady = Promise.resolve();
    this.backgroundKey = undefined;
    const video = this.background.querySelector('video');
    if (video) {
      video.pause();
      video.removeAttribute('src');
      video.load();
      video.remove();
    }
  }
  private preparation(message: string, progress: number, state?: OperationStatus): void {
    if (this.status.hidden || this.status.dataset.mode !== 'loading')
      this.preparationTransfers = undefined;
    this.status.toggleAttribute(
      'data-entry',
      !this.painter || !this.displayedCanvas.childElementCount,
    );
    if (this.status.dataset.mode !== 'loading') {
      this.status.dataset.mode = 'loading';
      this.loadingLabel = element('span', 'native-catalog-loading-label');
      this.loadingDetail = element('small', 'native-catalog-loading-detail');
      this.loadingResource = element('div', 'native-catalog-loading-resource');
      this.loadingSummary = element('div', 'native-catalog-loading-summary');
      this.loadingTransfers = element('div', 'native-catalog-loading-transfers');
      this.loadingTransfers.setAttribute('aria-label', '当前资源传输');
      this.loadingMeter = document.createElement('progress');
      this.loadingMeter.max = 1;
      this.loadingMeter.setAttribute('aria-label', '曲谱准备进度');
      const cancel = element('button', '', '返回目录');
      cancel.type = 'button';
      cancel.onclick = () => this.hide(true);
      const footer = element('div', 'native-catalog-loading-footer');
      footer.append(
        this.loadingLabel,
        this.loadingDetail,
        this.loadingResource,
        this.loadingSummary,
        this.loadingTransfers,
        this.loadingMeter,
      );
      this.status.replaceChildren(footer, cancel);
    }
    this.loadingLabel!.textContent = message;
    this.loadingMeter!.value = Math.max(0, Math.min(1, progress));
    if (state?.transfers) this.preparationTransfers = state.transfers;
    const transfers = this.preparationTransfers;
    this.loadingDetail!.textContent = `${Math.floor(this.loadingMeter!.value * 100)}%${state?.transfers?.activeDownloads ? ` · ${transferSpeed(state.transfers.bytesPerSecond)}` : ''}`;
    this.loadingResource!.textContent = resourceLabel(state?.resource ?? '');
    this.loadingResource!.title = state?.resource ?? '';
    this.loadingResource!.hidden = !state?.resource;
    this.loadingSummary!.textContent = [
      transfers?.totalFiles
        ? `资源就绪 ${transfers.readyFiles} / ${transfers.totalFiles} · 已缓存 ${transfers.cachedFiles} 个`
        : '',
      state?.phase === 'convert' && state.total ? `处理 ${state.done} / ${state.total} 项` : '',
      transfers?.downloadedBytes
        ? `累计下载 ${(transfers.downloadedBytes / 1048576).toFixed(1)} MB`
        : '',
      state ? `${state.elapsed.toFixed(1)} 秒` : '',
    ]
      .filter(Boolean)
      .join(' · ');
    renderTransfers(
      this.loadingTransfers!,
      state?.transfers
        ? { ...state.transfers, items: state.transfers.items.slice(0, 4) }
        : undefined,
    );
    this.status.hidden = false;
  }
  private snapshot(): State {
    return {
      ...this.state,
      horizontal:
        this.state.screen === 'lines' || this.state.screen === 'gallery'
          ? (this.scroll?.scrollLeft ?? this.state.horizontal)
          : this.state.horizontal,
      vertical:
        this.state.screen === 'overall'
          ? (this.scroll?.scrollTop ?? this.state.vertical)
          : this.state.vertical,
      storyScroll:
        this.state.screen === 'stories'
          ? ((this.data?.reviews[this.state.group!]?.kind === 2
              ? this.scroll?.scrollLeft
              : this.scroll?.scrollTop) ?? this.state.storyScroll)
          : this.state.storyScroll,
    };
  }
  private change(screen: Screen, set?: string): void {
    this.trail.push(this.snapshot());
    this.state = { ...this.state, screen, set };
    if (screen === 'gallery') this.state.horizontal = 0;
    void this.navigate();
  }
  private openStories(group: string, set?: string): void {
    this.trail.push(this.snapshot());
    this.state = { ...this.state, screen: 'stories', group, set, storyScroll: 0, story: undefined };
    void this.navigate();
  }
  private back(): void {
    if (!this.navigationBusy && this.displayedPage.inert) return;
    if (!this.navigationBusy && this.state.screen === 'inspect' && this.inspectControlsHidden) {
      this.showInspectorControls?.();
      return;
    }
    const previous = this.trail.pop();
    if (previous) {
      if (this.state.screen === 'inspect' && previous.screen === 'gallery') {
        previous.set = this.state.set;
        this.galleryFocus = this.state.display;
      }
      this.state = previous;
      void this.navigate();
    } else this.hide(true);
  }
  private art(key: string | undefined, box: NativeRect): HTMLElement {
    if (!key || !this.images[key]) throw Error('原版目录图片尚未就绪');
    return nativeArt(this.images[key], box);
  }
  private backgroundRect(key: string): NativeRect {
    const { width, height } = this.images[key].sprite.rect;
    const scale = Math.max(this.width / width, this.height / height);
    return [
      (this.width - width * scale) / 2,
      (this.height - height * scale) / 2,
      width * scale,
      height * scale,
    ];
  }
  private button(label: string, box: NativeRect, action: () => void): HTMLButtonElement {
    const button = element('button', 'native-catalog-hit');
    button.type = 'button';
    button.setAttribute('aria-label', label);
    positionNative(button, box);
    button.onclick = () => {
      if (!this.displayedCanvas.contains(button) && !this.displayedToolbar.contains(button)) return;
      if (!this.navigationBusy || button.dataset.catalogNavigation) action();
    };
    return button;
  }
  private current(node: HTMLElement): boolean {
    return !this.root.hidden && this.displayedCanvas.contains(node);
  }
  private authoredButton(
    prefabName: string,
    path: string,
    textPath: string,
    text: string,
    action: () => void,
  ): HTMLElement {
    const prefab = this.painter!.prefab(prefabName),
      size: [number, number] = [this.width, this.height];
    const group = element('span', 'native-catalog-layer');
    group.append(this.painter!.graphics(prefabName, path, size));
    if (textPath) group.append(this.painter!.text(prefabName, textPath, text, size));
    group.append(this.button(text, nativeRect(prefab, path, size), action));
    return group;
  }
  private render(): void {
    if (!this.painter || !this.data || this.root.hidden) return;
    let failed = false;
    this.painting = true;
    this.resizePending = false;
    this.setBusy(true);
    const keepBackdrop =
      !this.opening && this.state.screen === 'lines' && this.lastRendered?.screen === 'lines';
    if (this.page !== this.displayedPage) {
      this.removePage(this.page);
    }
    this.motion?.clear(this.displayedCanvas);
    this.page = element('div', 'native-catalog-page');
    this.page.style.visibility = 'hidden';
    this.background = keepBackdrop
      ? this.displayedBackground
      : element('div', 'native-catalog-background');
    this.canvas = element('div', 'native-catalog-canvas');
    this.toolbar = element('div', 'native-catalog-toolbar');
    this.canvas.style.visibility = this.toolbar.style.visibility = 'hidden';
    this.canvas.inert = true;
    if (!keepBackdrop) this.page.append(this.background);
    this.page.append(this.canvas, this.toolbar);
    this.stage.insertBefore(this.page, this.status);
    try {
      this.progressDirty = false;
      this.savedImagePose =
        this.state.screen === 'inspect' &&
        this.lastRendered?.screen === 'inspect' &&
        this.imageControl
          ? { id: this.imageControl.id, pose: this.imageControl.snapshot() }
          : undefined;
      this.returning = this.trail.length < this.displayedDepth;
      this.entering = this.opening || this.lastRendered?.screen !== this.state.screen;
      this.inspectSwitch =
        this.state.screen === 'inspect' &&
        !this.entering &&
        this.lastRendered?.display !== this.state.display;
      this.chapterSwitch =
        this.state.screen === 'detail' && this.lastRendered?.set !== this.state.set;
      this.lineSwitch =
        (this.entering && !this.returning) ||
        (this.lastRendered?.screen === 'lines' && this.lastRendered.line !== this.state.line);
      this.afterPaint = [];
      cancelAnimationFrame(this.footerFrame);
      this.canvas.replaceChildren();
      this.toolbar.replaceChildren();
      this.scroll = undefined;
      const size: [number, number] = [this.width, this.height];
      const navigation = this.painter.layout.navigation;
      const galleryPage = this.state.screen === 'gallery' || this.state.screen === 'inspect';
      if (galleryPage) {
        const page = 'cg_gallery_page',
          path = this.painter.prefab(page).nodes[''].bindings!.backButtonRect;
        const back = this.authoredButton(page, path, '', '返回', () => this.back());
        back.classList.add('native-catalog-navigation');
        this.toolbar.append(back);
        this.toolbar.querySelector('button')!.dataset.catalogNavigation = 'back';
      }
      for (const [key, label, action] of [
        ['btn_topmenu_back', '返回', () => this.back()],
        ['btn_topmenu_home', '返回剧情目录', () => this.hide(true)],
      ] as const) {
        if (galleryPage) continue;
        const art = navigation[key];
        if (!art) continue;
        const [x, y, width, height] = art.rect;
        const button = this.button(label, art.hitbox, action);
        button.classList.add('native-catalog-navigation');
        button.dataset.catalogNavigation = key === 'btn_topmenu_back' ? 'back' : 'home';
        button.append(nativeArt(art, [x - art.hitbox[0], y - art.hitbox[1], width, height]));
        this.toolbar.append(button);
      }
      if (!keepBackdrop) {
        this.clearBackdrop();
        this.background.replaceChildren();
      }
      if (this.state.screen === 'detail') {
        this.detail();
        return;
      }
      if (this.state.screen === 'stories') {
        this.stories();
        return;
      }
      if (this.state.screen === 'gallery') {
        this.gallery();
        return;
      }
      if (this.state.screen === 'inspect') {
        this.inspect();
        return;
      }
      if (this.state.screen === 'overall') {
        this.overall();
        return;
      }
      if (this.state.screen === 'collaborations') {
        this.collaborations();
        return;
      }
      const line = this.line();
      this.mapBackground(line, true);
      this.canvas.append(
        this.painter.graphics(
          MAP,
          `view_backgound/bkg_fx_${line.kind === 0 ? 'link' : 'break'}`,
          size,
        ),
      );
      this.mapLocations(line);
      this.linesNavigation();
      this.toolbar.append(
        this.authoredButton(
          MAP,
          'button_open_overall/variant_unlock',
          'button_open_overall/label_open_overall',
          '乐章收录',
          () => this.change('overall'),
        ),
      );
      const covered = new Set(this.data!.collaborations.flatMap((c) => c.groups));
      const hasOther = Object.values(this.generatedDetails).some((s) => !covered.has(s.group));
      const collab = element(
        'button',
        'native-catalog-collab-entry',
        hasOther ? '联动与其他章节' : '联动故事',
      );
      collab.type = 'button';
      collab.onclick = () => this.change('collaborations');
      this.toolbar.append(collab);
    } catch (error) {
      failed = true;
      this.painting = false;
      this.failure(error);
    } finally {
      if (!failed) this.finishPainting();
    }
  }
  private finishPainting(): void {
    const revision = ++this.paintRevision;
    const generation = this.generation,
      page = this.page,
      canvas = this.canvas,
      toolbar = this.toolbar,
      background = this.background,
      state = { ...this.state },
      previousState = this.lastRendered,
      previousPage = this.displayedPage,
      previousCanvas = this.displayedCanvas,
      depth = this.trail.length,
      returning = this.returning,
      opening = this.opening,
      ready = this.afterPaint.splice(0),
      inspectSwitch = this.inspectSwitch;
    this.canvas.style.visibility = 'hidden';
    this.toolbar.style.visibility = 'hidden';
    if (
      !this.displayedCanvas.childElementCount &&
      catalogImages(this.stage).some((img) => !img.complete)
    ) {
      this.preparation('正在显示画面…', 0.98);
    }
    void Promise.all([
      ...[
        ...catalogImages(page),
        ...(background.parentElement === page ? [] : catalogImages(background)),
      ].map((img) => img.decode()),
      this.backdropReady,
    ])
      .then(async () => {
        if (revision !== this.paintRevision || generation !== this.generation || this.root.hidden)
          return;
        if (this.resizePending) {
          this.render();
          return;
        }
        const sortChanged =
          previousState?.screen === 'overall' &&
          state.screen === 'overall' &&
          (previousState.sort !== state.sort || previousState.progress !== state.progress);
        const fadeHalf = Number(
          this.painter!.prefab('stage_mix_story_overall_state').settings.switchHalfDuration,
        );
        if (sortChanged) {
          const old = previousCanvas.querySelector<HTMLElement>(
            '.native-catalog-overall-content-layer',
          );
          if (old) {
            const alpha = Number(getComputedStyle(old).opacity);
            await this.motion!.tween(old, fadeHalf * alpha, (t) => {
              old.style.opacity = String(alpha * (1 - t) ** 2);
            });
          }
          if (revision !== this.paintRevision || generation !== this.generation || this.root.hidden)
            return;
        }
        const cgTransitions: Promise<boolean>[] = [];
        if (inspectSwitch) {
          const previous = previousCanvas.querySelector<HTMLElement>('.native-catalog-cg-image');
          if (previous) {
            previous.inert = true;
            canvas.prepend(previous);
            const forward = this.inspectForward,
              clip = forward ? 'panel_cg_hide' : 'panel_cg_show';
            cgTransitions.push(
              this.motion!.play(previous, clip, 'image_view', {
                reverse: !forward,
                reference: forward ? 0 : this.painter!.layout.animations[clip].length,
              }).then((completed) => {
                if (completed) previous.remove();
                return completed;
              }),
            );
          }
        }
        const changedScreen = !opening && previousState && previousState.screen !== state.screen;
        if (returning && changedScreen) this.stage.insertBefore(page, previousPage);
        if (background.parentElement !== page) page.prepend(background);
        this.effects?.attach(page, canvas, !!changedScreen);
        this.displayedPage = page;
        this.displayedBackground = background;
        this.displayedCanvas = canvas;
        this.displayedToolbar = toolbar;
        this.lastRendered = state;
        directoryMusic(
          'native',
          ['detail', 'stories', 'gallery', 'inspect'].includes(state.screen)
            ? state.screen === 'stories'
              ? state.group
              : this.detailSet(state.set!)?.group
            : undefined,
        );
        this.displayedDepth = depth;
        this.opening = false;
        this.painting = false;
        this.imageControl = undefined;
        this.showInspectorControls = undefined;
        page.style.visibility = canvas.style.visibility = toolbar.style.visibility = '';
        this.status.hidden = true;
        this.setBusy(false);
        this.warmOtherPages();
        for (const callback of ready) callback();
        const animation = this.motion!.start();
        if (inspectSwitch) {
          this.inspectorAnimating = true;
          canvas.inert = true;
          void Promise.all([animation, ...cgTransitions]).then(() => {
            if (page === this.displayedPage) {
              this.inspectorAnimating = false;
              if (!this.navigationBusy) canvas.inert = false;
            }
          });
        }
        if (sortChanged) {
          const layer = canvas.querySelector<HTMLElement>('.native-catalog-overall-content-layer')!;
          void this.motion!.tween(layer, fadeHalf, (t) => {
            layer.style.opacity = String(1 - (1 - t) ** 2);
          });
        }
        if (
          this.entering &&
          (state.screen === 'gallery' || state.screen === 'inspect' || state.screen === 'stories')
        ) {
          page.inert = true;
          // PopupFadeState.ShowCoroutine delays .05s, fades .23s, then enables input.
          void this.motion!.tween(page, 0.28, (t) => {
            const alpha = Math.max(0, Math.min(1, (t * 0.28 - 0.05) / 0.23));
            page.style.opacity = String(1 - (1 - alpha) ** 2);
          }).then((completed) => {
            if (completed) {
              page.inert = false;
              if (page === this.displayedPage && state.screen === 'stories' && state.story) {
                [...page.querySelectorAll<HTMLElement>('.native-review-item')]
                  .find((row) => row.dataset.story === state.story)
                  ?.querySelector<HTMLButtonElement>('.native-review-play')
                  ?.focus({ preventScroll: true });
              }
            }
          });
        }
        if (changedScreen && previousState.screen !== 'lines') this.retirePage(previousPage);
        else this.removePage(previousPage);
        this.effects?.start();
      })
      .catch((error) => {
        if (
          revision === this.paintRevision &&
          generation === this.generation &&
          !this.root.hidden
        ) {
          this.painting = false;
          this.failure(error);
        }
      });
  }
  private removePage(page: HTMLElement): void {
    if (page === this.displayedPage) return;
    this.virtualPages.get(page)?.dispose();
    this.virtualPages.delete(page);
    this.motion?.clear(page);
    this.detailBackdrop?.release(page);
    for (const video of page.querySelectorAll('video')) {
      video.pause();
      video.removeAttribute('src');
      video.load();
    }
    releaseCatalogImages(page);
    page.remove();
    this.retiringPages.delete(page);
  }
  private retirePage(page: HTMLElement): void {
    page.inert = true;
    this.retiringPages.add(page);
    const alpha = Number(getComputedStyle(page).opacity);
    // StageMixStoryBriefState/OverallState and PopupFadeState hide linearly in .23s.
    void this.motion!.tween(page, 0.23, (t) => {
      page.style.opacity = String(alpha * (1 - t));
    }).then(() => this.removePage(page));
  }
  private mapBackground(line: StoryLine, defer = false): void {
    const focused =
      this.state.focus && line.locations.some((n) => n.kind === 0 && n.set === this.state.focus)
        ? this.state.focus
        : line.locations.find((n) => n.kind === 0)?.set;
    const set = focused ? this.data!.sets[focused] : undefined,
      image = set?.scene ?? line.background,
      hasVideo = set?.scene ? set.video : line.video;
    const identity = `${this.catalog.version}:${image}:${hasVideo}`;
    if (
      this.backgroundKey === identity &&
      (this.backdropTransitioning || !hasVideo || this.background.querySelector('video'))
    ) {
      if (defer && this.backdropStart) this.afterPaint.push(this.backdropStart);
      const poster = this.background.querySelector<HTMLElement>('.native-catalog-art');
      if (poster)
        positionNative(poster, this.backgroundRect(poster.dataset.nativeBackground ?? image));
      return;
    }
    this.backdropRevision++;
    this.videoController?.abort();
    if (this.pendingPoster) releaseCatalogImages(this.pendingPoster);
    cancelAnimationFrame(this.backdropFrame);
    this.backgroundKey = identity;
    this.backdropTransitioning = true;
    const revision = this.backdropRevision,
      background = this.background,
      poster = this.art(image, this.backgroundRect(image));
    this.pendingPoster = poster;
    poster.dataset.nativeBackground = image;
    poster.style.opacity = String(
      this.painter!.prefab(MAP).nodes['view_backgound/varaints_image/image_background'].color!.a,
    );
    const install = () => {
      if (this.pendingPoster === poster) this.pendingPoster = undefined;
      const previous = background.querySelector('video');
      if (previous) {
        previous.pause();
        previous.removeAttribute('src');
        previous.load();
      }
      positionNative(poster, this.backgroundRect(image));
      background.replaceChildren(poster);
      if (hasVideo) this.playBackdropVideo(image, poster, revision);
    };
    const start = () => {
      if (this.backdropStart !== start || revision !== this.backdropRevision || this.root.hidden)
        return;
      this.backdropStart = undefined;
      background.style.opacity = '';
      background.style.transform = '';
      if (!background.firstElementChild || matchMedia('(prefers-reduced-motion: reduce)').matches) {
        install();
        this.backdropTransitioning = false;
        return;
      }
      const clip = this.painter!.prefab(MAP).nodes.view_backgound.animations!.switchAnimation.name,
        duration = this.painter!.layout.animations[clip].length,
        begin = performance.now();
      let installed = false;
      const frame = (now: number) => {
        if (revision !== this.backdropRevision || this.root.hidden) return;
        const time = Math.min(duration, (now - begin) / 1000);
        if (time >= duration / 2 && !installed) {
          install();
          installed = true;
        }
        background.style.opacity = String(this.painter!.sample(clip, '', 'm_Alpha', time));
        if (installed) {
          const x = this.painter!.sample(clip, 'image_background', 'scale.x', time),
            y = this.painter!.sample(clip, 'image_background', 'scale.y', time);
          background.style.transform = `scale(${x},${y})`;
        }
        if (time < duration) this.backdropFrame = requestAnimationFrame(frame);
        else {
          this.backdropTransitioning = false;
          background.style.opacity = '';
          background.style.transform = '';
        }
      };
      frame(begin);
    };
    this.backdropStart = start;
    if (defer) this.afterPaint.push(start);
    this.backdropReady = Promise.all(catalogImages(poster).map((img) => img.decode())).then(() => {
      // A new storyline's background and cards become visible in the same commit.
      // Scroll-only background changes can start as soon as the poster is decoded.
      if (!defer) start();
    });
    void this.backdropReady.catch((error) => {
      if (revision === this.backdropRevision) this.backdropTransitioning = false;
      if (revision === this.backdropRevision && !this.painting) this.failure(error);
    });
  }
  private playBackdropVideo(image: string, poster: HTMLElement, revision: number): void {
    const key = `video/mixstory/${image.split('/').pop()}`;
    const play = () => {
      if (revision !== this.backdropRevision || this.root.hidden) return;
      const video = document.createElement('video');
      video.muted = true;
      video.loop = true;
      video.playsInline = true;
      video.src = this.videos[key].url;
      video.className = 'native-catalog-background-video';
      video.style.opacity = String(
        1 - this.painter!.prefab(MAP).nodes['view_backgound/varaints_video/mask_img'].color!.a,
      );
      video.onplaying = () => {
        const reveal = () => {
          if (revision === this.backdropRevision && video.isConnected) poster.hidden = true;
        };
        if (video.requestVideoFrameCallback) video.requestVideoFrameCallback(reveal);
        else requestAnimationFrame(reveal);
      };
      video.onerror = () => {
        poster.hidden = false;
        video.remove();
      };
      this.background.append(video);
      void video.play().catch(() => {
        poster.hidden = false;
        video.remove();
      });
    };
    if (this.videos[key]) play();
    else {
      clearTimeout(this.warmTimer);
      this.warmController?.abort();
      const controller = new AbortController();
      this.videoController = controller;
      void prepareRemoteOperation<Prepared>(
        '/api/native-catalog/prepare',
        { video: key },
        controller.signal,
        undefined,
        false,
        this.resourceLifetime.signal,
      )
        .then((result) => {
          if (revision !== this.backdropRevision || this.root.hidden) {
            releasePreparedResources(result);
            return;
          }
          Object.assign(this.videos, result.videos);
          play();
        })
        .catch((error) => {
          if (!controller.signal.aborted) console.warn('Catalog background:', error);
        })
        .finally(() => {
          if (this.videoController === controller) this.videoController = undefined;
          this.warmOtherPages();
        });
    }
  }
  private linesNavigation(animate = false): void {
    this.lineFocus!.select(this.state.line, !this.entering && this.state.expanded !== false);
    const expanded = this.state.expanded !== false;
    if (
      !animate &&
      !this.entering &&
      expanded &&
      this.linePanel?.isConnected &&
      this.linePanelSize?.expanded &&
      this.linePanelSize.width === this.width &&
      this.linePanelSize.height === this.height &&
      !this.retiringLinePanel
    ) {
      const panel = this.linePanel,
        mask = panel.parentElement!.querySelector('.native-catalog-navigation-mask')!;
      this.afterPaint.push(() => {
        this.canvas.append(mask, panel);
      });
      return;
    }
    this.linePanelSize = { width: this.width, height: this.height, expanded };
    const previous = this.linePanel,
      revision = ++this.lineTransition;
    this.retiringLinePanel?.remove();
    this.retiringLinePanel = undefined;
    cancelAnimationFrame(this.storylineFrame);
    const layer = element('div', 'native-catalog-layer');
    const transition =
      animate && previous?.isConnected && !matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (transition) {
      layer.style.visibility = 'hidden';
      previous.inert = true;
    } else {
      if (previous?.parentElement === this.canvas) previous.remove();
      this.linePanel = layer;
    }
    this.canvas.append(layer);
    const map = this.painter!.prefab(MAP),
      size: [number, number] = [this.width, this.height];
    map.nodes['panel_storylines/group_select'].alpha = expanded ? 1 : 0;
    map.nodes['panel_storylines/group_fix'].alpha = expanded ? 0 : 1;
    if (!this.canvas.querySelector('.native-catalog-navigation-mask')) {
      const mask = this.painter!.graphics(MAP, 'panel_storylines/image_mask', size);
      mask.classList.add('native-catalog-navigation-mask');
      this.canvas.insertBefore(mask, layer);
    }
    const finish = () => {
      if (!transition) return;
      void Promise.all(catalogImages(layer).map((image) => image.decode()))
        .then(() => {
          if (revision !== this.lineTransition || this.root.hidden || !layer.isConnected) {
            layer.remove();
            return;
          }
          const oldFocus = previous.querySelector<HTMLElement>('[data-native-focus]')!,
            focus = layer.querySelector<HTMLElement>('[data-native-focus]')!,
            oldRect = oldFocus.getBoundingClientRect(),
            nextRect = focus.getBoundingClientRect(),
            delta =
              (this.rotated ? nextRect.right - oldRect.right : oldRect.top - nextRect.top) /
                this.scale +
              Number(oldFocus.dataset.nativeFocusOffset ?? 0) -
              Number(focus.dataset.nativeFocusOffset ?? 0),
            oldTransform = oldFocus.style.transform;
          const clip = 'stage_mix_story_storyline_select',
            alphaDuration = this.painter!.layout.animations[clip].length,
            moveDuration = Number(map.settings.storylineItemMoveDuration),
            duration = Math.max(alphaDuration, Math.abs(delta) > 0.1 ? moveDuration : 0),
            began = performance.now();
          this.linePanel = layer;
          this.retiringLinePanel = previous;
          layer.style.visibility = '';
          const frame = (now: number) => {
            if (revision !== this.lineTransition) return;
            const time = Math.min(duration, (now - began) / 1000),
              at = expanded ? Math.min(time, alphaDuration) : Math.max(0, alphaDuration - time),
              group = expanded ? 'group_select' : 'group_fix',
              other = expanded ? 'group_fix' : 'group_select',
              remaining = time >= moveDuration ? 0 : Math.pow(2, (-10 * time) / moveDuration);
            layer.style.opacity = String(this.painter!.sample(clip, group, 'm_Alpha', at));
            previous.style.opacity = String(this.painter!.sample(clip, other, 'm_Alpha', at));
            layer.inert = this.painter!.sample(clip, group, 'm_BlocksRaycasts', at) < 0.5;
            focus.style.transform = `translateY(${delta * remaining}px)`;
            oldFocus.style.transform = `${oldTransform} translateY(${-delta * (1 - remaining)}px)`;
            if (time < duration) this.storylineFrame = requestAnimationFrame(frame);
            else {
              previous.remove();
              this.retiringLinePanel = undefined;
              layer.style.opacity = '';
              focus.style.transform = '';
              layer.inert = false;
            }
          };
          frame(began);
        })
        .catch((error) => {
          if (revision === this.lineTransition) this.failure(error);
        });
    };
    if (!expanded) {
      const line = this.line(),
        prefix = 'panel_storylines/group_fix/root_item/item';
      const fixed = element('div', 'native-catalog-layer');
      fixed.dataset.nativeFocus = '';
      fixed.dataset.nativeFocusOffset = String(nativeRect(map, prefix, size)[1]);
      layer.append(fixed);
      map.nodes[`${prefix}/group_mainline`].active = line.id === 'mainLine';
      map.nodes[`${prefix}/group_other`].active = line.id !== 'mainLine';
      fixed.append(
        this.painter!.graphics(
          MAP,
          prefix,
          size,
          (path) =>
            !path.includes('group_name_song') &&
            !path.endsWith('/image_abbr') &&
            !path.endsWith('/image_logo') &&
            !path.endsWith('/panel_focus_item'),
        ),
      );
      fixed.append(this.painter!.image(MAP, `${prefix}/image_logo`, this.images[line.icon], size));
      if (line.abbr)
        fixed.append(
          this.painter!.image(
            MAP,
            `${prefix}/group_other/group_title/image_abbr`,
            this.images[line.abbr],
            size,
          ),
        );
      if (line.id === 'mainLine')
        fixed.append(
          this.painter!.text(MAP, `${prefix}/group_mainline/group_title/text`, '主题曲', size),
        );
      const namePath = `${prefix}/group_name_song/group_solid_song/text_name_song`;
      this.painter!.withLayout(
        MAP,
        { [namePath]: line.name },
        () => {
          fixed.append(this.painter!.text(MAP, namePath, line.name, size));
        },
        size,
      );
      fixed.append(
        this.button('选择故事线', nativeRect(map, `${prefix}/button_select/hotspot`, size), () =>
          this.switchLines(true),
        ),
      );
      finish();
      return;
    }
    layer.append(
      this.painter!.graphics(MAP, 'panel_storylines/group_select/gradiant', size),
      this.painter!.graphics(MAP, 'panel_storylines/group_select/img_side_line', size),
    );
    const prefab = this.painter!.prefab('storyline_view');
    const nav = element('nav', 'native-catalog-lines');
    nav.setAttribute('aria-label', '故事线');
    const content = element('div', 'native-catalog-lines-content');
    const top = Number(this.painter!.prefab(MAP).settings.storylineFocusPosition ?? 158),
      rowHeight = prefab.size[1];
    content.style.height = `${top + this.data!.lines.length * rowHeight + 100}px`;
    for (const [index, line] of this.data!.lines.entries()) {
      const button = this.button(line.name, [0, top + index * rowHeight, 400, rowHeight], () => {
        if (this.state.line === line.id) {
          this.switchLines(false);
          return;
        }
        this.state.line = line.id;
        this.state.horizontal = 0;
        this.state.set = undefined;
        this.state.focus = undefined;
        this.lineScroll?.scrollTo(
          index * rowHeight,
          Number(map.settings.storylineItemMoveDuration) * 1000,
          Number(map.settings.storylineItemMoveEase),
        );
        void this.navigate();
      });
      const selected = line.id === this.state.line;
      button.classList.add('native-catalog-line');
      button.setAttribute('aria-pressed', String(selected));
      if (selected) button.dataset.nativeFocus = '';
      const { name: clip, path: animationRoot } = prefab.nodes[''].animations!.focusAnimation;
      const applyPose = this.painter!.capturePose(
        'storyline_view',
        clip,
        this.lineFocus!.value(line.id),
        () => {
          const p = this.painter!.prefab('storyline_view'),
            prefix = 'layer_animation/content';
          p.nodes[`${prefix}/group_mainline`].active = line.id === 'mainLine';
          p.nodes[`${prefix}/group_other`].active = line.id !== 'mainLine';
          button.append(
            this.painter!.graphics(
              'storyline_view',
              prefix,
              undefined,
              (path) =>
                !path.endsWith('/image_abbr') &&
                (path.endsWith('/line') ||
                  path.includes('/root_spot_') ||
                  path.startsWith(
                    `${prefix}/group_${line.id === 'mainLine' ? 'mainline' : 'other'}/group_title/`,
                  )),
            ),
          );
          button.append(
            this.painter!.image('storyline_view', `${prefix}/image_logo`, this.images[line.icon]),
          );
          if (line.abbr)
            button.append(
              this.painter!.image(
                'storyline_view',
                `${prefix}/group_other/group_title/image_abbr`,
                this.images[line.abbr],
              ),
            );
          const names = Object.fromEntries(
            ['song', 'hans'].map((kind) => [
              `${prefix}/group_name_${kind}/group_solid_${kind}/text_name_song`,
              line.name,
            ]),
          );
          this.painter!.withLayout('storyline_view', names, () => {
            for (const kind of ['song', 'hans'])
              button.append(
                this.painter!.graphics(
                  'storyline_view',
                  `${prefix}/group_name_${kind}`,
                  undefined,
                  (path) => path.endsWith('/matte'),
                ),
              );
            for (const [path, value] of Object.entries(names))
              button.append(this.painter!.text('storyline_view', path, value));
          });
          if (line.id === 'mainLine')
            button.append(
              this.painter!.text(
                'storyline_view',
                `${prefix}/group_mainline/group_title/text`,
                '主题曲',
              ),
            );
        },
        animationRoot ? animationRoot + '/' : '',
      );
      content.append(button);
      this.lineFocus!.bind(line.id, button, applyPose);
    }
    nav.append(content);
    layer.append(nav);
    nav.scrollTop = Number(this.root.dataset.lineScroll ?? 0);
    nav.onscroll = () => {
      if (this.current(nav)) this.root.dataset.lineScroll = String(nav.scrollTop);
    };
    const block = element('span', 'native-catalog-scroll-hit');
    positionNative(
      block,
      nativeRect(map, 'panel_storylines/group_select/scroll_storylines/viewport/block', size),
    );
    layer.insertBefore(block, nav);
    this.lineScroll = catalogScroll(
      nav,
      'y',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy && this.current(nav),
      [nav, block],
      map.nodes['panel_storylines/group_select/scroll_storylines'].scroll,
    );
    const selected = nav.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (
      selected &&
      (selected.offsetTop < nav.scrollTop + 80 ||
        selected.offsetTop + rowHeight > nav.scrollTop + this.height)
    )
      this.lineScroll.scrollTo(
        selected.offsetTop - top,
        transition ? Number(map.settings.storylineItemMoveDuration) * 1000 : 0,
        Number(map.settings.storylineItemMoveEase),
      );
    finish();
  }
  private switchLines(expanded: boolean): void {
    this.state.expanded = expanded;
    this.linesNavigation(true);
  }
  private setArt(
    set: StorySet,
    view: 'act_view' | 'stage_mix_story_overall_group_item_view',
  ): HTMLElement {
    const prefab = this.painter!.prefab(view),
      width = Number(prefab.settings[['mainlineWidth', 'ssWidth', 'collectWidth'][set.kind]]),
      height = prefab.size[1];
    const root = element('span', 'native-catalog-set-art');
    root.style.width = `${width}px`;
    root.style.height = `${height}px`;
    const size: [number, number] = [width, height],
      prefix = view === 'act_view' ? 'variant_normal/' : '';
    if (set.kind === 0) {
      root.append(
        this.art(
          set.kv,
          nativeRect(
            prefab,
            `${prefix}variant_mainline/${view === 'act_view' ? 'image_mainline' : 'image_mainline_kv'}`,
            size,
          ),
        ),
      );
      if (view !== 'act_view' && set.deco) {
        root.append(
          this.painter!.graphics(
            view,
            'variant_mainline/part_deco',
            size,
            (path) => !path.endsWith('/image_mainline_deco'),
          ),
        );
        root.append(
          this.art(
            set.deco,
            nativeRect(prefab, 'variant_mainline/part_deco/image_mainline_deco', size),
          ),
        );
      }
    } else {
      const variant = set.kind === 1 ? 'ss' : 'collect';
      root.append(
        this.art(
          set.kv,
          nativeRect(prefab, `${prefix}variant_other/variant_${variant}/image_${variant}_kv`, size),
        ),
      );
      root.append(
        this.art(set.title, nativeRect(prefab, `${prefix}variant_other/image_title`, size)),
      );
    }
    return root;
  }
  private mapLocations(line: StoryLine): void {
    const generation = this.generation;
    const map = this.painter!.prefab(MAP),
      size: [number, number] = [this.width, this.height];
    const viewport = element('div', 'native-catalog-locations'),
      content = element('div', 'native-catalog-locations-content');
    const box = nativeRect(map, 'scroll_locations/viewport', size);
    positionNative(viewport, box);
    const config = map.nodes['scroll_locations/viewport/content'];
    const front = nativeRect(map, config.bindings!.dynamicPaddingFront, size),
      back = nativeRect(map, config.bindings!.dynamicPaddingBack, size),
      focusPosition = nativeRect(map, config.bindings!.dynamicFocusRect, size)[0] - box[0];
    let x = front[0] - box[0];
    const spacing = Number(config.settings?.spacing ?? 20);
    let previousRelated = false;
    for (const [index, location] of line.locations.entries()) {
      const name =
        location.kind === 0 ? 'act_view' : location.kind === 3 ? 'split_view' : 'other_line_view';
      const prefab = this.painter!.prefab(name);
      let width = Number(prefab.settings.width ?? prefab.size[0]);
      const height = prefab.size[1],
        y = this.height / 2 - prefab.nodes[''].position.y - height / 2;
      const set = location.set ? this.data!.sets[location.set] : undefined;
      const related = location.kind === 1 || location.kind === 2;
      if (index)
        x += spacing + (related && previousRelated ? Number(prefab.settings.followingSpacing) : 0);
      let item: HTMLElement;
      if (location.kind === 0 && set) {
        width = Number(prefab.settings[['mainlineWidth', 'ssWidth', 'collectWidth'][set.kind]]);
        item = this.button(set.name, [x, y, width, height], () => this.change('detail', set.id));
        item.append(this.setArt(set, 'act_view'));
        item.classList.add('native-catalog-story');
        item.dataset.set = set.id;
      } else if (location.kind === 3) {
        item = element('span', 'native-catalog-split');
        positionNative(item, [x, y, width, height]);
        item.append(this.painter!.graphics(name, 'bg'));
        item.append(
          this.art(
            `arts/ui/mixstory/splits/${location.splitIcon!.toLowerCase()}`,
            nativeRect(prefab, 'image_split'),
          ),
        );
        item.append(this.painter!.text(name, 'text_sub_name', location.splitSubtitle ?? ''));
      } else if (set) {
        const owner = this.owner(set.id);
        item = element('span', 'native-catalog-related');
        positionNative(item, [x, y, width, height]);
        const action = this.button(set.name, nativeRect(prefab, 'panel_info/hotspot'), () => {
          if (owner) {
            this.state.line = owner.id;
            this.state.horizontal = 0;
            this.state.focus = set.id;
            this.root.dataset.focusSet = set.id;
            void this.navigate();
          }
        });
        item.append(action);
        item.append(
          this.painter!.graphics(
            name,
            `panel_effect/variant_line_${location.kind === 1 ? 'in' : 'out'}`,
          ),
        );
        item.append(
          this.painter!.graphics(
            name,
            `panel_info/group_${owner?.id === 'mainLine' ? 'mainline' : 'other'}`,
            undefined,
            (path) => !path.endsWith('/abbr'),
          ),
        );
        item.append(this.painter!.graphics(name, 'panel_info/variant_normal/title_back_shadow'));
        item.append(
          this.art(set.title, nativeRect(prefab, 'panel_info/variant_normal/image_title')),
        );
        if (owner?.abbr)
          item.append(this.art(owner.abbr, nativeRect(prefab, 'panel_info/group_other/abbr')));
      } else continue;
      content.append(item);
      x += width;
      previousRelated = related;
    }
    content.style.width = `${x + box[0] + box[2] - back[0] - back[2]}px`;
    content.style.height = `${this.height}px`;
    viewport.append(content);
    this.canvas.append(viewport);
    this.scroll = viewport;
    viewport.scrollLeft = this.state.horizontal;
    const focus = this.root.dataset.focusSet;
    if (focus) {
      const target = [...content.querySelectorAll<HTMLElement>('[data-set]')].find(
        (n) => n.dataset.set === focus,
      );
      if (target)
        viewport.scrollLeft = Math.max(
          0,
          parseFloat(target.style.left) - focusPosition + parseFloat(target.style.width) / 2,
        );
      delete this.root.dataset.focusSet;
    }
    viewport.addEventListener('scroll', () => {
      if (
        !this.current(viewport) ||
        this.navigationBusy ||
        generation !== this.generation ||
        this.state.screen !== 'lines' ||
        this.state.line !== line.id
      )
        return;
      this.state.horizontal = viewport.scrollLeft;
      const at = viewport.scrollLeft + focusPosition;
      const current = [...content.querySelectorAll<HTMLElement>('[data-set]')].find(
        (n) => at >= n.offsetLeft && at <= n.offsetLeft + n.offsetWidth,
      )?.dataset.set;
      if (current && current !== this.state.focus) {
        this.state.focus = current;
        this.remember();
        this.mapBackground(line);
      }
    });
    catalogScroll(
      viewport,
      'x',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy && this.current(viewport),
      [viewport],
      this.painter!.prefab(MAP).nodes.scroll_locations.scroll,
    );
    if (this.lineSwitch)
      this.motion?.add(viewport, 'stage_mix_story_storyline_location_switch', '');
  }
  private overall(): void {
    const viewport = element('div', 'native-catalog-overall');
    const content = element('div', 'native-catalog-overall-content');
    const virtualItems: { box: HTMLElement; art: () => HTMLElement }[] = [];
    const layer = element('div', 'native-catalog-layer native-catalog-overall-content-layer');
    const switches = element('div', 'native-catalog-layer');
    this.canvas.append(layer);
    this.toolbar.append(switches);
    viewport.append(content);
    this.scroll = viewport;
    const authored = this.painter!.prefab('stage_mix_story_overall_state');
    const backgroundRoot = 'content/layer_bkg/image_bkg';
    this.background.append(
      this.painter!.graphics(
        'stage_mix_story_overall_state',
        backgroundRoot,
        [this.width, this.height],
        (path) => path === backgroundRoot,
      ),
    );
    const group = element('div', 'native-catalog-layer'),
      particleSlot = element('div', 'native-catalog-layer'),
      gradient = this.painter!.graphics(
        'stage_mix_story_overall_state',
        `${backgroundRoot}/group_bkg/gradient_bottom_2`,
        [this.width, this.height],
      );
    this.background.append(group);
    group.append(particleSlot);
    this.afterPaint.push(() => {
      if (this.particles) {
        particleSlot.append(this.particles.canvas);
        if (this.entering) this.particles.enter();
        this.particles.start(this.width, this.height);
      }
    });
    group.append(
      this.painter!.graphics(
        'stage_mix_story_overall_state',
        `${backgroundRoot}/group_bkg`,
        [this.width, this.height],
        (path) => path !== `${backgroundRoot}/group_bkg/gradient_bottom_2`,
      ),
      gradient,
    );
    layer.append(
      this.painter!.graphics(
        'stage_mix_story_overall_state',
        'content/layer_content/img_side_line',
        [this.width, this.height],
      ),
    );
    const head = 'stage_mix_story_overall_group_head_view',
      header = this.painter!.prefab(head),
      rowProfile = this.painter!.prefab('stage_mix_story_overall_group_row_view');
    const yearMode = this.state.sort !== 'line';
    const groups: { year?: number; line?: StoryLine; sets: StorySet[] }[] = [];
    if (yearMode) {
      const years = new Map<number, StorySet[]>();
      for (const set of Object.values(this.data!.sets)) {
        const list = years.get(set.year) ?? [];
        list.push(set);
        years.set(set.year, list);
      }
      for (const [year, sets] of [...years].sort(([a], [b]) => b - a))
        groups.push({ year, sets: sets.sort((a, b) => b.order - a.order) });
    } else
      for (const line of this.data!.lines)
        groups.push({
          line,
          sets: line.locations
            .filter((n) => n.kind === 0 && n.set)
            .map((n) => this.data!.sets[n.set!]),
        });
    content.style.paddingTop = `${authored.nodes['content/layer_content/scroll_group/viewport/content'].settings?.paddingTop ?? 90}px`;
    for (const { year, line, sets } of groups) {
      const group = element('section', 'native-catalog-year');
      const label = element('h2', 'native-catalog-group-heading');
      label.style.height = `${header.settings.height}px`;
      label.append(this.painter!.graphics(head, 'image_side_node', [this.width, header.size[1]]));
      header.nodes.variant_release_year.active = yearMode;
      header.nodes.variant_storyline.active = !yearMode;
      if (yearMode) {
        label.append(
          this.painter!.text(head, 'variant_release_year/frame_head_content/label_year', 'YEAR-'),
        );
        const number = this.painter!.text(
          head,
          'variant_release_year/frame_head_content/text_year',
          String(year),
        );
        number.style.width = '90px';
        label.append(number);
      } else if (line) {
        header.nodes['variant_storyline/group_mainline'].active = line.id === 'mainLine';
        header.nodes['variant_storyline/group_other'].active = line.id !== 'mainLine';
        label.append(
          this.painter!.graphics(
            head,
            'variant_storyline',
            undefined,
            (path) =>
              !path.includes('/group_name_hans/') &&
              !path.endsWith('/image_logo') &&
              !path.endsWith('/image_abbr'),
          ),
        );
        label.append(
          this.painter!.image(head, 'variant_storyline/image_logo', this.images[line.icon]),
        );
        if (line.abbr)
          label.append(
            this.painter!.image(
              head,
              'variant_storyline/group_other/image_abbr',
              this.images[line.abbr],
            ),
          );
        if (line.id === 'mainLine')
          label.append(this.painter!.text(head, 'variant_storyline/group_mainline/text', '主题曲'));
        const namePath = 'variant_storyline/group_name_hans/group_solid_hans/text_name_song';
        this.painter!.withLayout(head, { [namePath]: line.name }, () => {
          label.append(this.painter!.text(head, namePath, line.name));
        });
      }
      group.append(label);
      const row = element('div', 'native-catalog-year-items');
      row.style.columnGap = `${rowProfile.settings.spacing}px`;
      row.style.paddingLeft = `${rowProfile.settings.paddingLeft}px`;
      row.style.paddingRight = `${rowProfile.settings.paddingRight}px`;
      for (const set of sets) {
        const itemProfile = this.painter!.prefab('stage_mix_story_overall_group_item_view');
        const button = element('button', 'native-catalog-overall-story');
        button.type = 'button';
        button.setAttribute('aria-label', set.name);
        button.onclick = () => this.change('detail', set.id);
        button.style.width = `${Number(itemProfile.settings[['mainlineWidth', 'ssWidth', 'collectWidth'][set.kind]])}px`;
        button.style.height = `${rowProfile.settings.height}px`;
        virtualItems.push({
          box: button,
          art: () => this.setArt(set, 'stage_mix_story_overall_group_item_view'),
        });
        if (this.state.progress) {
          const ids =
            this.catalog.groups?.find((g) => g.id === set.group)?.stories.map((s) => s.id) ?? [];
          button.append(
            element(
              'span',
              'native-catalog-completion',
              `${chapterProgress(ids, this.reading).percent ?? 0}%`,
            ),
          );
        }
        row.append(button);
      }
      group.append(row);
      content.append(group);
    }
    layer.append(viewport);
    const shade = this.painter!.graphics(
      'stage_mix_story_overall_state',
      'content/layer_content/gradient_top',
      [this.width, this.height],
    );
    shade.classList.add('native-catalog-overall-shade');
    layer.append(shade);
    catalogScroll(
      viewport,
      'y',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy && this.current(viewport),
      [viewport],
      authored.nodes['content/layer_content/scroll_group'].scroll,
    );
    if (this.entering) {
      const intro = authored.nodes[''].animations!.inAnimation.name;
      this.motion?.add(layer, intro, 'layer_content');
      this.motion?.add(switches, intro, 'layer_switches');
      this.motion?.add(group, intro, 'layer_bkg/image_bkg/group_bkg');
      this.motion?.add(gradient, intro, 'layer_bkg/image_bkg/group_bkg/gradient_bottom_2');
    }
    viewport.scrollTop = this.state.vertical;
    this.virtualPages.set(this.page, new CatalogVirtualItems(viewport, virtualItems));
    viewport.onscroll = () => {
      if (!this.current(viewport)) return;
      this.state.vertical = viewport.scrollTop;
    };
    const root = 'stage_mix_story_overall_state',
      prefix = 'content/layer_switches/group_switches/group_content',
      features = `${prefix}/group_display_features`,
      sort = `${prefix}/switch_sort_mode`,
      clip = 'stage_mix_story_overall_sort_mode_switch';
    const clipLength = this.painter!.layout.animations[clip].length;
    const sortTime = () => {
      const motion = this.overallSort;
      if (!motion) return yearMode ? clipLength : 0;
      const duration = Math.abs(motion.to - motion.from);
      const t =
        !duration || matchMedia('(prefers-reduced-motion: reduce)').matches
          ? 1
          : Math.min(1, (performance.now() - motion.began) / (duration * 1000));
      return motion.from + (motion.to - motion.from) * (1 - (1 - t) ** 5);
    };
    const texts: Record<string, string> = {
      [`${sort}/label_release_year`]: '开启时间',
      [`${sort}/label_storyline`]: '故事线',
    };
    authored.nodes[`${features}/button_core_reward`].active = false;
    for (const [key, label] of [
      ['default', '默认进度'],
      ['progress', '阅读进度'],
    ] as const) {
      for (const variant of ['selected', 'unselected']) {
        const path = `${features}/button_${key}/variant_${variant}`;
        authored.nodes[path].active = true;
        authored.nodes[path].alpha = 1;
        texts[`${path}/label_${key === 'default' ? 'deault' : 'progress'}`] = label;
      }
    }
    const featureLayers: { node: HTMLElement; progress: boolean }[] = [];
    const applySort = this.painter!.capturePose(
      root,
      clip,
      this.entering ? (yearMode ? clipLength : 0) : sortTime(),
      () =>
        this.painter!.withLayout(
          root,
          texts,
          () => {
            switches.append(
              this.painter!.graphics(
                root,
                prefix,
                [this.width, this.height],
                (path) => !path.startsWith(features + '/'),
              ),
            );
            for (const [path, text] of Object.entries(texts))
              if (!path.startsWith(features + '/'))
                switches.append(this.painter!.text(root, path, text, [this.width, this.height]));
            for (const [key, label, progress] of [
              ['default', '默认进度', false],
              ['progress', '阅读进度', true],
            ] as const) {
              for (const variant of ['selected', 'unselected']) {
                const path = `${features}/button_${key}/variant_${variant}`,
                  layer = element('span', 'native-catalog-layer'),
                  selectedProgress = (variant === 'selected') === progress;
                layer.append(this.painter!.graphics(root, path, [this.width, this.height]));
                for (const [labelPath, text] of Object.entries(texts))
                  if (labelPath.startsWith(path + '/'))
                    layer.append(
                      this.painter!.text(root, labelPath, text, [this.width, this.height]),
                    );
                layer.style.opacity = String(Number(selectedProgress === this.state.progress));
                featureLayers.push({ node: layer, progress: selectedProgress });
                switches.append(layer);
              }
              const button = this.button(
                label,
                nativeRect(this.painter!.prefab(root), `${features}/button_${key}/hotspot`, [
                  this.width,
                  this.height,
                ]),
                () => {
                  if (this.state.progress === progress) return;
                  const duration = Number(authored.settings.featureFadeHalfDuration);
                  for (const { node, progress: selectedProgress } of featureLayers) {
                    const from = Number(getComputedStyle(node).opacity),
                      to = Number(progress === selectedProgress);
                    void this.motion!.tween(node, duration, (t) => {
                      node.style.opacity = String(from + (to - from) * t);
                    });
                  }
                  this.state.progress = progress;
                  this.render();
                },
              );
              button.setAttribute('aria-pressed', String(progress === this.state.progress));
              switches.append(button);
            }
            switches.append(
              this.button(
                yearMode ? '按故事线分组' : '按开启时间分组',
                nativeRect(this.painter!.prefab(root), `${sort}/hotspot`, [
                  this.width,
                  this.height,
                ]),
                () => {
                  this.overallSort = {
                    from: sortTime(),
                    to: yearMode ? 0 : clipLength,
                    began: performance.now(),
                  };
                  void this.motion!.tween(
                    switches,
                    Math.abs(this.overallSort.to - this.overallSort.from),
                    () => applySort(sortTime()),
                  );
                  this.state.sort = yearMode ? 'line' : 'year';
                  this.state.vertical = 0;
                  this.render();
                },
              ),
            );
          },
          [this.width, this.height],
        ),
      `${sort}/`,
    );
    this.afterPaint.push(() => {
      if (this.entering) this.overallSort = undefined;
      else if (this.overallSort) {
        const remaining = Math.max(
          0,
          Math.abs(this.overallSort.to - this.overallSort.from) -
            (performance.now() - this.overallSort.began) / 1000,
        );
        void this.motion!.tween(switches, remaining, () => applySort(sortTime()));
      }
    });
  }
  private detail(): void {
    const set = this.detailSet(this.state.set!)!,
      prefab = this.painter!.prefab(DETAIL),
      size: [number, number] = [this.width, this.height];
    const content = element('div', 'native-catalog-layer'),
      right = element('div', 'native-catalog-layer'),
      left = element('div', 'native-catalog-layer'),
      footer = element('div', 'native-catalog-layer');
    content.append(
      this.painter!.graphics(DETAIL, 'content/layer_content/gradmatte', size),
      right,
      left,
    );
    this.canvas.append(content, footer);
    this.page.dataset.detailOrigin = set.generated ? 'supplemental' : 'official';
    for (const [kind, name] of ['mainline', 'ss', 'collect'].entries())
      prefab.nodes[`content/layer_content/panel_right/variant_${name}`].active = kind === set.kind;
    for (const path of [
      'content/layer_content/panel_right/variant_ss/variant_retro',
      'content/layer_content/panel_right/variant_ss/variant_retro/variant_unlocked',
    ])
      prefab.nodes[path].active = true;
    if (set.generated) this.supplementBackground(set);
    else if (set.background) {
      const clip =
          !this.entering && this.chapterSwitch
            ? prefab.nodes[''].animations!.switchAnimation.name
            : undefined,
        frame = this.detailBackdrop!.prepare(
          this.images[set.background],
          this.width,
          this.height,
          clip ? this.painter!.layout.animations[clip] : undefined,
        ),
        bg = element('div', 'native-catalog-layer');
      bg.append(frame.canvas);
      this.background.append(bg);
      this.backdropReady = frame.ready;
      this.afterPaint.push(() => this.detailBackdrop?.play(frame));
    }
    right.append(
      this.detailTitle(
        set,
        nativeRect(prefab, 'content/layer_content/panel_right/image_title', size),
        true,
      ),
    );
    const type = ['mainline', 'ss', 'collect'][set.kind],
      prefix = `content/layer_content/panel_right/variant_${type}`;
    const description = element('div', 'native-catalog-description');
    positionNative(description, nativeRect(prefab, `${prefix}/scroll_desc`, size));
    const prose = set.generated
      ? supplementalDescription(set, this.catalog, this.summaries)
      : set.description;
    const text = this.painter!.text(
      DETAIL,
      `${prefix}/scroll_desc/viewport/content/text_desc`,
      prose,
      size,
    );
    Object.assign(text.style, {
      position: 'static',
      transform: 'none',
      width: 'auto',
      height: 'auto',
      lineHeight: '1.5',
      whiteSpace: 'pre-line',
    });
    text.className = '';
    text.textContent = prose;
    description.append(text);
    catalogScroll(
      description,
      'y',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy,
      [description],
      prefab.nodes[`${prefix}/scroll_desc`].scroll,
    );
    right.append(description);
    const buttonPath =
      set.kind === 0
        ? `${prefix}/button_stages`
        : set.kind === 1
          ? `${prefix}/variant_retro/variant_unlocked/button_stages`
          : `${prefix}/button_stories`;
    right.append(
      this.authoredButton(
        DETAIL,
        buttonPath,
        `${buttonPath}/${set.kind === 2 ? 'label_to_stories' : 'label_to_stages'}`,
        set.kind === 2 ? '前往故事' : '前往章节',
        () => this.openStories(set.group, set.id),
      ),
    );
    if (this.data!.galleries[set.id]?.length) {
      const entry = 'content/layer_content/panel_left/panel_gallery_entry/variant_open';
      left.append(
        this.authoredButton(DETAIL, entry, `${entry}/label_gallery`, '本章回想', () => {
          this.change('gallery', set.id);
        }),
      );
    }
    const owner = this.owner(set.id),
      collection =
        set.generated && this.data!.collaborations.find((c) => c.groups.includes(set.group)),
      generatedPeers = collection
        ? collection.groups
            .map((group) => this.detailForGroup(group))
            .filter((s): s is StorySet => !!s)
        : Object.values(this.generatedDetails).filter(
            (s) => s.generated?.category === set.generated?.category,
          ),
      entries = set.generated
        ? generatedPeers
        : (owner?.locations
            .filter((n) => n.kind === 0 && n.set)
            .map((n) => this.data!.sets[n.set!]) ?? [set]),
      selected = entries.findIndex((s) => s.id === set.id);
    footer.append(
      this.painter!.graphics(DETAIL, 'content/layout_group/group_link/root_line', size),
    );
    const strip = element('div', 'native-catalog-detail-strip'),
      bounds = nativeRect(prefab, 'content/layout_group/view_line', size);
    positionNative(strip, bounds);
    const item = this.painter!.prefab('stage_mix_story_brief_line_item'),
      clip = 'stage_mix_story_retro_line_item_position',
      length = this.painter!.layout.animations[clip].length;
    const distance = Number(item.settings.positionDistance),
      ownerId = set.generated
        ? `reader:${collection ? collection.name : set.generated.category}`
        : (owner?.id ?? set.id);
    const from = this.footerPosition?.owner === ownerId ? this.footerPosition.value : selected;
    const items = entries.map((entry, i) => {
      const hotspot = nativeRect(item, 'button/hotspot'),
        title = nativeRect(item, 'button/image_title');
      const button = this.button(entry.name, [0, 0, hotspot[2], hotspot[3]], () => {
        this.state.set = entry.id;
        this.state.group = entry.group;
        void this.navigate();
      });
      button.classList.add('native-catalog-neighbor');
      button.setAttribute('aria-current', String(i === selected));
      const image = this.detailTitle(entry, [
        title[0] - hotspot[0],
        title[1] - hotspot[1],
        title[2],
        title[3],
      ]);
      image.style.transformOrigin = '50% 50%';
      button.append(image);
      strip.append(button);
      return { button, image, hotspot };
    });
    footer.append(strip);
    let began = 0;
    const duration = matchMedia('(prefers-reduced-motion: reduce)').matches
      ? 0
      : length * 0.25 * 1000;
    const paint = (now: number) => {
      const progress = duration ? Math.min(1, (now - began) / duration) : 1;
      const position = from + (selected - from) * (1 - Math.pow(1 - progress, 5));
      this.footerPosition = { owner: ownerId, value: position };
      for (const [i, { button, image, hotspot }] of items.entries()) {
        const delta = i - position,
          time = (Math.max(-distance, Math.min(distance, delta)) / (distance * 2) + 0.5) * length;
        const x = this.painter!.sample(clip, 'button', 'm_AnchoredPosition.x', time);
        const alpha = this.painter!.sample(clip, 'button/image_title', 'm_Color.a', time);
        const scale = this.painter!.sample(clip, 'button/image_title', 'scale.x', time);
        positionNative(button, [
          bounds[2] / 2 + x + hotspot[0],
          bounds[3] / 2 + hotspot[1],
          hotspot[2],
          hotspot[3],
        ]);
        image.style.opacity = String(alpha);
        image.style.transform = `scale(${scale})`;
        button.hidden = Math.abs(delta) > distance;
        button.disabled =
          this.painter!.sample(clip, 'button/hotspot', 'm_RaycastTarget', time) < 0.5;
      }
      if (progress < 1 && !this.root.hidden) this.footerFrame = requestAnimationFrame(paint);
    };
    this.afterPaint.push(() => {
      began = performance.now();
      paint(began);
    });
    if (this.entering) {
      const intro = prefab.nodes[''].animations!.inAnimation.name;
      const matte = this.painter!.withSample(
        DETAIL,
        intro,
        0,
        () => this.painter!.graphics(DETAIL, 'content/blackmatte', size),
        'content/',
      );
      this.canvas.append(matte);
      this.motion?.add(matte, intro, 'blackmatte');
      this.motion?.add(content, intro, 'layer_content');
      this.motion?.add(footer, intro, 'layout_group');
      this.motion?.add(left, intro, 'layer_content/panel_left/panel_gallery_entry');
    } else if (this.chapterSwitch) {
      const change = prefab.nodes[''].animations!.switchAnimation.name;
      const matte = this.painter!.withSample(
        DETAIL,
        change,
        0,
        () => this.painter!.graphics(DETAIL, 'content/layer_bkg/blackmatte', size),
        'content/',
      );
      this.background.append(matte);
      this.motion?.add(matte, change, 'layer_bkg/blackmatte');
      this.motion?.add(right, change, 'layer_content/panel_right');
      this.motion?.add(left, change, 'layer_content/panel_left/panel_gallery_entry');
    }
    const effects = this.detailEffects,
      slot = element('div', 'native-catalog-layer');
    this.background.append(slot);
    const entering = this.entering,
      switching = this.chapterSwitch;
    this.afterPaint.push(() => {
      if (!effects) return;
      slot.append(effects.canvas);
      if (entering || switching) effects.enter(entering ? 0 : 1);
      effects.start(this.width, this.height);
    });
  }
  private detailTitle(set: StorySet, box: NativeRect, large = false): HTMLElement {
    if (!set.generated) return this.art(set.title, box);
    const title = element('div', 'native-catalog-generated-title');
    title.style.fontFamily = this.painter!.fontFamily(
      DETAIL,
      'content/layer_content/panel_right/variant_ss/scroll_desc/viewport/content/text_desc',
    );
    positionNative(title, box);
    const name = element('span', '', set.name);
    name.style.fontSize = `${large ? Math.min(48, Math.max(28, box[2] / Math.max(7, [...set.name].length))) : Math.min(24, box[2] / Math.max(7, [...set.name].length))}px`;
    title.append(name);
    if (large) {
      const label = element('small', 'native-catalog-generated-label', '补建详情');
      label.title = '由官方回顾资料与原版界面模板补建';
      title.append(label);
    }
    return title;
  }
  private supplementBackground(set: StorySet): void {
    const hero = element('div', 'native-catalog-generated-hero');
    positionNative(hero, [0, 0, this.width * 0.72, this.height]);
    const art = set.generated?.coverUrl && this.images[`reader-cover:${set.group}`];
    if (art) {
      const ambient = nativeImage(art.image.url),
        image = nativeImage(art.image.url);
      ambient.className = 'native-catalog-generated-ambient';
      image.className = 'native-catalog-generated-cover';
      hero.append(ambient, image);
    } else {
      const placeholder = element('div', 'native-catalog-generated-placeholder');
      placeholder.append(
        element('span', '', 'RHODES ISLAND'),
        element('strong', '', 'STORY ARCHIVE'),
        element('small', '', '本章封面暂不可用'),
      );
      hero.append(placeholder);
    }
    this.background.append(hero);
    if (!this.entering && this.chapterSwitch)
      this.motion?.add(
        hero,
        this.painter!.prefab(DETAIL).nodes[''].animations!.switchAnimation.name,
        'layer_bkg',
      );
  }
  private pictureArt(file: ImageFile): NativeArt {
    return {
      image: { ...file, pixels: true },
      sprite: {
        rect: file,
        textureRect: file,
        textureRectOffset: { x: 0, y: 0 },
        pivot: { x: 0.5, y: 0.5 },
      },
    };
  }
  private selectedDisplay(): GalleryDisplay {
    return this.data!.galleries[this.state.set!].find((d) => d.id === this.state.display)!;
  }
  private gallerySets(): StorySet[] {
    const owner = this.owner(this.state.set!);
    return (owner?.locations ?? [])
      .filter(
        (n) => n.kind === 0 && n.set && this.data!.galleries[n.set]?.some((d) => d.pictures.length),
      )
      .map((n) => this.data!.sets[n.set!]);
  }
  private gallery(): void {
    const name = 'cg_gallery_collection_state',
      painter = this.painter!,
      prefab = painter.prefab(name),
      size: [number, number] = [this.width, this.height],
      sets = this.gallerySets(),
      owner = this.owner(this.state.set!)!,
      generation = this.generation,
      signal = this.controller!.signal;
    const base = 'container_panel',
      ui = `${base}/panel_ui`,
      header = `${ui}/panel_right_up`,
      identity = `${header}/group_storyline`,
      countPath = `${header}/group_cg_num/text_num`;
    this.background.append(painter.graphics(name, `${base}/panel_bg/black`, size));
    painter.withLayout(
      name,
      {},
      () => this.background.append(painter.graphics(name, `${base}/panel_bg/group_glass`, size)),
      size,
    );
    const particleSlot = element('div', 'native-catalog-layer');
    this.background.append(particleSlot);
    this.afterPaint.push(() => {
      if (this.galleryParticles) {
        particleSlot.append(this.galleryParticles.canvas);
        this.galleryParticles.start(this.width, this.height);
      }
    });
    this.background.append(painter.graphics(name, `${base}/panel_bg/mask`, size));
    const viewport = element('div', 'native-catalog-gallery'),
      content = element('div', 'native-catalog-gallery-track');
    this.scroll = viewport;
    viewport.append(content);
    this.canvas.append(viewport);
    content.style.height = `${this.height}px`;
    const head = painter.prefab('cg_gallery_collection_display_head'),
      column = painter.prefab('cg_gallery_collection_display_column'),
      itemName = 'cg_gallery_collection_display_item',
      item = painter.prefab(itemName),
      small = column.nodes[''].dimensions!.itemSize,
      spacing = Number(column.nodes.offset.settings!.spacing),
      gap = Number(
        prefab.nodes[`${base}/panel_cg/scroll_display_group/viewport/content`].settings!.spacing,
      ),
      scrollRect = nativeRect(prefab, `${base}/panel_cg/scroll_display_group/viewport`, size),
      top = scrollRect[1] + (scrollRect[3] - head.size[1]) / 2 - head.nodes[''].position.y;
    type GalleryRow = {
      x: number;
      set: string;
      button: HTMLElement;
      display: GalleryDisplay;
      size: [number, number];
      drawn: boolean;
    };
    const columns: {
        node: HTMLElement;
        reflection: HTMLElement;
        x: number;
        width: number;
        kind: string;
        rows: GalleryRow[];
        mounted: boolean;
        dirty: boolean;
        used: number;
      }[] = [],
      ranges: {
        set: StorySet;
        x: number;
        end: number;
        center: number;
        rows: GalleryRow[];
      }[] = [];
    let x = (this.width - head.size[0]) / 2;
    for (const set of sets) {
      const start = x,
        displays = this.data!.galleries[set.id].filter((d) => d.pictures.length),
        range = {
          set,
          x: start,
          end: start,
          center: start + head.size[0] / 2,
          rows: [] as (typeof ranges)[number]['rows'],
        };
      for (let at = 0; at < displays.length;) {
        const first = at === 0,
          width = first ? head.size[0] : column.size[0],
          group = element('div', 'native-catalog-gallery-column'),
          reflection = element('div', 'native-catalog-gallery-reflection');
        positionNative(group, [x, top, width, head.size[1]]);
        positionNative(reflection, [x, top + head.size[1] * 2 + 40, width, head.size[1]]);
        group.hidden = reflection.hidden = true;
        reflection.setAttribute('aria-hidden', 'true');
        const galleryColumn = {
          node: group,
          reflection,
          x,
          width,
          kind: first
            ? 'cg_gallery_collection_display_head'
            : 'cg_gallery_collection_display_column',
          rows: [] as GalleryRow[],
          mounted: false,
          dirty: false,
          used: 0,
        };
        columns.push(galleryColumn);
        for (let row = 0; row < (first ? 1 : 3) && at < displays.length; row++, at++) {
          const display = displays[at],
            box: [number, number] = first ? head.size : [small.x, small.y],
            button = this.button(
              display.name,
              [0, first ? 0 : row * (small.y + spacing), ...box],
              () => {
                if (button.dataset.failed) {
                  retryPicture(display.pictures[0].id);
                  return;
                }
                this.state.set = set.id;
                this.state.display = display.id;
                this.state.picture = 0;
                this.change('inspect', set.id);
              },
            );
          button.classList.add('native-catalog-gallery-image');
          button.dataset.picture = display.pictures[0].id;
          button.setAttribute('aria-busy', 'true');
          group.append(button);
          const entry = { x, set: set.id, button, display, size: box, drawn: false };
          range.rows.push(entry);
          galleryColumn.rows.push(entry);
        }
        x += width + gap;
      }
      range.end = x - gap;
      ranges.push(range);
    }
    const contentWidth = x - gap + (this.width - columns.at(-1)!.width) / 2;
    content.style.width = `${contentWidth}px`;
    const current = ranges.find((r) => r.set.id === this.state.set)!;
    // horizontal belongs to the whole storyline, rather than resetting at every chapter.
    viewport.scrollLeft = this.state.horizontal || current.center - this.width / 2;
    if (this.galleryFocus) {
      const row = current.rows.find((row) => row.display.id === this.galleryFocus);
      if (row) viewport.scrollLeft = row.x + row.size[0] / 2 - this.width / 2;
      this.galleryFocus = undefined;
    }
    const controls = catalogScroll(
      viewport,
      'x',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy,
      [viewport],
      prefab.nodes[`${base}/panel_cg/scroll_display_group`].scroll,
      () => ({ viewport: Math.round(this.width), content: Math.round(contentWidth) }),
      () => scroll(),
    );
    const footer = element('div', 'native-catalog-gallery-footer');
    this.canvas.append(painter.graphics(name, `${ui}/panel_chapter_title/mask`, size), footer);
    positionNative(footer, [0, this.height - 128, this.width, 128]);
    let selected = sets.findIndex((s) => s.id === this.state.set),
      titlePosition = selected,
      titleFrame = 0;
    const titleViews = sets.map((set, index) => {
      const button = element('span', 'native-catalog-layer');
      let apply: (time: number) => void = () => {};
      const binding = painter.prefab('cg_gallery_collection_line_item').nodes[''].animations!
        .positionAnimation;
      apply = painter.capturePose(
        'cg_gallery_collection_line_item',
        binding.name,
        2 + index - selected,
        () => {
          button.append(
            painter.image(
              'cg_gallery_collection_line_item',
              'offset/img_title',
              this.images[set.title],
              [this.width, 128],
            ),
          );
        },
        `${binding.path}/`,
      );
      const hit = element('button', 'native-catalog-hit');
      hit.type = 'button';
      hit.setAttribute('aria-label', `查看${set.name}回想`);
      // Only the visible title is clickable; the full-width animation wrapper is passive.
      hit.onclick = () =>
        controls.scrollTo(
          ranges[index].center - this.width / 2,
          Number(prefab.settings.locateDuration) * 1000,
        );
      footer.append(button, hit);
      return { button, hit, apply, binding };
    });
    const drawTitles = () =>
      titleViews.forEach((view, index) => {
        const distance = index - titlePosition,
          time = Math.max(0, Math.min(4, 2 + distance));
        const hidden = Math.abs(distance) >= 2;
        if (view.button.hidden !== hidden) view.button.hidden = hidden;
        const hitHidden = Math.abs(distance) > 1.01;
        if (view.hit.hidden !== hitHidden) view.hit.hidden = hitHidden;
        if (hidden) return;
        view.apply(time);
        const shift = painter.sample(view.binding.name, '', 'm_AnchoredPosition.x', time),
          scale = painter.sample(view.binding.name, '', 'scale.x', time);
        positionNative(view.hit, [
          this.width / 2 + shift - 128 * scale,
          64 - 64 * scale,
          256 * scale,
          128 * scale,
        ]);
      });
    const selectTitle = (index: number) => {
      if (index === selected) return;
      selected = index;
      this.state.set = sets[index].id;
      cancelAnimationFrame(titleFrame);
      const from = titlePosition,
        began = performance.now(),
        duration = Number(prefab.settings.locateDuration) * 1000;
      const tick = (now: number) => {
        if (!footer.isConnected || signal.aborted) return;
        const t = matchMedia('(prefers-reduced-motion: reduce)').matches
          ? 1
          : Math.min(1, (now - began) / duration);
        titlePosition = from + (index - from) * (1 - Math.pow(1 - t, 4));
        drawTitles();
        if (t < 1) titleFrame = requestAnimationFrame(tick);
      };
      tick(began);
    };
    const rows = ranges.flatMap((range) => range.rows);
    const active = new Map<string, AbortController>();
    let metadata: { ids: string[]; controller: AbortController } | undefined;
    const failures = new Map<string, { attempts: number; retryAt: number }>();
    const loadingLabels = new Map<string, string>();
    let wanted = new Set<string>();
    let columnClock = 0;
    let loadTimer: ReturnType<typeof setTimeout> | undefined;
    let scheduledAt = Infinity;
    const idOf = (row: GalleryRow) => row.display.pictures[0].id;
    const previewSize = (row: GalleryRow) =>
      row.size[0] * this.scale * Math.min(devicePixelRatio || 1, 2) > 480 ? 960 : 480;
    const prepared = (row: GalleryRow) =>
      !!this.galleryPreviews[idOf(row)] &&
      (this.galleryPreviewSizes[idOf(row)] ?? 0) >= previewSize(row);
    const ready = (row: GalleryRow) => {
      const file = this.galleryPreviews[idOf(row)];
      return prepared(row) && catalogImageReady(file.url, true);
    };
    const showLoading = (row: GalleryRow) => {
      if (row.drawn || row.button.dataset.failed || !row.button.isConnected) return;
      let label = row.button.querySelector<HTMLElement>('.native-catalog-gallery-message');
      if (!label) {
        label = element('span', 'native-catalog-gallery-message');
        row.button.append(label);
      }
      const text = loadingLabels.get(idOf(row)) ?? '准备图片…';
      if (label.textContent !== text) label.textContent = text;
    };
    const loading = (ids: string[], text: string) => {
      const selected = new Set(ids);
      for (const id of ids) loadingLabels.set(id, text);
      for (const row of rows) if (selected.has(idOf(row))) showLoading(row);
    };
    const draw = () => {
      const left = viewport.scrollLeft - this.width / 2,
        right = left + this.width * 2;
      for (const c of columns) {
        const mounted = c.x + c.width >= left && c.x <= right;
        if (!mounted) {
          if (!c.mounted) continue;
          c.node.hidden = c.reflection.hidden = true;
          c.mounted = false;
          if (!c.rows.some((row) => row.drawn)) {
            c.node.remove();
            c.reflection.remove();
          }
          continue;
        }
        c.used = ++columnClock;
        if (!c.mounted) {
          if (c.node.parentElement !== content) content.append(c.node, c.reflection);
          c.node.hidden = c.reflection.hidden = false;
          c.mounted = true;
        }
        for (const row of c.rows) {
          if (row.drawn) continue;
          const id = idOf(row),
            failed = (failures.get(id)?.attempts ?? 0) >= 2;
          if (failed && !row.button.dataset.failed) {
            row.button.dataset.failed = 'true';
            row.button.setAttribute('aria-busy', 'false');
            row.button.replaceChildren(
              element('span', 'native-catalog-gallery-message', '加载失败，点击重试'),
            );
          } else if (!failed && row.button.dataset.failed) {
            delete row.button.dataset.failed;
            row.button.replaceChildren();
            row.button.setAttribute('aria-busy', 'true');
          }
          if (!ready(row)) {
            showLoading(row);
            continue;
          }
          const file = this.galleryPreviews[id];
          row.button.replaceChildren();
          delete row.button.dataset.failed;
          row.drawn = true;
          row.button.dataset.ready = '';
          row.button.setAttribute('aria-busy', 'false');
          c.dirty = true;
          item.nodes.group_more.active = item.nodes.group_num.active =
            row.display.pictures.length > 1;
          painter.withLayout(
            itemName,
            { 'group_num/text_num': String(row.display.pictures.length) },
            () => {
              row.button.append(
                painter.image(itemName, 'panel_image/img_cg', this.pictureArt(file), row.size),
                painter.graphics(
                  itemName,
                  '',
                  row.size,
                  (path) => !path.startsWith('panel_image') && !path.startsWith('collect_icon'),
                ),
              );
              if (row.display.pictures.length > 1)
                row.button.append(
                  painter.text(
                    itemName,
                    'group_num/text_num',
                    String(row.display.pictures.length),
                    row.size,
                  ),
                );
            },
            row.size,
          );
        }
        if (c.dirty) {
          releaseCatalogImages(c.reflection);
          c.reflection.replaceChildren(...[...c.node.children].map(cloneCatalogArt));
          c.reflection.querySelectorAll('button').forEach((b) => {
            b.tabIndex = -1;
            b.removeAttribute('aria-label');
          });
          c.dirty = false;
        }
      }
      // Keep a small recent set of fully built columns for direction reversals.
      // Repeatedly destroying/rebuilding their authored art caused drag hitches.
      const retained = columns.filter((c) => c.rows.some((row) => row.drawn));
      let count = retained.length;
      const limit = Math.max(8, retained.filter((c) => c.mounted).length);
      for (const c of retained.filter((c) => !c.mounted).sort((a, b) => a.used - b.used)) {
        if (count <= limit) break;
        count--;
        releaseCatalogImages(c.node);
        releaseCatalogImages(c.reflection);
        c.reflection.replaceChildren();
        for (const row of c.rows) {
          row.button.replaceChildren();
          delete row.button.dataset.ready;
          row.drawn = false;
        }
        c.dirty = true;
        c.node.remove();
        c.reflection.remove();
      }
    };
    const priorities = () => {
      const left = viewport.scrollLeft,
        right = left + this.width,
        center = (left + right) / 2;
      const visible = (row: GalleryRow) => row.x + row.size[0] > left && row.x < right;

      return rows
        .filter(
          (row) =>
            visible(row) ||
            (row.x + row.size[0] > left - this.width / 2 && row.x < right + this.width / 2),
        )
        .sort(
          (a, b) =>
            Number(visible(b)) - Number(visible(a)) ||
            Math.abs(a.x + a.size[0] / 2 - center) - Math.abs(b.x + b.size[0] / 2 - center),
        );
    };
    const schedule = (delay = 0) => {
      if (signal.aborted) return;
      const at = performance.now() + delay;
      if (loadTimer !== undefined && scheduledAt <= at) return;
      clearTimeout(loadTimer);
      scheduledAt = at;
      loadTimer = setTimeout(() => {
        loadTimer = undefined;
        scheduledAt = Infinity;
        pump();
      }, delay);
    };
    const updateWanted = () => {
      const candidates = priorities(),
        next = new Set(candidates.map(idOf));
      for (const id of next) if (!wanted.has(id)) failures.delete(id);
      wanted = next;
      this.galleryWanted = next;
      for (const [id, controller] of active) if (!wanted.has(id)) controller.abort();
      if (metadata && !metadata.ids.some((id) => wanted.has(id))) metadata.controller.abort();
      return candidates;
    };
    const eligible = (row: GalleryRow) => {
      const failure = failures.get(idOf(row));
      return !failure || (failure.attempts < 2 && performance.now() >= failure.retryAt);
    };
    const failed = (ids: string[]) => {
      for (const id of ids)
        failures.set(id, {
          attempts: (failures.get(id)?.attempts ?? 0) + 1,
          retryAt: performance.now() + 600,
        });
      draw();
    };
    const pump = () => {
      if (signal.aborted || generation !== this.generation) return;
      const candidates = updateWanted();
      // Cancellation can leave an already decoded bitmap in the shared cache.
      // Reattach it after a direction reversal even if no new decode is needed.
      if (candidates.some((row) => !row.drawn && ready(row))) draw();
      // Prepare several same-size cards together, so they share bundle parsing
      // and one operation/poll round-trip. Decode separately in viewport order.
      if (!metadata) {
        const missing = candidates.filter((row) => !prepared(row) && eligible(row));
        const first = missing[0];
        if (first) {
          const size = previewSize(first);
          const ids = [
            ...new Set(
              missing.filter((row) => row.set === first.set && previewSize(row) === size).map(idOf),
            ),
          ].slice(0, failures.has(idOf(first)) ? 1 : 4);
          const task = { ids, controller: new AbortController() };
          metadata = task;
          loading(ids, '准备资源…');
          void this.prepareGallery(
            first.set,
            ids,
            true,
            task.controller.signal,
            false,
            false,
            size,
            (state) => {
              const transfer = state.transfers;
              const text = transfer?.activeDownloads
                ? `下载资源 ${(transfer.downloadedBytes / 1048576).toFixed(1)} MB\n${transferSpeed(transfer.bytesPerSecond)}`
                : state.phase === 'download' || state.phase === 'verify'
                  ? '校验资源…'
                  : '准备图片…';
              loading(ids, text);
            },
          )
            .catch(() => {
              if (!task.controller.signal.aborted && !signal.aborted) failed(ids);
            })
            .finally(() => {
              if (metadata === task) metadata = undefined;
              if (!signal.aborted) schedule();
            });
        }
      }
      for (const row of candidates) {
        if (active.size >= 2) break;
        const id = idOf(row);
        if (active.has(id) || !prepared(row) || ready(row) || !eligible(row)) continue;
        const controller = new AbortController();
        active.set(id, controller);
        loading([id], '显示图片…');
        row.button.dataset.preparing = '';
        void (async () => {
          const taskSignal = controller.signal;
          taskSignal.throwIfAborted();
          const image = nativeImage(this.galleryPreviews[id].url, true);
          const release = () => releaseCatalogImages(image);
          taskSignal.addEventListener('abort', release, { once: true });
          try {
            await image.decode();
            taskSignal.throwIfAborted();
            failures.delete(id);
            draw();
          } finally {
            taskSignal.removeEventListener('abort', release);
            release();
          }
        })()
          .catch(() => {
            if (!controller.signal.aborted && !signal.aborted) failed([id]);
          })
          .finally(() => {
            active.delete(id);
            delete row.button.dataset.preparing;
            if (!signal.aborted) schedule();
          });
      }
      if (!active.size && !metadata) {
        const retry = candidates
          .map((row) => failures.get(idOf(row)))
          .filter((f) => f && f.attempts < 2);
        if (retry.length)
          schedule(Math.max(0, Math.min(...retry.map((f) => f!.retryAt)) - performance.now()));
      }
    };
    const retryPicture = (id: string) => {
      failures.delete(id);
      draw();
      clearTimeout(loadTimer);
      loadTimer = undefined;
      schedule(0);
    };
    const loadVisible = () => {
      updateWanted();
      schedule();
    };
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(loadTimer);
        metadata?.controller.abort();
        for (const controller of active.values()) controller.abort();
        cancelAnimationFrame(titleFrame);
      },
      { once: true },
    );
    const scroll = () => {
      if (!this.current(viewport)) return;
      this.state.horizontal = viewport.scrollLeft;
      draw();
      const center = viewport.scrollLeft + this.width / 2;
      const located = Math.max(
        0,
        ranges.findLastIndex((r) => r.center <= center + 1),
      );
      selectTitle(located);
      for (const c of columns) {
        if (c.node.hidden) continue;
        const t =
          1 -
          Math.min(
            1,
            Math.abs(c.x + c.width / 2 - center) /
              Number(painter.prefab(c.kind).settings.offsetMapDistance),
          );
        const offset = painter.sample('display_offset', 'offset', 'm_AnchoredPosition.y', t);
        c.node.style.transform = `translateY(${-offset}px)`;
        c.reflection.style.transform = `translateY(${offset}px) scaleY(-1)`;
        c.reflection.style.opacity = String(
          painter.sample('display_offset', 'reflection', 'm_Alpha', t),
        );
      }
      loadVisible();
    };
    let scrollFrame = 0;
    viewport.onscroll = () => {
      // The drag/physics callback already updated the card poses in this frame.
      // Defer only external scrolling (keyboard, browser or restored position).
      if (viewport.scrollLeft === this.state.horizontal) return;
      if (!scrollFrame)
        scrollFrame = requestAnimationFrame(() => {
          scrollFrame = 0;
          scroll();
        });
    };
    signal.addEventListener('abort', () => cancelAnimationFrame(scrollFrame), { once: true });
    prefab.nodes[`${identity}/sub_title_mainline`].active = owner.id === 'mainLine';
    prefab.nodes[`${identity}/sub_title_other`].active = owner.id !== 'mainLine';
    const texts = {
      [countPath]: String(
        sets.reduce(
          (sum, set) =>
            sum +
            this.data!.galleries[set.id].reduce(
              (count, display) => count + display.pictures.length,
              0,
            ),
          0,
        ),
      ),
      [`${identity}/text_title`]: owner.name,
      [`${identity}/sub_title_mainline/text`]: '主题曲',
    };
    const heading = element('div', 'native-catalog-layer');
    painter.withLayout(
      name,
      texts,
      () => {
        heading.append(
          painter.graphics(
            name,
            header,
            size,
            (path) => path !== `${identity}/icon` && !path.endsWith('/image_abbr'),
          ),
          painter.image(name, `${identity}/icon`, this.images[owner.icon], size),
        );
        if (owner.abbr)
          heading.append(
            painter.image(
              name,
              `${identity}/sub_title_other/image_abbr`,
              this.images[owner.abbr],
              size,
            ),
          );
        for (const [path, text] of Object.entries(texts))
          heading.append(painter.text(name, path, text, size));
      },
      size,
    );
    this.toolbar.append(heading);
    draw();
    drawTitles();
    this.afterPaint.push(() => {
      scroll();
    });
    if (this.entering) {
      this.motion!.add(viewport, 'panel_in', 'panel_cg');
      this.motion!.add(heading, 'panel_in', 'panel_ui/panel_right_up');
      this.motion!.add(footer, 'panel_in', 'panel_ui/panel_chapter_title/group_btn');
    }
  }

  private inspect(): void {
    const display = this.selectedDisplay(),
      pictures = display.pictures,
      index = this.state.picture ?? 0,
      file = this.pictures[pictures[index].id],
      name = 'cg_gallery_inspect_state',
      prefab = this.painter!.prefab(name),
      size: [number, number] = [this.width, this.height];
    const viewport = element('div', 'native-catalog-cg-image'),
      image = nativeImage(file.url, true);
    image.alt = display.name;
    image.draggable = false;
    viewport.append(image);
    this.canvas.append(viewport);
    if (this.inspectSwitch)
      this.motion!.add(
        viewport,
        this.inspectForward ? 'panel_cg_show' : 'panel_cg_hide',
        'image_view',
        { reverse: !this.inspectForward },
      );
    const sequence = this.gallerySets().flatMap((set) =>
      this.data!.galleries[set.id].flatMap((d) =>
        d.pictures.map((_, i) => ({ set: set.id, display: d.id, picture: i })),
      ),
    );
    const position = sequence.findIndex((s) => s.display === display.id && s.picture === index);
    const adjacent = sequence[position + (this.inspectForward ? 1 : -1)];
    if (adjacent)
      this.afterPaint.push(() => {
        const controller = new AbortController();
        this.galleryWarmController?.abort();
        this.galleryWarmController = controller;
        const timer = setTimeout(() => {
          void (async () => {
            const id = this.data!.galleries[adjacent.set].find((d) => d.id === adjacent.display)!
              .pictures[adjacent.picture].id;
            if (!this.pictures[id])
              await this.prepareGallery(adjacent.set, [id], false, controller.signal, false, true);
            controller.signal.throwIfAborted();
            const image = nativeImage(this.pictures[id].url, true);
            const release = () => releaseCatalogImages(image);
            controller.signal.addEventListener('abort', release, { once: true });
            try {
              await image.decode();
            } finally {
              controller.signal.removeEventListener('abort', release);
              release();
            }
          })().catch((error) => {
            if (!controller.signal.aborted) console.warn('Gallery preload:', error);
          });
        }, 350);
        controller.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });
      });
    const change = (direction: number) => {
      if (this.navigationBusy || this.inspectorAnimating) return;
      const next = sequence[position + direction];
      if (!next) return;
      this.inspectForward = direction > 0;
      this.state.set = next.set;
      this.state.display = next.display;
      this.state.picture = next.picture;
      void this.navigate();
    };
    for (const [side, step] of [
      ['left', -1],
      ['right', 1],
    ] as const) {
      if (!sequence[position + step]) continue;
      const path = `container/panel_ui/group_arrow/btn_${side}`;
      const arrow = this.authoredButton(name, path, '', step < 0 ? '上一张' : '下一张', () =>
        change(step),
      );
      arrow.classList.add(`native-catalog-inspect-${step < 0 ? 'previous' : 'next'}`);
      this.toolbar.append(arrow);
    }
    const toolbar = this.toolbar,
      caption = element('div', 'native-catalog-layer'),
      detail = 'container/panel_ui/group_detail',
      desc = `${detail}/container_desc`,
      info = `${detail}/container_info`,
      chapter = `${info}/chapter_info`;
    const story = display.story
      ? this.catalog.stories.find(
          (s) => s.id === display.story || s.id === display.story!.replace(/^obt\//, ''),
        )
      : undefined;
    prefab.nodes[info].active = !!story;
    prefab.nodes[`${desc}/part_cg_num`].active = pictures.length > 1;
    const texts: Record<string, string> = {
      [`${desc}/text_title`]: display.name,
      [`${desc}/text_desc`]: display.description,
      [`${desc}/part_cg_num/container/panel_num/panel_num`]: String(index + 1),
      [`${desc}/part_cg_num/container/panel_num/panel_limit`]: String(pictures.length),
    };
    if (story) {
      texts[`${chapter}/container/vertical_layout/text_code`] = story.code ?? '';
      texts[`${chapter}/container/vertical_layout/group_title/text_title`] =
        story.title ?? story.label;
      texts[`${chapter}/container/vertical_layout/group_title/group_position_tag/text_tag`] =
        story.tag ?? '';
    }
    this.painter!.withLayout(
      name,
      texts,
      () => {
        caption.append(
          this.painter!.graphics(
            name,
            detail,
            size,
            (path) => path !== `${info}/chapter_logo/img_logo`,
          ),
        );
        if (story)
          caption.append(
            this.painter!.image(
              name,
              `${info}/chapter_logo/img_logo`,
              this.images[this.data!.sets[this.state.set!].title],
              size,
            ),
          );
        for (const [path, value] of Object.entries(texts))
          caption.append(this.painter!.text(name, path, value, size));
        if (story) {
          const button = this.button('前往对应剧情', [0, 0, 0, 0], () => {
            this.openGroup(this.data!.sets[this.state.set!].group, story.id);
          });
          // The inspector scales/translates the entire detail group. Its hit
          // target must use the same transform chain as the visible graphics.
          placeAuthored(button, this.painter!.prefab(name), `${chapter}/hotspot`, size);
          caption.append(button);
        }
      },
      size,
    );
    const mask = this.painter!.graphics(name, 'container/panel_ui/group_mask', size);
    this.canvas.append(mask, caption);
    let hidden = this.entering ? false : this.inspectControlsHidden;
    let uiTime = hidden ? this.painter!.layout.animations.panel_ui_switch.length : 0,
      uiFrame = 0;
    const applyUI = () => {
      const sample = (path: string, property: string) =>
        this.painter!.sample('panel_ui_switch', path, property, uiTime);
      caption.style.opacity = String(sample(detail, 'm_Alpha'));
      caption.style.transform = `translateY(${-sample(detail, 'm_AnchoredPosition.y')}px)`;
      mask.style.opacity = String(sample('container/panel_ui/group_mask', 'm_Alpha'));
      toolbar.style.opacity = String(sample('container/panel_ui/group_arrow', 'm_Alpha'));
      caption.inert = hidden;
    };
    const switchUI = (next: boolean) => {
      if (this.navigationBusy || this.inspectorAnimating) return;
      this.inspectorAnimating = true;
      hidden = next;
      this.inspectControlsHidden = hidden;
      cancelAnimationFrame(uiFrame);
      caption.hidden = mask.hidden = false;
      toolbar.style.visibility = '';
      const duration = this.painter!.layout.animations.panel_ui_switch.length,
        from = uiTime,
        to = hidden ? duration : 0,
        began = performance.now(),
        generation = this.generation;
      const tick = (now: number) => {
        if (generation !== this.generation || !caption.isConnected) return;
        const t = matchMedia('(prefers-reduced-motion: reduce)').matches
          ? 1
          : Math.min(1, (now - began) / (Math.abs(to - from) * 1000 || 1));
        uiTime = from + (to - from) * t;
        applyUI();
        if (t < 1) uiFrame = requestAnimationFrame(tick);
        else {
          caption.hidden = mask.hidden = hidden;
          toolbar.style.visibility = hidden ? 'hidden' : '';
          this.inspectorAnimating = false;
        }
      };
      tick(began);
    };
    caption.hidden = hidden;
    mask.hidden = hidden;
    this.inspectControlsHidden = hidden;
    this.afterPaint.push(() => {
      toolbar.style.visibility = hidden ? 'hidden' : '';
      this.inspectorAnimating = false;
      applyUI();
    });
    const control = catalogImageZoom(
      viewport,
      image,
      file.width,
      file.height,
      this.width,
      () => this.rotated,
      () => this.scale,
      () => switchUI(!hidden),
      this.savedImagePose?.id === file.url ? this.savedImagePose.pose : undefined,
      this.height,
      (direction) => {
        if (!this.navigationBusy) change(direction);
      },
    );
    this.afterPaint.push(() => {
      this.imageControl = { id: file.url, snapshot: control.snapshot };
      this.showInspectorControls = () => switchUI(false);
    });
  }
  private stories(): void {
    const group = this.catalog.groups?.find((group) => group.id === this.state.group);
    if (!group) throw Error('剧情章节不存在');
    const review = this.data!.reviews[group.id];
    if (!review) throw Error('本章节没有剧情回顾配置');
    // The shared catalog also includes playable entry movies and other official
    // story triggers absent from the review table. Review data supplies artwork
    // and summaries, not a second whitelist of chapter contents.
    const stories = group.stories;
    if (!stories.length) throw Error('本章节没有可播放的剧情');
    const page = review.kind === 2 ? 'mini_review_detail_state' : 'activity_review_detail_state';
    const size: [number, number] = [this.width, this.height];
    const fallback = this.state.set && this.detailSet(this.state.set)?.background;
    const image =
      this.images[review.image ?? ''] ??
      (review.kind === 3 && fallback ? this.images[fallback] : undefined);
    this.painter!.withPrefab(
      page,
      (prefab) => {
        const background =
          prefab.nodes[
            prefab.nodes[''].bindings![review.kind === 2 ? 'chapterBg' : 'chapterImage']
          ];
        if (image && review.kind !== 2) {
          background.graphic = image;
          delete background.solid;
        }
        if (review.kind === 2 && /^[\da-f]{6}$/i.test(review.color ?? '')) {
          const color = review.color!;
          background.color = {
            r: parseInt(color.slice(0, 2), 16) / 255,
            g: parseInt(color.slice(2, 4), 16) / 255,
            b: parseInt(color.slice(4, 6), 16) / 255,
            a: 1,
          };
        }
      },
      (prefab) => {
        const path = prefab.nodes[''].bindings![review.kind === 2 ? 'chapterBg' : 'chapterImage'];
        const layer = element('div', 'native-catalog-layer');
        if (review.kind !== 2) layer.append(this.painter!.graphics(page, 'full_screen_bkg', size));
        layer.append(this.painter!.graphics(page, path, size));
        if (review.kind !== 2) layer.classList.add('native-review-backdrop');
        this.background.append(layer, this.painter!.graphics(page, 'ftg_dark_corner', size));
      },
    );
    const list = renderNativeStoryList({
      painter: this.painter!,
      review,
      stories,
      images: this.images,
      summaries: this.summaries,
      reading: this.reading,
      size,
      position: this.state.storyScroll ?? 0,
      rotated: () => this.rotated,
      scale: () => this.scale,
      enabled: () => !this.navigationBusy && !this.displayedPage.inert,
      onScroll: (position) => {
        if (this.current(list.root)) this.state.storyScroll = position;
      },
      onPlay: (id) => {
        if (!this.current(list.root)) return;
        this.state.story = id;
        this.state = this.snapshot();
        this.openGroup(group.id, id);
      },
    });
    this.scroll = list.viewport;
    this.canvas.append(list.root);
    this.afterPaint.push(list.ready);
  }
  private collaborations(): void {
    const content = element('div', 'native-catalog-collaborations');
    catalogScroll(
      content,
      'y',
      () => this.rotated,
      () => this.scale,
      () => !this.navigationBusy,
    );
    const listed = new Set(this.data!.collaborations.flatMap((c) => c.groups));
    const extra = Object.values(this.generatedDetails)
      .filter((s) => !listed.has(s.group))
      .map((s) => s.group);
    const collections = [
      ...this.data!.collaborations,
      ...(extra.length ? [{ name: '其他章节', groups: extra }] : []),
    ];
    for (const collection of collections) {
      const groups = collection.groups
        .map((id) => this.catalog.groups?.find((group) => group.id === id))
        .filter((group) => group !== undefined);
      if (!groups.length) continue;
      const section = element('section', '');
      section.append(element('h2', '', collection.name));
      for (const group of groups) {
        const button = element('button', 'ark-action', group.name);
        button.type = 'button';
        button.onclick = () => this.openDetail(group.id);
        section.append(button);
      }
      content.append(section);
    }
    this.canvas.append(content);
  }
}
