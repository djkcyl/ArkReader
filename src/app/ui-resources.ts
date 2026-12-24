import { sharedMediaUrls } from '../player/resource-urls';
import { builtinMediaUrl } from './builtin-interface';

interface Entry<T> {
  controller: AbortController;
  users: number;
  settled: boolean;
  promise: Promise<T>;
}
const entries = new Map<string, Entry<unknown>>();
const images = new Map<string, HTMLImageElement>();
const fontBytes = new Map<string, ArrayBuffer>();
const fonts = new Map<string, FontFace>();
const urls = new Set<string>();
let generation = 0;
let identity: string | undefined;

function nameOf(file: string) {
  return file.split('/').at(-1)!.split('?')[0];
}
/** Callers cancel their own wait; the last waiter cancels unfinished decoding. */
export function sharedUiTask<T>(
  key: string,
  create: (signal: AbortSignal) => Promise<T>,
  signal?: AbortSignal,
): Promise<T> {
  signal?.throwIfAborted();
  let entry = entries.get(key) as Entry<T> | undefined;
  if (!entry) {
    const controller = new AbortController();
    entry = { controller, users: 0, settled: false, promise: undefined! };
    const current = entry;
    entry.promise = Promise.resolve()
      .then(() => create(controller.signal))
      .then((value) => {
        controller.signal.throwIfAborted();
        current.settled = true;
        return value;
      })
      .catch((error) => {
        current.settled = true;
        if (entries.get(key) === current) entries.delete(key);
        throw error;
      });
    entries.set(key, entry);
  }
  entry.users++;
  const current = entry;
  return new Promise<T>((resolve, reject) => {
    let ended = false;
    const finish = (error?: unknown, value?: T) => {
      if (ended) return;
      ended = true;
      signal?.removeEventListener('abort', abort);
      if (--current.users === 0 && !current.settled) {
        current.controller.abort();
        if (entries.get(key) === current) entries.delete(key);
      }
      if (error !== undefined) reject(error);
      else resolve(value!);
    };
    const abort = () => finish(signal?.reason ?? new DOMException('准备已取消', 'AbortError'));
    signal?.addEventListener('abort', abort, { once: true });
    current.promise.then(
      (value) => finish(undefined, value),
      (error) => finish(error),
    );
  });
}
async function response(file: string, signal: AbortSignal) {
  const url = file.startsWith('/media/')
    ? builtinMediaUrl(nameOf(file))
    : file.startsWith('/') || file.startsWith('http')
      ? file
      : builtinMediaUrl(file);
  const r = await fetch(url, {
    signal,
  });
  if (!r.ok) throw Error('共用界面资源读取失败：' + file);
  return r;
}
export function sharedUiJson<T>(file: string, signal?: AbortSignal): Promise<T> {
  return sharedUiTask(
    'json:' + nameOf(file),
    async (signal) => (await response(file, signal)).json(),
    signal,
  );
}
export function sharedUiImage(file: string, signal?: AbortSignal): Promise<HTMLImageElement> {
  const name = nameOf(file);
  return sharedUiTask(
    'image:' + name,
    async (signal) => {
      const blob = await (await response(file, signal)).blob();
      signal.throwIfAborted();
      const url = URL.createObjectURL(blob),
        image = new Image();
      const abort = () => image.removeAttribute('src');
      signal.addEventListener('abort', abort, { once: true });
      try {
        image.src = url;
        await image.decode();
        signal.throwIfAborted();
        images.set(name, image);
        urls.add(url);
        sharedMediaUrls.set(name, url);
        document.documentElement.style.setProperty(
          '--ui-media-' + name.replace(/\.[^.]+$/, ''),
          `url("${url}")`,
        );
        return image;
      } catch (error) {
        image.removeAttribute('src');
        URL.revokeObjectURL(url);
        throw error;
      } finally {
        signal.removeEventListener('abort', abort);
      }
    },
    signal,
  );
}
export function sharedUiFont(
  family: string,
  file: string,
  signal?: AbortSignal,
): Promise<FontFace> {
  return sharedUiTask(
    'font:' + family + ':' + nameOf(file),
    async (signal) => {
      const bytes = await sharedUiFontBytes(file, signal);
      signal.throwIfAborted();
      fontBytes.set(nameOf(file), bytes);
      const font = await new FontFace(family, bytes).load();
      signal.throwIfAborted();
      document.fonts.add(font);
      fonts.set(family, font);
      return font;
    },
    signal,
  );
}
export function sharedUiFontBytes(file: string, signal?: AbortSignal): Promise<ArrayBuffer> {
  const name = nameOf(file);
  return sharedUiTask(
    'font-bytes:' + name,
    async (taskSignal) => {
      const bytes = fontBytes.get(name) ?? (await (await response(file, taskSignal)).arrayBuffer());
      taskSignal.throwIfAborted();
      fontBytes.set(name, bytes);
      return bytes;
    },
    signal,
  );
}
export async function sharedCatalogFont(file: string, signal?: AbortSignal) {
  const name = nameOf(file);
  const family =
    name === 'native-dialog.ttf'
      ? 'ArkNative'
      : name === 'native-reader-auto.ttf'
        ? 'ArkReaderAuto'
        : 'ArkCatalog_' + name.replace(/[^a-zA-Z0-9]/g, '_');
  const font = await sharedUiFont(family, file, signal);
  return { family: font.family, bytes: await sharedUiFontBytes(file, signal) };
}
export function commonUiFont(family: string, url: string): FontFace | undefined {
  return nameOf(url) === 'native-dialog.ttf' ? fonts.get(family) : undefined;
}
export function isCommonUiFont(font: FontFace) {
  return [...fonts.values()].includes(font);
}
export function commonUiStatus() {
  return {
    images: images.size,
    fonts: fonts.size,
    decodedImageBytes: [...images.values()].reduce(
      (bytes, image) => bytes + image.naturalWidth * image.naturalHeight * 4,
      0,
    ),
    pending: [...entries.values()].filter((entry) => !entry.settled).length,
  };
}
export function clearCommonUi() {
  generation++;
  for (const entry of entries.values()) entry.controller.abort();
  entries.clear();
  for (const [name, image] of images) {
    image.removeAttribute('src');
    document.documentElement.style.removeProperty('--ui-media-' + name.replace(/\.[^.]+$/, ''));
  }
  images.clear();
  for (const url of urls) URL.revokeObjectURL(url);
  urls.clear();
  sharedMediaUrls.clear();
  fontBytes.clear();
  for (const font of fonts.values()) document.fonts.delete(font);
  fonts.clear();
  identity = undefined;
}
export interface UiPreloadProgress {
  done: number;
  total: number;
  resource: string;
}
export async function preloadCommonUi(
  signal: AbortSignal,
  progress: (p: UiPreloadProgress) => void,
  background = false,
) {
  const manifest = (await (await response('/api/ui-resources', signal)).json()) as {
    identity: string;
    assets: { name: string; url: string; kind: string; bytes: number }[];
  };
  signal.throwIfAborted();
  if (identity && identity !== manifest.identity) clearCommonUi();
  identity = manifest.identity;
  const run = generation;
  // Common UI only. No catalog covers, CG, operator art, music or movie bodies.
  // Retain at most 96 MiB of decoded common images; future larger assets stay lazy.
  let bytes = 0;
  const assets = manifest.assets
    .sort((a, b) => a.bytes - b.bytes)
    .filter((asset) => {
      if (asset.kind !== 'image') return true;
      if (bytes + asset.bytes > 96 * 1024 * 1024) return false;
      bytes += asset.bytes;
      return true;
    });
  let next = 0,
    done = 0;
  progress({ done, total: assets.length, resource: '共用界面资源' });
  await Promise.all(
    Array.from({ length: background ? 1 : 4 }, async () => {
      while (next < assets.length) {
        if (background) await new Promise((resolve) => setTimeout(resolve, 16));
        signal.throwIfAborted();
        const item = assets[next++];
        if (item.kind === 'image') await sharedUiImage(item.url, signal);
        else if (item.kind === 'json') await sharedUiJson(item.url, signal);
        else await sharedUiFontBytes(item.url, signal);
        signal.throwIfAborted();
        if (run !== generation) throw new DOMException('界面版本已改变', 'AbortError');
        progress({ done: ++done, total: assets.length, resource: item.name });
      }
    }),
  );
  await sharedUiFont('ArkNative', 'native-dialog.ttf', signal);
}
if (typeof window !== 'undefined')
  window.addEventListener('pagehide', (event) => {
    if (!event.persisted) clearCommonUi();
  });
