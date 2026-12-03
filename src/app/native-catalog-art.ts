import { flowSlot, type FlowMaterial } from './native-catalog-flow';
import { sampleKeys, type CurveKey } from '../player/particle-math';
import type { AnimatedKVProfile } from '../player/animated-kv';
import type { ScrollSettings } from '../core/reader-scroll';
export type NativeRect = [number, number, number, number];
interface Point {
  x: number;
  y: number;
}
export interface NativeArt {
  image: { url: string; width: number; height: number };
  border?: number[];
  sprite: {
    rect: { width: number; height: number };
    textureRect: { width: number; height: number };
    textureRectOffset: Point;
    pivot: Point;
  };
}
export interface NativeNode {
  rect: NativeRect;
  active: boolean;
  anchorMin: Point;
  anchorMax: Point;
  pivot: Point;
  position: Point;
  size: Point;
  scale: Point;
  rotation: { z: number; w: number };
  graphic?: NativeArt;
  flow?: FlowMaterial;
  solid?: boolean;
  imageType?: number;
  preserveAspect?: number | boolean;
  scroll?: ScrollSettings;
  slice?: { x: number; y: number; z: number; w: number };
  layout?: { axis: 0 | 1; fields: Record<string, any> };
  fit?: [number, number];
  layoutElement?: Record<string, number | boolean>;
  grid?: { cell: Point; spacing: Point; alignment: number; padding: Record<string, number> };
  gradient?: {
    direction: number;
    points: { point: number; color: { r: number; g: number; b: number; a: number } }[];
  };
  color?: { r: number; g: number; b: number; a: number };
  alpha?: number;
  order: number[];
  settings?: Record<string, number | string | boolean>;
  bindings?: Record<string, string>;
  dimensions?: Record<string, Point>;
  animations?: Record<string, { name: string; path: string }>;
  font?: string;
  text?: {
    value: string;
    id: string;
    size: number;
    alignment: number;
    color: { r: number; g: number; b: number; a: number };
    lineSpacing: number;
    bestFit?: boolean | number;
    minSize?: number;
    maxSize?: number;
  };
}
export interface NativePrefab {
  size: [number, number];
  settings: Record<string, number | string | boolean>;
  nodes: Record<string, NativeNode>;
}
export interface NativeCatalogLayout {
  decorations: AnimatedKVProfile[];
  galleryDecorations: AnimatedKVProfile[];
  detailEffects: AnimatedKVProfile[];
  detailBackground: AnimatedKVProfile;
  prefabs: Record<string, NativePrefab>;
  fonts: Record<string, string>;
  navigation: Record<string, NativeArt & { rect: NativeRect; hitbox: NativeRect }>;
  animations: Record<
    string,
    { length: number; tracks: { path: string; property: string; keys: CurveKey[] }[] }
  >;
}

type Matrix = [number, number, number, number, number, number];
import { catalogImage as nativeImage } from './native-catalog-images';
export { nativeImage };
let tintId = 0;
/** DynamicSprite's sliced mesh is continuous. Rasterize it as one image so
 * fractional atlas cuts cannot leave CSS border-image seams behind labels. */
function slicedArt(art: NativeArt, border: number[]) {
  const element = document.createElement('span'),
    canvas = document.createElement('canvas'),
    image = nativeImage(art.image.url),
    context = canvas.getContext('2d')!;
  element.className = 'native-catalog-art';
  image.hidden = true; // Retain the image in the page's decode/readiness check.
  Object.assign(canvas.style, { position: 'absolute', inset: '0', width: '100%', height: '100%' });
  element.append(canvas, image);
  let width = 0,
    height = 0;
  const draw = () => {
    if (!image.naturalWidth || !(width > 0 && height > 0)) return;
    const density = Math.min(2, window.devicePixelRatio || 1),
      w = Math.ceil(width * density),
      h = Math.ceil(height * density),
      [left, bottom, right, top] = border,
      xScale = Math.min(1, width / (left + right || 1)),
      yScale = Math.min(1, height / (top + bottom || 1)),
      sx = [0, left, art.image.width - right, art.image.width],
      sy = [0, top, art.image.height - bottom, art.image.height],
      dx = [
        0,
        Math.round((left * xScale * w) / width),
        Math.round(w - (right * xScale * w) / width),
        w,
      ],
      dy = [
        0,
        Math.round((top * yScale * h) / height),
        Math.round(h - (bottom * yScale * h) / height),
        h,
      ];
    canvas.width = w;
    canvas.height = h;
    for (let y = 0; y < 3; y++)
      for (let x = 0; x < 3; x++) {
        const sw = sx[x + 1] - sx[x],
          sh = sy[y + 1] - sy[y],
          dw = dx[x + 1] - dx[x],
          dh = dy[y + 1] - dy[y];
        if (sw > 0 && sh > 0 && dw > 0 && dh > 0)
          context.drawImage(image, sx[x], sy[y], sw, sh, dx[x], dy[y], dw, dh);
      }
  };
  image.addEventListener('load', draw);
  return {
    element,
    resize(size: [number, number]) {
      if (width === size[0] && height === size[1]) return;
      [width, height] = size;
      draw();
    },
  };
}
function tint(node: HTMLElement, color: { r: number; g: number; b: number }): void {
  if (color.r === 1 && color.g === 1 && color.b === 1) return;
  const ns = 'http://www.w3.org/2000/svg',
    svg = document.createElementNS(ns, 'svg'),
    filter = document.createElementNS(ns, 'filter'),
    matrix = document.createElementNS(ns, 'feColorMatrix');
  svg.setAttribute('width', '0');
  svg.setAttribute('height', '0');
  svg.setAttribute('aria-hidden', 'true');
  svg.style.position = 'absolute';
  const id = `native-tint-${++tintId}`;
  filter.id = id;
  filter.setAttribute('color-interpolation-filters', 'sRGB');
  matrix.setAttribute('type', 'matrix');
  matrix.setAttribute(
    'values',
    `${color.r} 0 0 0 0 0 ${color.g} 0 0 0 0 0 ${color.b} 0 0 0 0 0 1 0`,
  );
  filter.append(matrix);
  svg.append(filter);
  node.append(svg);
  node.style.filter = `url(#${id})`;
}
const multiply = (a: Matrix, b: Matrix): Matrix => [
  a[0] * b[0] + a[2] * b[1],
  a[1] * b[0] + a[3] * b[1],
  a[0] * b[2] + a[2] * b[3],
  a[1] * b[2] + a[3] * b[3],
  a[0] * b[4] + a[2] * b[5] + a[4],
  a[1] * b[4] + a[3] * b[5] + a[5],
];
function placement(
  prefab: NativePrefab,
  path: string,
  size = prefab.size,
): { size: [number, number]; matrix: Matrix } {
  if (!path) return { size, matrix: [1, 0, 0, 1, 0, 0] };
  const n = prefab.nodes[path];
  if (!n) throw Error(`原版目录布局缺少 ${path}`);
  const p = placement(prefab, path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '', size);
  const w = p.size[0] * (n.anchorMax.x - n.anchorMin.x) + n.size.x;
  const h = p.size[1] * (n.anchorMax.y - n.anchorMin.y) + n.size.y;
  const x =
    p.size[0] * (n.anchorMin.x + (n.anchorMax.x - n.anchorMin.x) * n.pivot.x) + n.position.x;
  const y =
    p.size[1] * (1 - n.anchorMin.y - (n.anchorMax.y - n.anchorMin.y) * n.pivot.y) - n.position.y;
  const angle = -2 * Math.atan2(n.rotation.z, n.rotation.w),
    c = Math.cos(angle),
    s = Math.sin(angle);
  const a = c * n.scale.x,
    b = s * n.scale.x,
    cc = -s * n.scale.y,
    dd = c * n.scale.y;
  const px = w * n.pivot.x,
    py = h * (1 - n.pivot.y);
  return {
    size: [w, h],
    matrix: multiply(p.matrix, [a, b, cc, dd, x - a * px - cc * py, y - b * px - dd * py]),
  };
}
export function placeAuthored(
  node: HTMLElement,
  prefab: NativePrefab,
  path: string,
  size?: [number, number],
): void {
  const p = placement(prefab, path, size);
  positionNative(node, [0, 0, ...p.size]);
  node.style.transformOrigin = '0 0';
  node.style.transform = `matrix(${p.matrix.join(',')})`;
}

export function nativeRect(prefab: NativePrefab, path: string, size = prefab.size): NativeRect {
  if (!path) return [0, 0, ...size];
  const node = prefab.nodes[path];
  if (!node) throw Error(`原版目录布局缺少 ${path}`);
  const parent = nativeRect(
    prefab,
    path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '',
    size,
  );
  const width = parent[2] * (node.anchorMax.x - node.anchorMin.x) + node.size.x;
  const height = parent[3] * (node.anchorMax.y - node.anchorMin.y) + node.size.y;
  return [
    parent[0] +
      parent[2] * (node.anchorMin.x + (node.anchorMax.x - node.anchorMin.x) * node.pivot.x) +
      node.position.x -
      width * node.pivot.x,
    parent[1] +
      parent[3] * (1 - node.anchorMin.y - (node.anchorMax.y - node.anchorMin.y) * node.pivot.y) -
      node.position.y -
      height * (1 - node.pivot.y),
    width,
    height,
  ];
}

export function positionNative(node: HTMLElement, box: NativeRect): void {
  node.style.position = 'absolute';
  [node.style.left, node.style.top, node.style.width, node.style.height] = box.map((n) => `${n}px`);
}

/** Unity Image uses the sprite's untrimmed rectangle, not the exported bitmap's bounds. */
export function nativeArt(
  art: NativeArt,
  box: NativeRect,
  preserveAspect = false,
  pivot: Point = { x: 0.5, y: 0.5 },
): HTMLSpanElement {
  const root = document.createElement('span');
  root.className = 'native-catalog-art';
  root.setAttribute('aria-hidden', 'true');
  positionNative(root, box);
  const image = nativeImage(art.image.url);
  const { rect, textureRect, textureRectOffset } = art.sprite;
  const ratio = preserveAspect ? Math.min(box[2] / rect.width, box[3] / rect.height) : 0;
  const width = preserveAspect ? rect.width * ratio : box[2],
    height = preserveAspect ? rect.height * ratio : box[3];
  const left = (box[2] - width) * pivot.x,
    top = (box[3] - height) * (1 - pivot.y);
  image.style.left = `${(100 * (left + (textureRectOffset.x / rect.width) * width)) / (box[2] || 1)}%`;
  image.style.top = `${(100 * (top + ((rect.height - textureRectOffset.y - textureRect.height) / rect.height) * height)) / (box[3] || 1)}%`;
  image.style.width = `${(((100 * textureRect.width) / rect.width) * width) / (box[2] || 1)}%`;
  image.style.height = `${(((100 * textureRect.height) / rect.height) * height) / (box[3] || 1)}%`;
  root.append(image);
  return root;
}

export class NativeCatalogPainter {
  private fonts = new Map<string, string>();
  private lineHeights = new Map<string, number>();
  private paragraphLineHeights = new Map<string, number>();
  private faces = new Set<FontFace>();
  private poseCapture?: { root: string; bindings: { prefab: NativePrefab; update: () => void }[] };
  constructor(readonly layout: NativeCatalogLayout) {}
  font(name: string): string {
    return this.fonts.get(name) ?? 'ArkNative';
  }
  withLayout<T>(
    root: string,
    texts: Record<string, string>,
    render: () => T,
    size?: [number, number],
  ): T {
    const original = this.prefab(root),
      prefab = structuredClone(original),
      nodes = prefab.nodes;
    if (size) prefab.size = size;
    for (const [path, value] of Object.entries(texts))
      if (nodes[path]?.text) nodes[path].text.value = value;
    this.layout.prefabs[root] = prefab;
    const children = new Map<string, string[]>();
    for (const path of Object.keys(nodes)) {
      if (!path) continue;
      const parent = path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '';
      const list = children.get(parent) ?? [];
      list.push(path);
      children.set(parent, list);
    }
    for (const list of children.values())
      list.sort((a, b) => nodes[a].order.at(-1)! - nodes[b].order.at(-1)!);
    const context = document.createElement('canvas').getContext('2d')!;
    const preferred = new Map<string, [number, number]>();
    const measure = (path: string): [number, number] => {
      const node = nodes[path],
        box = nativeRect(prefab, path),
        active = (children.get(path) ?? []).filter((k) => nodes[k].active),
        kids = active.filter((k) => !nodes[k].layoutElement?.m_IgnoreLayout);
      for (const child of active) measure(child);
      let result: [number, number] = [Math.max(0, box[2]), Math.max(0, box[3])];
      if (node.graphic) result = [node.graphic.sprite.rect.width, node.graphic.sprite.rect.height];
      if (node.text) {
        context.font = `${node.text.size}px "${this.font(node.font ?? '')}"`;
        const lines = node.text.value.split('\n'),
          width = Math.max(0, ...lines.map((s) => context.measureText(s).width));
        const count = lines.reduce(
          (n, s) =>
            n + Math.max(1, Math.ceil(context.measureText(s).width / Math.max(1, box[2] || width))),
          0,
        );
        result = [width, count * node.text.size * 1.2 * node.text.lineSpacing];
      }
      if (node.layout) {
        const { axis, fields: f } = node.layout,
          pad = f.m_Padding,
          padding = [pad.m_Left + pad.m_Right, pad.m_Top + pad.m_Bottom],
          spacing = f.m_Spacing;
        result = [padding[0], padding[1]];
        for (const child of kids) {
          const p = preferred.get(child)!;
          result[axis] += p[axis];
          result[1 - axis] = Math.max(result[1 - axis], padding[1 - axis] + p[1 - axis]);
        }
        result[axis] += Math.max(0, kids.length - 1) * spacing;
      }
      for (const [i, suffix] of ['Width', 'Height'].entries()) {
        const explicit = Number(node.layoutElement?.[`m_Preferred${suffix}`] ?? -1),
          minimum = Number(node.layoutElement?.[`m_Min${suffix}`] ?? 0);
        result[i] = Math.max(minimum, explicit >= 0 ? explicit : result[i]);
        if (node.fit?.[i]) {
          const dim = i === 0 ? 'x' : 'y';
          node.size[dim] += result[i] - box[i + 2];
        }
      }
      preferred.set(path, result);
      return result;
    };
    const arrange = (path: string) => {
      const node = nodes[path],
        active = (children.get(path) ?? []).filter((k) => nodes[k].active),
        kids = active.filter((k) => !nodes[k].layoutElement?.m_IgnoreLayout);
      if (node.layout) {
        const box = nativeRect(prefab, path),
          { axis, fields: f } = node.layout,
          pad = f.m_Padding,
          start = [pad.m_Left, pad.m_Top],
          end = [pad.m_Right, pad.m_Bottom];
        const alignment = [f.m_ChildAlignment % 3, Math.floor(f.m_ChildAlignment / 3)].map(
          (v) => v * 0.5,
        );
        const control = [!!f.m_ChildControlWidth, !!f.m_ChildControlHeight],
          expand = [!!f.m_ChildForceExpandWidth, !!f.m_ChildForceExpandHeight];
        const sizes = kids.map((k) => {
          const r = nativeRect(prefab, k),
            p = preferred.get(k)!;
          return [control[0] ? p[0] : r[2], control[1] ? p[1] : r[3]];
        });
        const occupied = sizes.reduce(
            (sum, s) => sum + s[axis],
            Math.max(0, kids.length - 1) * f.m_Spacing,
          ),
          available = box[axis + 2] - start[axis] - end[axis];
        let cursor = start[axis] + (expand[axis] ? 0 : (available - occupied) * alignment[axis]);
        kids.forEach((child, index) => {
          const n = nodes[child],
            s = sizes[index],
            cross = 1 - axis,
            pos = [0, 0];
          if (expand[axis] && control[axis])
            s[axis] += Math.max(0, available - occupied) / kids.length;
          const crossAvailable = box[cross + 2] - start[cross] - end[cross];
          if (expand[cross] && control[cross]) s[cross] = crossAvailable;
          pos[axis] = cursor;
          // Unity's GetStartOffset preserves negative surplus space. Clamping
          // it pushes the gallery's storyline name down when its fixed-height
          // row and authored padding are taller than the layout container.
          pos[cross] = start[cross] + (crossAvailable - s[cross]) * alignment[cross];
          n.anchorMin = { x: 0, y: 1 };
          n.anchorMax = { x: 0, y: 1 };
          n.size = { x: s[0], y: s[1] };
          n.position = { x: pos[0] + n.pivot.x * s[0], y: -pos[1] - (1 - n.pivot.y) * s[1] };
          cursor += s[axis] + f.m_Spacing;
        });
      }
      for (const child of active) arrange(child);
    };
    try {
      measure('');
      arrange('');
      return render();
    } finally {
      this.layout.prefabs[root] = original;
    }
  }
  sample(name: string, path: string, property: string, time: number): number {
    const track = this.layout.animations[name]?.tracks.find(
      (t) => t.path === path && t.property === property,
    );
    if (!track) throw Error(`原版目录动画缺少 ${name}/${path}/${property}`);
    return sampleKeys(track.keys, time);
  }
  private samplePose(prefab: NativePrefab, clip: string, time: number, base: string): void {
    const animation = this.layout.animations[clip];
    if (!animation) throw Error(`原版目录动画缺少 ${clip}`);
    for (const track of animation.tracks) {
      const node = prefab.nodes[(base + track.path).replace(/\/$/, '')];
      if (!node) continue;
      const value = sampleKeys(track.keys, time),
        property = track.property;
      const [field, axis] = property.split('.');
      if (field === 'm_AnchoredPosition' && (axis === 'x' || axis === 'y'))
        node.position[axis] = value;
      else if (field === 'm_SizeDelta' && (axis === 'x' || axis === 'y')) node.size[axis] = value;
      else if (field === 'scale' && (axis === 'x' || axis === 'y')) node.scale[axis] = value;
      else if (field === 'rotation' && (axis === 'z' || axis === 'w')) node.rotation[axis] = value;
      else if (field === 'm_Color' && ['r', 'g', 'b', 'a'].includes(axis))
        (node.color ??= { r: 1, g: 1, b: 1, a: 1 })[axis as 'r' | 'g' | 'b' | 'a'] = value;
      else if (field === 'm_Alpha') node.alpha = value;
      else if (field === 'm_IsActive') node.active = value >= 0.5;
    }
  }
  withSample<T>(root: string, clip: string, time: number, render: () => T, base = ''): T {
    const original = this.prefab(root),
      prefab = structuredClone(original);
    this.samplePose(prefab, clip, time, base);
    this.layout.prefabs[root] = prefab;
    try {
      return render();
    } finally {
      this.layout.prefabs[root] = original;
    }
  }
  withPrefab<T>(
    root: string,
    configure: (prefab: NativePrefab) => void,
    render: (prefab: NativePrefab) => T,
  ): T {
    const original = this.prefab(root),
      prefab = structuredClone(original);
    configure(prefab);
    this.layout.prefabs[root] = prefab;
    try {
      return render(prefab);
    } finally {
      this.layout.prefabs[root] = original;
    }
  }
  capturePose(
    root: string,
    clip: string,
    time: number,
    render: () => void,
    base = '',
  ): (time: number) => void {
    const previous = this.poseCapture,
      capture = { root, bindings: [] as { prefab: NativePrefab; update: () => void }[] };
    this.poseCapture = capture;
    try {
      this.withSample(root, clip, time, render, base);
    } finally {
      this.poseCapture = previous;
    }
    const prefabs = new Set(capture.bindings.map((binding) => binding.prefab));
    return (time) => {
      for (const prefab of prefabs) this.samplePose(prefab, clip, time, base);
      for (const binding of capture.bindings) binding.update();
    };
  }
  private bindPose(root: string, prefab: NativePrefab, update: () => void): void {
    if (this.poseCapture?.root === root) this.poseCapture.bindings.push({ prefab, update });
    update();
  }
  visible(root: string, path: string): boolean {
    return this.visibleIn(this.prefab(root), path);
  }
  private visibleIn(prefab: NativePrefab, path: string): boolean {
    for (let key = path; ; key = key.includes('/') ? key.slice(0, key.lastIndexOf('/')) : '') {
      if (prefab.nodes[key]?.active === false) return false;
      if (!key) return true;
    }
  }
  private alpha(prefab: NativePrefab, path: string): number {
    let result = 1;
    for (let key = path; ; key = key.includes('/') ? key.slice(0, key.lastIndexOf('/')) : '') {
      result *= prefab.nodes[key]?.alpha ?? 1;
      if (!key) return result;
    }
  }
  async loadFonts(): Promise<void> {
    const results = await Promise.allSettled(
      Object.entries(this.layout.fonts).map(async ([name, url], i) => {
        const family = `ArkCatalog${i}`;
        const response = await fetch(url);
        if (!response.ok) throw Error(`目录字体加载失败：${name}`);
        const bytes = await response.arrayBuffer(),
          data = new DataView(bytes);
        const tables = new Map<string, number>();
        for (let i = 0; i < data.getUint16(4); i++) {
          const at = 12 + i * 16;
          tables.set(String.fromCharCode(...new Uint8Array(bytes, at, 4)), data.getUint32(at + 8));
        }
        const head = tables.get('head'),
          hhea = tables.get('hhea');
        if (head === undefined || hhea === undefined) throw Error(`目录字体缺少行高度量：${name}`);
        this.lineHeights.set(
          name,
          (data.getInt16(hhea + 4) - data.getInt16(hhea + 6)) / data.getUint16(head + 18),
        );
        this.paragraphLineHeights.set(
          name,
          (data.getInt16(hhea + 4) - data.getInt16(hhea + 6) + data.getInt16(hhea + 8)) /
            data.getUint16(head + 18),
        );
        const font = await new FontFace(family, bytes).load();
        document.fonts.add(font);
        this.faces.add(font);
        this.fonts.set(name, family);
      }),
    );
    const failure = results.find(
      (result): result is PromiseRejectedResult => result.status === 'rejected',
    );
    if (failure) throw failure.reason;
  }
  dispose(): void {
    for (const face of this.faces) document.fonts.delete(face);
    this.faces.clear();
  }
  prefab(name: string): NativePrefab {
    const prefab = this.layout.prefabs[name];
    if (!prefab) throw Error(`原版目录布局缺少 ${name}`);
    return prefab;
  }
  image(root: string, path: string, art: NativeArt, size?: [number, number]): HTMLElement {
    const prefab = this.prefab(root),
      p = placement(prefab, path, size),
      node = nativeArt(
        art,
        [0, 0, ...p.size],
        !!prefab.nodes[path].preserveAspect,
        prefab.nodes[path].pivot,
      );
    this.bindPose(root, prefab, () => {
      placeAuthored(node, prefab, path, size);
      node.style.opacity = String(this.alpha(prefab, path) * (prefab.nodes[path].color?.a ?? 1));
      node.style.display = this.visibleIn(prefab, path) ? '' : 'none';
    });
    return node;
  }
  paragraphLineHeight(font?: string): number {
    return this.paragraphLineHeights.get(font ?? '') ?? 1.5;
  }
  fontFamily(root: string, path: string): string {
    return this.fonts.get(this.prefab(root).nodes[path]?.font ?? '') ?? 'ArkNative, sans-serif';
  }
  text(root: string, path: string, value: string, size?: [number, number]): HTMLElement {
    const prefab = this.prefab(root),
      profile = prefab.nodes[path];
    if (!profile?.text) throw Error(`原版目录文字配置缺少 ${path}`);
    const node = document.createElement('span');
    node.className = 'native-catalog-text';
    node.textContent = value;
    this.bindPose(root, prefab, () => {
      placeAuthored(node, prefab, path, size);
      node.style.opacity = String(this.alpha(prefab, path));
      node.style.display = this.visibleIn(prefab, path) ? '' : 'none';
      const c = profile.color ?? profile.text!.color;
      node.style.color = `rgba(${c.r * 255},${c.g * 255},${c.b * 255},${c.a})`;
    });
    node.style.fontFamily = this.fontFamily(root, path);
    node.style.fontSize = `${profile.text.size}px`;
    // Unity anchors a single line by ascent/descent; CSS 'normal' adds the
    // font's line gap on both edges (Noto's gap is half an em).
    if (!value.includes('\n'))
      node.style.lineHeight = `${profile.text.size * (this.lineHeights.get(profile.font ?? '') ?? 1)}px`;
    node.style.textAlign = ['left', 'center', 'right'][profile.text.alignment % 3];
    node.style.justifyContent = ['flex-start', 'center', 'flex-end'][profile.text.alignment % 3];
    node.style.alignItems = ['flex-start', 'center', 'flex-end'][
      Math.floor(profile.text.alignment / 3)
    ];
    return node;
  }
  graphics(
    root: string,
    prefix: string,
    size?: [number, number],
    include: (path: string) => boolean = () => true,
  ): HTMLElement {
    const prefab = this.prefab(root),
      layer = document.createElement('span');
    layer.className = 'native-catalog-layer';
    const nodes = Object.entries(prefab.nodes).filter(
      ([path, node]) =>
        (!prefix || path === prefix || path.startsWith(prefix + '/')) &&
        (node.graphic || node.gradient || node.solid) &&
        include(path),
    );
    nodes.sort(([, a], [, b]) => {
      for (let i = 0; i < Math.min(a.order.length, b.order.length); i++)
        if (a.order[i] !== b.order[i]) return a.order[i] - b.order[i];
      return a.order.length - b.order.length;
    });
    for (const [path, node] of nodes) {
      if (path !== prefix) {
        let key = path,
          active = true;
        while (key && key !== prefix) {
          if (prefab.nodes[key]?.active === false) active = false;
          key = key.includes('/') ? key.slice(0, key.lastIndexOf('/')) : '';
        }
        if (!active) continue;
      }
      const p = placement(prefab, path, size);
      const c = { ...(node.color ?? { r: 1, g: 1, b: 1, a: 1 }) };
      c.a *= this.alpha(prefab, path);
      const border =
        node.imageType === 1
          ? node.graphic?.border
          : node.settings?.meshType === 1 && node.slice && node.graphic
            ? [
                node.slice.x * node.graphic.image.width,
                node.slice.y * node.graphic.image.height,
                (1 - node.slice.z) * node.graphic.image.width,
                (1 - node.slice.w) * node.graphic.image.height,
              ]
            : undefined;
      const sliced =
        border && node.settings?.meshType === 1 && !node.flow && !node.gradient && !node.solid
          ? slicedArt(node.graphic!, border)
          : undefined;
      const item =
        sliced?.element ??
        (!node.flow && (node.gradient || node.solid || border)
          ? document.createElement('span')
          : node.flow
            ? flowSlot({
                matrix: p.matrix,
                size: p.size,
                color: [c.r, c.g, c.b, c.a],
                material: node.flow,
              })
            : nativeArt(node.graphic!, [0, 0, ...p.size], !!node.preserveAspect, node.pivot));
      if (border && !node.flow && !sliced) {
        item.className = 'native-catalog-art';
        const values = [border[3], border[2], border[1], border[0]];
        const horizontal = Math.min(1, p.size[0] / (values[1] + values[3] || 1)),
          vertical = Math.min(1, p.size[1] / (values[0] + values[2] || 1)),
          widths = values.map((v, i) => v * (i % 2 ? horizontal : vertical));
        item.style.borderStyle = 'solid';
        item.style.borderColor = 'transparent';
        item.style.borderWidth = widths.map((v) => `${v}px`).join(' ');
        const image = nativeImage(node.graphic!.image.url);
        image.hidden = true;
        item.append(image);
        void image.decode().then(
          () => {
            item.style.borderImageSource = `url("${image.src}")`;
          },
          () => {},
        );
        item.style.borderImageSlice = `${values.join(' ')} fill`;
        item.style.borderImageWidth = widths.map((v) => `${v}px`).join(' ');
        item.style.borderImageRepeat = 'stretch';
      }
      if (node.solid && !node.flow) {
        item.className = 'native-catalog-art';
        item.style.background = `rgb(${c.r * 255},${c.g * 255},${c.b * 255})`;
      }
      if (node.gradient) {
        item.className = 'native-catalog-art';
        const { points, direction } = node.gradient,
          first = points[0]?.point,
          last = points.at(-1)?.point;
        if (points.length > 1 && first !== undefined && last !== undefined && last > first) {
          // UIGradientGraphic._GetPost builds a centered mesh, independently of
          // RectTransform.pivot, and draws only between the authored color points.
          const mesh = document.createElement('span'),
            [width, height] = p.size;
          positionNative(
            mesh,
            direction === 1
              ? [
                  (first + node.pivot.x - 0.5) * width,
                  (0.5 - node.pivot.y) * height,
                  (last - first) * width,
                  height,
                ]
              : [
                  (node.pivot.x - 0.5) * width,
                  (1.5 - node.pivot.y - last) * height,
                  width,
                  (last - first) * height,
                ],
          );
          mesh.style.background = `linear-gradient(${direction === 1 ? 'to right' : 'to top'},${points.map(({ point, color: c }) => `rgba(${c.r * 255},${c.g * 255},${c.b * 255},${c.a}) ${((point - first) / (last - first)) * 100}%`).join(',')})`;
          item.append(mesh);
        }
      }
      if (node.flow) item.className = 'native-catalog-art';
      this.bindPose(root, prefab, () => {
        placeAuthored(item, prefab, path, size);
        sliced?.resize(placement(prefab, path, size).size);
        if (!node.flow)
          item.style.opacity = String((node.color?.a ?? 1) * this.alpha(prefab, path));
      });
      if (!node.flow) {
        if (!node.solid && !node.gradient) tint(item, c);
      }
      layer.append(item);
    }
    return layer;
  }
}
