import { sampleKeys } from '../player/particle-math';
import type { NativeCatalogLayout } from './native-catalog-art';

interface MotionOptions {
  reverse?: boolean;
  reference?: number;
}
/** Animation completion and cancellation are different lifecycle events. */
export class NativeCatalogMotion {
  private queued: { node: HTMLElement; clip: string; path: string; options?: MotionOptions }[] = [];
  private frames = new Map<HTMLElement, () => void>();
  private bases = new WeakMap<HTMLElement, { transform: string; origin: string; inert: boolean }>();
  constructor(private layout: NativeCatalogLayout) {}
  add(node: HTMLElement, clip: string, path: string, options?: MotionOptions): void {
    this.queued.push({ node, clip, path, options });
  }
  start(): Promise<boolean[]> {
    return Promise.all(
      this.queued
        .splice(0)
        .map(({ node, clip, path, options }) => this.play(node, clip, path, options)),
    );
  }
  play(
    node: HTMLElement,
    clip: string,
    path: string,
    options: MotionOptions = {},
  ): Promise<boolean> {
    this.frames.get(node)?.();
    const animation = this.layout.animations[clip];
    const tracks = new Map(
      animation.tracks.filter((t) => t.path === path).map((t) => [t.property, t.keys]),
    );
    const input = animation.tracks.filter(
      (t) =>
        ['m_Interactable', 'm_BlocksRaycasts'].includes(t.property) &&
        (!t.path || path === t.path || path.startsWith(t.path + '/')),
    );
    const value = (property: string, time: number, fallback: number) => {
      const keys = tracks.get(property);
      return keys ? sampleKeys(keys, time) : fallback;
    };
    const from = options.reverse ? animation.length : 0,
      to = options.reverse ? 0 : animation.length,
      reference = options.reference ?? to,
      reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const style = this.bases.get(node) ?? {
      transform: node.style.transform,
      origin: node.style.transformOrigin,
      inert: node.inert,
    };
    this.bases.set(node, style);
    return new Promise((resolve) => {
      let frame = 0,
        settled = false;
      const settle = (completed: boolean) => {
        if (settled) return;
        settled = true;
        cancelAnimationFrame(frame);
        this.frames.delete(node);
        // Cancellation freezes the old picture; it must not jump to the end pose.
        if (completed) {
          node.style.transform = style.transform;
          node.style.transformOrigin = style.origin;
          if (!input.length) node.inert = style.inert;
          this.bases.delete(node);
        }
        resolve(completed);
      };
      this.frames.set(node, () => settle(false));
      const began = performance.now();
      node.style.transformOrigin = '50% 50%';
      const tick = (now: number) => {
        if (!node.isConnected) {
          settle(false);
          return;
        }
        const progress =
            reduced || !animation.length
              ? 1
              : Math.min(1, (now - began) / (animation.length * 1000)),
          time = from + (to - from) * progress;
        if (tracks.has('m_Alpha')) node.style.opacity = String(value('m_Alpha', time, 1));
        else if (tracks.has('m_Color.a')) node.style.opacity = String(value('m_Color.a', time, 1));
        if (tracks.has('m_IsActive')) node.hidden = value('m_IsActive', time, 1) < 0.5;
        if (input.length) node.inert = input.some((t) => sampleKeys(t.keys, time) < 0.5);
        const dx =
            value('m_AnchoredPosition.x', time, 0) - value('m_AnchoredPosition.x', reference, 0),
          dy = value('m_AnchoredPosition.y', time, 0) - value('m_AnchoredPosition.y', reference, 0),
          sx = value('scale.x', time, 1) / (value('scale.x', reference, 1) || 1),
          sy = value('scale.y', time, 1) / (value('scale.y', reference, 1) || 1),
          rotation =
            -2 *
            (Math.atan2(value('rotation.z', time, 0), value('rotation.w', time, 1)) -
              Math.atan2(value('rotation.z', reference, 0), value('rotation.w', reference, 1)));
        node.style.transform = `${style.transform} translate(${dx}px,${-dy}px) rotate(${rotation}rad) scale(${sx},${sy})`;
        if (progress < 1) frame = requestAnimationFrame(tick);
        else settle(true);
      };
      tick(began);
    });
  }
  tween(node: HTMLElement, seconds: number, apply: (progress: number) => void): Promise<boolean> {
    this.frames.get(node)?.();
    return new Promise((resolve) => {
      let frame = 0,
        settled = false;
      const finish = (completed: boolean) => {
        if (settled) return;
        settled = true;
        cancelAnimationFrame(frame);
        this.frames.delete(node);
        resolve(completed);
      };
      this.frames.set(node, () => finish(false));
      const began = performance.now();
      const tick = (now: number) => {
        if (!node.isConnected) {
          finish(false);
          return;
        }
        const t =
          !seconds || matchMedia('(prefers-reduced-motion: reduce)').matches
            ? 1
            : Math.min(1, (now - began) / (seconds * 1000));
        apply(t);
        if (t < 1) frame = requestAnimationFrame(tick);
        else finish(true);
      };
      tick(began);
    });
  }
  clear(root?: HTMLElement): void {
    this.queued = this.queued.filter(({ node }) => root && !root.contains(node));
    for (const [node, cancel] of [...this.frames]) if (!root || root.contains(node)) cancel();
  }
}
