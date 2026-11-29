import { setControlLabel } from './control-label';
import { isWeb, isMobile } from '../app/platform';
import { mobileScreen } from '../app/mobile-screen';

/** Display orientation is independent of the story's authored camera. */
export class StageFullscreen {
  private pending = false;
  private revision = 0;
  private mobileSession = false;
  private mobilePlaying = false;
  private layout = '';
  constructor(
    private surface: HTMLElement,
    private button: HTMLButtonElement,
    private windowButton?: HTMLButtonElement,
  ) {
    button.onclick = () => void this.toggle();
    if (windowButton) windowButton.onclick = () => void this.toggleWindow();
    document.addEventListener('keydown', (event) => {
      if (
        event.key === 'F10' &&
        !event.shiftKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.metaKey &&
        document.body.classList.contains('playing') &&
        !document.body.classList.contains('resource-loading')
      ) {
        event.preventDefault();
        void this.toggleWindow();
      }
    });
    document.addEventListener('fullscreenchange', () => this.sync());
    window.addEventListener('arkreader-mobile-screen', () => this.sync());
    window.addEventListener('arkreader-mobile-viewport', () => this.sync());
    window.addEventListener('resize', () => this.sync(), { passive: true });
    window.visualViewport?.addEventListener('resize', () => this.sync(), { passive: true });
    window.visualViewport?.addEventListener('scroll', () => this.sync(), { passive: true });
    screen.orientation?.addEventListener('change', () => this.sync());
    new ResizeObserver(() => this.sync()).observe(this.surface.querySelector('.stage')!);
    document.body.classList.toggle('web-system-fullscreen', isWeb && isMobile && this.supported());
    this.sync();
  }
  get active(): boolean {
    return this.full() || this.surface.classList.contains('window-filled');
  }
  private full(): boolean {
    return (
      document.fullscreenElement === this.surface ||
      (this.mobileSession && document.fullscreenElement === document.documentElement)
    );
  }
  private supported(): boolean {
    const target = isWeb && isMobile ? document.documentElement : this.surface;
    return typeof target.requestFullscreen === 'function' && document.fullscreenEnabled !== false;
  }
  private fillWindow(value: boolean): void {
    this.surface.classList.toggle('window-filled', value);
    document.body.classList.toggle('window-filled', value);
  }
  /** Called before the first await in the user's Play/Continue click. */
  prepareMobile(): void {
    if (!isMobile) return;
    this.mobileSession = true;
    mobileScreen.enter('player');
  }
  enterMobile(): void {
    this.mobileSession = this.mobilePlaying = true;
    this.fillWindow(true);
    this.sync();
  }
  private sync(): void {
    const full = this.full();
    if (this.mobilePlaying) this.fillWindow(true);
    const viewport = window.visualViewport;
    const width = viewport?.width ?? innerWidth,
      height = viewport?.height ?? innerHeight;
    const rotated = isMobile && this.mobilePlaying && height > width + 1;
    this.surface.dataset.stageRotated = String(rotated);
    document.body.classList.toggle('mobile-landscape', rotated);
    this.surface.style.setProperty('--stage-screen-width', `${width}px`);
    this.surface.style.setProperty('--stage-screen-height', `${height}px`);
    this.surface.style.setProperty('--stage-screen-left', `${viewport?.offsetLeft ?? 0}px`);
    this.surface.style.setProperty('--stage-screen-top', `${viewport?.offsetTop ?? 0}px`);
    this.fitControls(rotated);
    const filled = this.surface.classList.contains('window-filled');
    setControlLabel(this.button, full ? '退出全屏' : '系统全屏');
    this.button.setAttribute('aria-pressed', String(full));
    this.button.disabled = this.pending || (isMobile && mobileScreen.pending);
    if (this.windowButton) {
      setControlLabel(this.windowButton, filled ? '退出窗口全屏' : '窗口全屏');
      this.windowButton.setAttribute('aria-pressed', String(filled));
      this.windowButton.disabled = this.pending;
    }
    const layout = `${full}/${filled}/${rotated}/${width}/${height}/${viewport?.offsetLeft}/${viewport?.offsetTop}`;
    if (layout !== this.layout) {
      this.layout = layout;
      this.surface.dispatchEvent(new Event('playback-screen-mode', { bubbles: true }));
    }
  }
  private fitControls(rotated: boolean): void {
    const stage = this.surface.querySelector<HTMLElement>('.stage')!,
      style = getComputedStyle(document.body),
      frame = this.surface.getBoundingClientRect(),
      picture = stage.getBoundingClientRect(),
      edges = ['top', 'right', 'bottom', 'left'] as const;
    const safe = edges.map((edge) =>
      isMobile && this.mobilePlaying
        ? Math.max(0, parseFloat(style.getPropertyValue(`--safe-${edge}`)) || 0)
        : 0,
    );
    const gaps = [
      picture.top - frame.top,
      frame.right - picture.right,
      frame.bottom - picture.bottom,
      picture.left - frame.left,
    ];
    edges.forEach((edge, index) => {
      const physical = rotated ? (index + 1) % 4 : index;
      this.surface.style.setProperty(`--screen-safe-${edge}`, `${safe[physical]}px`);
      const inset =
        picture.width && picture.height
          ? Math.max(0, safe[physical] - Math.max(0, gaps[physical]))
          : 0;
      stage.style.setProperty(`--stage-safe-${edge}`, `${inset}px`);
    });
  }
  private async requestSystem(): Promise<void> {
    if (this.pending) return;
    this.fillWindow(false);
    const revision = ++this.revision;
    const target = this.surface;
    this.pending = true;
    this.sync();
    try {
      if (this.supported()) {
        await target.requestFullscreen({ navigationUI: 'hide' });
      } else this.fillWindow(true);
    } catch {
      if (revision === this.revision) this.fillWindow(true);
    } finally {
      this.pending = false;
      if (revision !== this.revision) {
        if (document.fullscreenElement === target) await document.exitFullscreen().catch(() => {});
      }
      this.sync();
    }
  }
  private async toggle(): Promise<void> {
    if (this.pending) return;
    if (isWeb && isMobile) {
      this.mobileSession = true;
      mobileScreen.enter('player', false);
      await mobileScreen.toggle();
      this.sync();
    } else if (this.full()) await this.exit();
    else await this.requestSystem();
  }
  async toggleWindow(): Promise<void> {
    if (isMobile) return;
    if (this.pending) return;
    const filled = this.surface.classList.contains('window-filled'),
      revision = ++this.revision;
    this.pending = true;
    this.sync();
    try {
      if (this.full()) await document.exitFullscreen();
      if (revision === this.revision) this.fillWindow(!filled);
    } catch {
      /* Retain the previous display when the browser refuses a change. */
    } finally {
      this.pending = false;
      this.sync();
    }
  }
  async exit(): Promise<void> {
    ++this.revision;
    const full = this.full();
    this.mobileSession = this.mobilePlaying = false;
    this.fillWindow(false);
    this.sync();
    try {
      if (isMobile) await mobileScreen.leave('player');
      else if (full) await document.exitFullscreen();
    } catch {
      /* The browser may already have exited fullscreen. */
    }
    this.sync();
  }
}
