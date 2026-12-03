import './ui-motion.css';

// UIBlurFloatPanel waits two frames for its background, then .16 s Linear.
export const dialogFadeMs = 160;
const active = new WeakMap<HTMLElement, () => void>();
const targets = new WeakMap<HTMLElement, boolean>();

/** Inline prompts use the same transition lifetime without becoming dialogs. */
export function setPromptVisible(element: HTMLElement, visible: boolean, immediate = false) {
  if (!immediate && targets.get(element) === visible) return;
  targets.set(element, visible);
  if (immediate) {
    cancelUiMotion(element);
    element.hidden = !visible;
    return;
  }
  if (visible) element.hidden = false;
  void fadeDialog(element, visible, visible ? 0 : undefined).then((completed) => {
    if (completed && !visible && targets.get(element) === visible) {
      element.hidden = true;
      cancelUiMotion(element);
    }
  });
}

export function cancelUiMotion(element: HTMLElement) {
  const cancel = active.get(element);
  active.delete(element);
  cancel?.();
  delete element.dataset.uiMotion;
  element.style.removeProperty('opacity');
  element.inert = false;
}

export function fadeDialog(element: HTMLElement, visible: boolean, from?: number) {
  return fadeUi(element, visible, dialogFadeMs, from, { frames: visible ? 2 : 0 });
}

export async function fadeUi(
  element: HTMLElement,
  visible: boolean,
  duration = dialogFadeMs,
  from?: number,
  options: { frames?: number; delay?: number; easing?: string } = {},
) {
  const opacity = from ?? Number(getComputedStyle(element).opacity);
  const backdrop = from ?? Number(getComputedStyle(element, '::backdrop').opacity);
  cancelUiMotion(element);
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  element.inert = true;
  element.style.opacity = String(opacity);
  element.dataset.uiMotion = visible ? 'enter' : 'exit';
  element.dataset.uiMotionWait = 'true';
  element.style.setProperty('--ui-motion-duration', (reduced ? 0 : duration) + 'ms');
  element.style.setProperty('--ui-motion-delay', (reduced ? 0 : (options.delay ?? 0)) + 'ms');
  element.style.setProperty('--ui-motion-easing', options.easing ?? 'linear');
  element.style.setProperty('--ui-backdrop-from', String(backdrop));
  return new Promise<boolean>((resolve) => {
    let frame = 0,
      animation: Animation | undefined,
      ended = false;
    const finish = (completed: boolean) => {
      if (ended) return;
      ended = true;
      cancelAnimationFrame(frame);
      if (active.get(element) === cancel) active.delete(element);
      if (completed) {
        element.style.opacity = visible ? '1' : '0';
        element.inert = !visible;
      }
      animation?.cancel();
      delete element.dataset.uiMotion;
      delete element.dataset.uiMotionWait;
      resolve(completed);
    };
    const cancel = () => finish(false);
    active.set(element, cancel);
    const begin = () => {
      if (!element.isConnected) {
        finish(false);
        return;
      }
      delete element.dataset.uiMotionWait;
      animation = element.animate([{ opacity }, { opacity: visible ? 1 : 0 }], {
        duration: reduced ? 0 : duration,
        delay: reduced ? 0 : (options.delay ?? 0),
        easing: options.easing ?? 'linear',
        fill: 'both',
      });
      void animation.finished.then(
        () => finish(true),
        () => finish(false),
      );
    };
    let frames = reduced ? 0 : (options.frames ?? 0);
    const wait = () => {
      if (frames-- > 0) frame = requestAnimationFrame(wait);
      else begin();
    };
    wait();
  });
}
