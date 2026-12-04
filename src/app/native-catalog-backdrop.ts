import {
  AnimatedKVRenderer,
  disposeAnimatedKV,
  type AnimatedKV,
  type AnimatedKVProfile,
} from '../player/animated-kv';
import type { NativeArt, NativeCatalogLayout } from './native-catalog-art';

interface BackdropFrame {
  canvas: HTMLCanvasElement;
  effect: AnimatedKV;
  key: string;
  ready: Promise<void>;
  began?: number;
  disposed: boolean;
  settled: boolean;
}
/** The chapter image uses the client's banner-wipe material, not a plain tinted bitmap. */
export class NativeCatalogBackdrop {
  private renderer = new AnimatedKVRenderer(true);
  private frames = new Set<BackdropFrame>();
  private references = new Map<string, number>();
  private frame = 0;
  private loading = Promise.resolve();
  constructor(
    private template: AnimatedKVProfile,
    private active: () => boolean,
  ) {}
  prepare(
    art: NativeArt,
    width: number,
    height: number,
    clip?: NativeCatalogLayout['animations'][string],
  ): BackdropFrame {
    const profile = structuredClone(this.template),
      key = `catalog-background:${art.image.url}`,
      node = profile.nodes.find((n) => n.path === '')!,
      source = art.sprite.rect,
      crop = art.sprite.textureRect,
      offset = art.sprite.textureRectOffset,
      scale = Math.max(width / source.width, height / source.height);
    // The prefab's EnvelopeParent fitter expands around its authored pivot.
    // Keep stretch anchors: centering a .35-pivot image would expose a black edge.
    node.min = { x: 0, y: 0 };
    node.max = { x: 1, y: 1 };
    node.pos = { x: 0, y: 0 };
    node.size = {
      x: (source.width * scale * 1280) / width - 1280,
      y: (source.height * scale * 720) / height - 720,
    };
    node.sprite = {
      texture: key,
      uv: [0, 0, 1, 1],
      padding: [
        offset.x / source.width,
        offset.y / source.height,
        (offset.x + crop.width) / source.width,
        (offset.y + crop.height) / source.height,
      ],
    };
    profile.textures[key] = { ...art.image, filter: 1, wrapU: 1, wrapV: 1 };
    profile.animations = clip
      ? [
          {
            ...clip,
            root: '',
            name: 'chapter-switch',
            auto: false,
            wrap: 1,
            tracks: clip.tracks.flatMap((t) => {
              if (t.path === 'layer_bkg/bkg_pivot_ctrl/image_bkg') return [{ ...t, path: '' }];
              if (
                t.path !== 'layer_bkg/bkg_pivot_ctrl' ||
                !t.property.startsWith('m_AnchoredPosition.')
              )
                return [];
              const ratio = t.property.endsWith('.x') ? 1280 / width : 720 / height;
              return [
                {
                  ...t,
                  path: '',
                  keys: t.keys.map((k) => ({
                    ...k,
                    value: k.value * ratio,
                    inSlope: typeof k.inSlope === 'number' ? k.inSlope * ratio : k.inSlope,
                    outSlope: typeof k.outSlope === 'number' ? k.outSlope * ratio : k.outSlope,
                  })),
                },
              ];
            }),
          },
        ]
      : [];
    profile.entries = clip ? [{ root: '', name: 'chapter-switch' }] : [];
    const canvas = document.createElement('canvas');
    canvas.className = 'native-catalog-effects';
    canvas.width = width;
    canvas.height = height;
    const effect: AnimatedKV = {
      profile,
      key,
      born: 0,
      x: 0,
      y: 0,
      sx: 1,
      sy: 1,
      entry: 0,
      entryIndex: clip ? 0 : null,
    };
    this.references.set(key, (this.references.get(key) ?? 0) + 1);
    const frame: BackdropFrame = {
      canvas,
      effect,
      key,
      ready: Promise.resolve(),
      disposed: false,
      settled: false,
    };
    frame.ready = this.loading
      .then(async () => {
        if (!frame.disposed) await this.renderer.load(profile);
      })
      .finally(() => {
        if (!this.references.has(key)) this.renderer.releaseTexture(key);
      });
    this.loading = frame.ready.catch(() => {});
    this.frames.add(frame);
    return frame;
  }
  play(frame: BackdropFrame): void {
    if (frame.disposed) return;
    frame.began = performance.now();
    this.drawFrame(frame, frame.began);
    this.start();
  }
  start(): void {
    if (!this.frame) this.frame = requestAnimationFrame(this.draw);
  }
  stop(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  }
  private drawFrame(frame: BackdropFrame, now: number): void {
    const { canvas, effect } = frame,
      ctx = canvas.getContext('2d')!;
    if (effect.entryIndex !== null)
      effect.entry = matchMedia('(prefers-reduced-motion: reduce)').matches
        ? 1
        : Math.min(1, (now - frame.began!) / (effect.profile.animations[0].length * 1000));
    ctx.resetTransform();
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.scale(canvas.width / 1280, canvas.height / 720);
    this.renderer.draw(ctx, effect, (now - frame.began!) / 1000);
    // The official banner-wipe material has no running UV speeds. Preserve its
    // final frame after the transition instead of repainting a static CG forever.
    frame.settled = effect.entryIndex === null || effect.entry >= 1;
  }
  private draw = (now: number): void => {
    this.frame = 0;
    if (!this.active()) return;
    for (const frame of this.frames)
      if (
        frame.began !== undefined &&
        !frame.disposed &&
        !frame.settled &&
        frame.canvas.isConnected
      )
        this.drawFrame(frame, now);
    if (
      [...this.frames].some(
        (frame) =>
          frame.began !== undefined &&
          !frame.settled &&
          !frame.disposed &&
          frame.canvas.isConnected,
      )
    )
      this.frame = requestAnimationFrame(this.draw);
  };
  release(root?: HTMLElement): void {
    for (const frame of [...this.frames])
      if (!root || root.contains(frame.canvas)) {
        frame.disposed = true;
        this.frames.delete(frame);
        disposeAnimatedKV(frame.effect);
        const count = this.references.get(frame.key)! - 1;
        if (count) this.references.set(frame.key, count);
        else {
          this.references.delete(frame.key);
          this.renderer.releaseTexture(frame.key);
        }
      }
    if (!this.frames.size) this.stop();
  }
  dispose(): void {
    this.release();
    this.renderer.dispose();
  }
}
