import { loadImage, releaseRasterImage, type RasterImage } from '../player/asset-load';

type PixelImage = HTMLCanvasElement & {
  alt: string;
  src: string;
  complete: boolean;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
  decode(): Promise<void>;
};
export type CatalogImage = HTMLImageElement | PixelImage;
export function catalogImages(root: Element): CatalogImage[] {
  return [...root.querySelectorAll<CatalogImage>('img,canvas[data-catalog-image]')];
}
interface Entry {
  key: string;
  original: string;
  pixels: boolean;
  controller: AbortController;
  promise: Promise<void>;
  url?: string;
  image?: RasterImage;
  bytes: number;
  used: number;
  ready: boolean;
  users: Set<CatalogImage>;
}
const entries = new Map<string, Entry>(),
  owners = new WeakMap<CatalogImage, Entry>();
let clock = 0;
let trimQueued = false;
const budget = 64 * 1024 * 1024;
function retire(entry: Entry) {
  // A failed/aborted lease may be released after the same URL has been retried.
  // Retire that lease only, never the replacement currently serving the view.
  if (entries.get(entry.key) === entry) entries.delete(entry.key);
  entry.controller.abort();
  if (entry.url) URL.revokeObjectURL(entry.url);
  if (entry.image) releaseRasterImage(entry.image);
}
function trim() {
  const idle = [...entries.values()]
    .filter((e) => !e.users.size && e.ready)
    .sort((a, b) => a.used - b.used);
  let bytes = [...entries.values()].reduce(
    (n, e) =>
      n +
      e.bytes +
      (e.pixels
        ? [...e.users].reduce((n, image) => n + image.naturalWidth * image.naturalHeight * 4, 0)
        : 0),
    0,
  );
  for (const entry of idle) {
    if (bytes <= budget) break;
    bytes -= entry.bytes;
    retire(entry);
  }
}
function scheduleTrim() {
  if (trimQueued) return;
  trimQueued = true;
  queueMicrotask(() => {
    trimQueued = false;
    trim();
  });
}
export function catalogImage(url: string, pixels = false): CatalogImage {
  const key = (pixels ? 'pixels:' : '') + url;
  let entry = entries.get(key);
  if (!entry) {
    entry = {
      key,
      original: url,
      pixels,
      controller: new AbortController(),
      promise: undefined!,
      bytes: 0,
      used: ++clock,
      ready: false,
      users: new Set(),
    };
    const current = entry;
    entry.promise = (async () => {
      if (pixels) {
        const decoded = await loadImage(url, current.controller.signal);
        if (current.controller.signal.aborted) {
          releaseRasterImage(decoded);
          current.controller.signal.throwIfAborted();
        }
        current.image = decoded;
        current.bytes = decoded.naturalWidth * decoded.naturalHeight * 4;
        current.ready = true;
        return;
      }
      const response = await fetch(url, { signal: current.controller.signal });
      if (!response.ok) throw Error('目录图片读取失败');
      const blob = await response.blob();
      current.controller.signal.throwIfAborted();
      const object = URL.createObjectURL(blob);
      current.url = object;
      const decoded = new Image();
      current.image = decoded;
      decoded.src = object;
      await decoded.decode();
      current.controller.signal.throwIfAborted();
      current.bytes = blob.size + decoded.naturalWidth * decoded.naturalHeight * 4;
      current.ready = true;
    })().catch((error) => {
      if (entries.get(key) === current) retire(current);
      throw error;
    });
    entries.set(key, entry);
    void entry.promise.then(scheduleTrim, () => {});
  }
  const image = pixels ? (document.createElement('canvas') as PixelImage) : new Image(),
    decode = image instanceof HTMLImageElement ? image.decode.bind(image) : undefined,
    current = entry;
  if (image instanceof HTMLCanvasElement) {
    image.width = image.height = 0;
    image.dataset.catalogImage = '';
    image.complete = false;
    Object.defineProperties(image, {
      naturalWidth: { get: () => image.width },
      naturalHeight: { get: () => image.height },
      alt: {
        get: () => image.getAttribute('aria-label') ?? '',
        set: (value: string) => image.setAttribute('aria-label', value),
      },
    });
    image.setAttribute('role', 'img');
  }
  image.alt = '';
  image.draggable = false;
  current.used = ++clock;
  current.users.add(image);
  owners.set(image, current);
  const ready = current.promise.then(async () => {
    if (owners.get(image) !== current) throw new DOMException('目录图片已退出', 'AbortError');
    if (image instanceof HTMLCanvasElement) {
      image.width = current.image!.naturalWidth;
      image.height = current.image!.naturalHeight;
      image.getContext('2d')!.drawImage(current.image!, 0, 0);
      image.complete = true;
    } else {
      image.src = current.url!;
      await decode!();
    }
  });
  image.decode = () => ready;
  void ready.then(scheduleTrim, () => {});
  return image;
}
/** Reflections need their own image leases and decode promises. cloneNode does
 * not copy an in-flight image's future src, nor the pixels of a canvas. */
export function cloneCatalogArt(source: Element): Element {
  const copy = source.cloneNode(true) as Element;
  const original = catalogImages(source),
    cloned = catalogImages(copy);
  original.forEach((image, index) => {
    const entry = owners.get(image);
    if (!entry) return;
    const replacement = catalogImage(entry.original, entry.pixels);
    for (const attr of image.attributes)
      if (!['src', 'srcset', 'width', 'height'].includes(attr.name))
        replacement.setAttribute(attr.name, attr.value);
    cloned[index].replaceWith(replacement);
  });
  const canvases = [
      ...source.querySelectorAll<HTMLCanvasElement>('canvas:not([data-catalog-image])'),
    ],
    copies = [...copy.querySelectorAll<HTMLCanvasElement>('canvas:not([data-catalog-image])')];
  const paint = () =>
    canvases.forEach((canvas, index) => {
      if (!canvas.width || !canvas.height) return;
      copies[index].width = canvas.width;
      copies[index].height = canvas.height;
      copies[index].getContext('2d')?.drawImage(canvas, 0, 0);
    });
  paint();
  for (const image of original) void image.decode().then(paint, () => {});
  return copy;
}
export function releaseCatalogImages(root: Element) {
  for (const image of [
    ...(root instanceof HTMLImageElement ||
    (root instanceof HTMLCanvasElement && root.hasAttribute('data-catalog-image'))
      ? [root as CatalogImage]
      : []),
    ...catalogImages(root),
  ]) {
    const entry = owners.get(image);
    if (!entry) continue;
    entry.used = ++clock;
    entry.users.delete(image);
    owners.delete(image);
    image.removeAttribute('src');
    if (image instanceof HTMLCanvasElement) image.width = image.height = 0;
    if (!entry.users.size && !entry.ready) retire(entry);
  }
  scheduleTrim();
}
export function catalogImageReady(url: string, pixels = false): boolean {
  return entries.get((pixels ? 'pixels:' : '') + url)?.ready === true;
}
export function observeCatalogImages(root: Element) {
  const observer = new MutationObserver((records) => {
    for (const record of records)
      for (const node of record.removedNodes)
        if (node instanceof Element && !node.isConnected) releaseCatalogImages(node);
  });
  observer.observe(root, { childList: true, subtree: true });
  window.addEventListener('pagehide', (event) => {
    if (!event.persisted) observer.disconnect();
  });
}
export function clearCatalogImages() {
  for (const entry of [...entries.values()]) {
    for (const image of entry.users) {
      owners.delete(image);
      image.removeAttribute('src');
      if (image instanceof HTMLCanvasElement) image.width = image.height = 0;
    }
    retire(entry);
  }
}
export function catalogImageMemory() {
  trim();
  return {
    images: entries.size,
    idleBytes: [...entries.values()].filter((e) => !e.users.size).reduce((n, e) => n + e.bytes, 0),
    budget,
  };
}
window.addEventListener('pagehide', (event) => {
  if (!event.persisted) clearCatalogImages();
});
