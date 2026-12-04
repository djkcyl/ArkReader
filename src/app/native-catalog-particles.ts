import {
  AnimatedKVRenderer,
  updateAnimatedKV,
  disposeAnimatedKV,
  type AnimatedKV,
  type AnimatedKVProfile,
} from '../player/animated-kv';
import type { NativeCatalogLayout } from './native-catalog-art';
import { CatalogAnimationLoop } from './catalog-rendering';

export class NativeCatalogParticles {
  private renderer = new AnimatedKVRenderer(true);
  readonly canvas = this.renderer.canvas;
  private effects: AnimatedKV[] = [];
  private loop = new CatalogAnimationLoop((now) => this.draw(now));
  private running = false;
  private last = 0;
  private time = 0;
  private introAt = new Map<AnimatedKV, number>();
  constructor(
    private active: () => boolean,
    private stretch = false,
    private continuous = true,
  ) {
    this.canvas.className = 'native-catalog-effects';
  }
  async load(
    profiles: AnimatedKVProfile[],
    intro?: {
      animation:
        NativeCatalogLayout['animations'][string] | NativeCatalogLayout['animations'][string][];
      roots: string[];
    },
    signal?: AbortSignal,
  ): Promise<void> {
    for (const [index, profile] of profiles.entries()) {
      signal?.throwIfAborted();
      await this.renderer.load(profile, signal);
      signal?.throwIfAborted();
      const root = intro?.roots[index];
      const animation = Array.isArray(intro?.animation) ? intro.animation[index] : intro?.animation;
      const animated =
        animation && root
          ? {
              ...profile,
              animations: [
                {
                  ...animation,
                  name: 'catalog-intro',
                  root: '',
                  auto: false,
                  wrap: 1,
                  tracks: animation.tracks
                    .filter((t) => t.path === root || t.path.startsWith(root + '/'))
                    .map((t) => ({ ...t, path: t.path.slice(root.length).replace(/^\//, '') })),
                },
              ],
              entries: [{ root: '', name: 'catalog-intro' }],
            }
          : profile;
      this.effects.push({
        profile: animated,
        key: String(index),
        born: 0,
        x: 0,
        y: 0,
        sx: 1,
        sy: 1,
        entry: 1,
        entryIndex: root ? 0 : null,
      });
    }
  }
  enter(index?: number): void {
    this.introAt.clear();
    if (!matchMedia('(prefers-reduced-motion: reduce)').matches)
      this.effects.forEach((effect, at) => {
        if (index === undefined || index === at) this.introAt.set(effect, performance.now() / 1000);
      });
  }
  start(width: number, height: number): void {
    if (this.canvas.width !== width) this.canvas.width = width;
    if (this.canvas.height !== height) this.canvas.height = height;
    if (!this.running) {
      this.last = performance.now();
      this.running = true;
      this.loop.start();
    }
  }
  stop(): void {
    this.loop.stop();
    this.running = false;
  }
  private draw = (now: number): boolean => {
    if (!this.active()) {
      this.running = false;
      return false;
    }
    this.time += Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    const transform = this.stretch
      ? new DOMMatrix().scale(this.canvas.width / 1280, this.canvas.height / 720)
      : new DOMMatrix()
          .translate(0, (this.canvas.height - 720) / 2)
          .scale(this.canvas.width / 1280, 1);
    for (const effect of this.effects) {
      if (effect.entryIndex !== null) {
        const began = this.introAt.get(effect);
        effect.entry =
          began === undefined
            ? 1
            : Math.min(1, (now / 1000 - began) / effect.profile.animations[0].length);
      }
      updateAnimatedKV(effect, this.time);
    }
    this.renderer.drawLayer(this.effects, this.time, transform);
    this.running = this.continuous || this.effects.some((effect) => effect.entry < 1);
    return this.running;
  };
  dispose(): void {
    this.stop();
    for (const effect of this.effects) disposeAnimatedKV(effect);
    this.renderer.dispose();
    this.canvas.remove();
  }
}
