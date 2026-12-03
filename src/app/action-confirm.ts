import { loadWidgetProfile, NativePrompt } from '../player/native-widgets';
import './resume-prompt.css';
import { stagePoint } from '../player/stage-geometry';
import { fadeDialog, cancelUiMotion } from './ui-motion';

interface ConfirmOptions {
  signal?: AbortSignal;
  cancelLabel?: string;
  acceptGesture?: () => void;
}

class ActionConfirm {
  private dialog = document.createElement('dialog');
  private heading = document.createElement('h2');
  private detail = document.createElement('p');
  private confirm = document.createElement('button');
  private cancel = document.createElement('button');
  private resolve?: (accepted: boolean) => void;
  private ready = false;
  private busy = false;
  private generation = 0;
  private closing = false;
  private acceptGesture?: () => void;

  constructor() {
    this.dialog.id = 'action-confirm';
    this.heading.id = 'action-confirm-heading';
    this.detail.id = 'action-confirm-detail';
    this.confirm.id = 'action-confirm-accept';
    this.cancel.id = 'action-confirm-cancel';
    this.cancel.textContent = '取消';
    this.dialog.setAttribute('aria-labelledby', this.heading.id);
    this.dialog.setAttribute('aria-describedby', this.detail.id);
    this.confirm.onclick = () => {
      this.acceptGesture?.();
      void this.finish(true);
    };
    this.cancel.onclick = () => this.finish(false);
    this.dialog.addEventListener('cancel', (event) => {
      event.preventDefault();
      this.finish(false);
    });
    this.dialog.addEventListener('close', () => {
      if (!this.dialog.open) this.finish(false);
    });
    this.dialog.addEventListener('keydown', (event) => {
      if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
      event.preventDefault();
      (document.activeElement === this.confirm ? this.cancel : this.confirm).focus();
    });
    document.getElementById('app')!.append(this.dialog);
  }

  async ask(
    title: string,
    detail: string,
    action: string,
    options: ConfirmOptions,
  ): Promise<boolean> {
    if (this.busy || options.signal?.aborted) return false;
    this.busy = true;
    const generation = ++this.generation;
    const preparation = new AbortController();
    const deadline = setTimeout(() => preparation.abort(), 15000);
    const abort = () => {
      preparation.abort(options.signal?.reason);
      if (generation === this.generation) void this.finish(false, true);
    };
    options.signal?.addEventListener('abort', abort, { once: true });
    try {
      if (!this.ready) {
        const profile = await loadWidgetProfile(preparation.signal);
        if (generation !== this.generation || options.signal?.aborted) return false;
        const content = document.createElement('div');
        content.append(this.heading, this.detail);
        new NativePrompt(this.dialog, profile.dialogs.judge, content, this.confirm, this.cancel);
        const p = profile.dialogs.judge;
        const top = p.background.rect[1];
        const bottom = Math.max(
          p.controls.confirm.rect[1] + p.controls.confirm.rect[3],
          p.controls.cancel!.rect[1] + p.controls.cancel!.rect[3],
        );
        this.dialog.addEventListener('click', (event) => {
          if (event.target !== this.dialog) return;
          const point = stagePoint(this.dialog, event),
            y = (point.y * 1280) / point.width;
          if (point.x < 0 || point.x > point.width || y < top || y > bottom) this.finish(false);
        });
        this.ready = true;
      }
      clearTimeout(deadline);
      this.heading.textContent = title;
      this.acceptGesture = options.acceptGesture;
      this.detail.textContent = detail;
      this.confirm.querySelector('.native-prompt-button-label')!.textContent = action;
      this.cancel.querySelector('.native-prompt-button-label')!.textContent =
        options.cancelLabel ?? '取消';
      (document.fullscreenElement ?? document.getElementById('app')!).append(this.dialog);
      return await new Promise<boolean>((resolve) => {
        this.resolve = resolve;
        this.dialog.showModal();
        void fadeDialog(this.dialog, true, 0).then((shown) => {
          if (shown && generation === this.generation) this.cancel.focus();
        });
      });
    } finally {
      clearTimeout(deadline);
      options.signal?.removeEventListener('abort', abort);
      if (generation === this.generation) {
        this.busy = false;
        this.acceptGesture = undefined;
      }
    }
  }

  private async finish(accepted: boolean, immediate = false): Promise<void> {
    if (this.closing && !immediate) return;
    if (!this.resolve) return;
    this.closing = true;
    const generation = this.generation;
    if (immediate) cancelUiMotion(this.dialog);
    else if (this.dialog.open && !(await fadeDialog(this.dialog, false))) return;
    if (generation !== this.generation) return;
    const resolve = this.resolve;
    this.resolve = undefined;
    this.closing = false;
    if (this.dialog.open) this.dialog.close();
    resolve?.(accepted);
  }
}

let prompt: ActionConfirm | undefined;
export function confirmAction(
  title: string,
  detail: string,
  action = '确认',
  options: ConfirmOptions = {},
): Promise<boolean> {
  return (prompt ??= new ActionConfirm()).ask(title, detail, action, options).catch((error) => {
    if (options.signal?.aborted) return false;
    const notice = document.getElementById('resource-message');
    if (notice) {
      notice.textContent = '确认窗口加载失败，请稍后重试。';
      notice.classList.add('is-error');
      notice.hidden = false;
    }
    console.warn(error);
    return false;
  });
}
