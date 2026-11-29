import {
  AnimatedKVRenderer,
  updateAnimatedKV,
  disposeAnimatedKV,
  type AnimatedKV,
  type AnimatedKVProfile,
} from '../player/animated-kv';
import type { NativeCatalogLayout } from './native-catalog-art';

export class NativeCatalogParticles {
  readonly canvas = document.createElement('canvas');
  private context = this.canvas.getContext('2d')!;
  private renderer = new AnimatedKVRenderer(true);
  private effects: AnimatedKV[] = [];
  private frame = 0;
  private last = 0;
  private time = 0;
  private introAt = new Map<AnimatedKV, number>();
  constructor(
    private active: () => boolean,
    private stretch = false,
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
  ): Promise<void> {
    for (const [index, profile] of profiles.entries()) {
      await this.renderer.load(profile);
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
    if (!this.frame) {
      this.last = performance.now();
      this.frame = requestAnimationFrame(this.draw);
    }
  }
  stop(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  }
  private draw = (now: number): void => {
    this.frame = 0;
    if (!this.active()) return;
    this.time += Math.min(0.05, (now - this.last) / 1000);
    this.last = now;
    const ctx = this.context;
    ctx.resetTransform();
    ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    if (this.stretch) ctx.scale(this.canvas.width / 1280, this.canvas.height / 720);
    else {
      ctx.translate(0, (this.canvas.height - 720) / 2);
      ctx.scale(this.canvas.width / 1280, 1);
    }
    for (const effect of this.effects) {
      if (effect.entryIndex !== null) {
        const began = this.introAt.get(effect);
        effect.entry =
          began === undefined
            ? 1
            : Math.min(1, (now / 1000 - began) / effect.profile.animations[0].length);
      }
      updateAnimatedKV(effect, this.time);
      this.renderer.draw(ctx, effect, this.time);
    }
    this.frame = requestAnimationFrame(this.draw);
  };
  dispose(): void {
    this.stop();
    for (const effect of this.effects) disposeAnimatedKV(effect);
    this.renderer.dispose();
    this.canvas.remove();
  }
}
