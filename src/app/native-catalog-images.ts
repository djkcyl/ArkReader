interface Entry {
  original: string;
  controller: AbortController;
  promise: Promise<string>;
  url?: string;
  image?: HTMLImageElement;
  bytes: number;
  used: number;
  users: Set<HTMLImageElement>;
}
const entries = new Map<string, Entry>(),
  owners = new WeakMap<HTMLImageElement, Entry>();
let clock = 0;
const budget = 64 * 1024 * 1024;
function retire(entry: Entry) {
  entries.delete(entry.original);
  entry.controller.abort();
  if (entry.url) URL.revokeObjectURL(entry.url);
  entry.image?.removeAttribute('src');
}
function trim() {
  const idle = [...entries.values()]
    .filter((e) => !e.users.size && e.url)
    .sort((a, b) => a.used - b.used);
  let bytes = idle.reduce((n, e) => n + e.bytes, 0);
  for (const entry of idle) {
    if (bytes <= budget) break;
    bytes -= entry.bytes;
    retire(entry);
  }
}
export function catalogImage(url: string) {
  let entry = entries.get(url);
  if (!entry) {
    entry = {
      original: url,
      controller: new AbortController(),
      promise: undefined!,
      bytes: 0,
      used: ++clock,
      users: new Set(),
    };
    const current = entry;
    entry.promise = (async () => {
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
      return object;
    })().catch((error) => {
      if (entries.get(url) === current) retire(current);
      throw error;
    });
    entries.set(url, entry);
    void entry.promise.then(
      () => queueMicrotask(trim),
      () => {},
    );
  }
  const image = new Image(),
    decode = image.decode.bind(image),
    current = entry;
  image.alt = '';
  image.draggable = false;
  current.used = ++clock;
  current.users.add(image);
  owners.set(image, current);
  const ready = current.promise.then((object) => {
    if (owners.get(image) !== current) throw new DOMException('目录图片已退出', 'AbortError');
    image.src = object;
    return decode();
  });
  image.decode = () => ready;
  void ready.then(trim, () => {});
  return image;
}
/** Reflections need their own image leases and decode promises. cloneNode does
 * not copy an in-flight image's future src, nor the pixels of a canvas. */
export function cloneCatalogArt(source: Element): Element {
  const copy = source.cloneNode(true) as Element;
  const original = [...source.querySelectorAll('img')],
    cloned = [...copy.querySelectorAll('img')];
  original.forEach((image, index) => {
    const entry = owners.get(image);
    if (!entry) return;
    const replacement = catalogImage(entry.original);
    for (const attr of image.attributes)
      if (!['src', 'srcset'].includes(attr.name)) replacement.setAttribute(attr.name, attr.value);
    cloned[index].replaceWith(replacement);
  });
  const canvases = [...source.querySelectorAll('canvas')],
    copies = [...copy.querySelectorAll('canvas')];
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
    ...(root instanceof HTMLImageElement ? [root] : []),
    ...root.querySelectorAll('img'),
  ]) {
    const entry = owners.get(image);
    if (!entry) continue;
    entry.used = ++clock;
    entry.users.delete(image);
    owners.delete(image);
    image.removeAttribute('src');
    if (!entry.users.size && !entry.url) retire(entry);
  }
  trim();
}
export function observeCatalogImages(root: Element) {
  const observer = new MutationObserver((records) => {
    for (const record of records)
      for (const node of record.removedNodes)
        if (node instanceof Element && !node.isConnected) releaseCatalogImages(node);
  });
  observer.observe(root, { childList: true, subtree: true });
  window.addEventListener('pagehide', () => observer.disconnect(), { once: true });
}
export function clearCatalogImages() {
  for (const entry of [...entries.values()]) {
    for (const image of entry.users) {
      owners.delete(image);
      image.removeAttribute('src');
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
window.addEventListener('pagehide', clearCatalogImages);
