import { commonUiFont, isCommonUiFont } from '../app/ui-resources';

/** Decoding may finish after its story is cancelled. Never publish such data. */
export function abortable<T>(
  task: Promise<T>,
  signal?: AbortSignal,
  onAbort?: () => void,
): Promise<T> {
  if (!signal) return task;
  return new Promise<T>((resolve, reject) => {
    const abort = () => {
      onAbort?.();
      reject(signal.reason);
    };
    if (signal.aborted) {
      abort();
      void task.catch(() => {});
      return;
    }
    signal.addEventListener('abort', abort, { once: true });
    task.then(
      (value) => {
        signal.removeEventListener('abort', abort);
        if (signal.aborted) reject(signal.reason);
        else resolve(value);
      },
      (error) => {
        signal.removeEventListener('abort', abort);
        reject(error);
      },
    );
  });
}

const imageSlots =
  typeof navigator !== 'undefined' && /Android|iPhone|iPad/i.test(navigator.userAgent) ? 2 : 4;
let decodingImages = 0;
const imageQueue: (() => void)[] = [];

function acquireImageSlot(signal?: AbortSignal): Promise<() => void> {
  signal?.throwIfAborted();
  return new Promise((resolve, reject) => {
    const abort = () => {
      const index = imageQueue.indexOf(start);
      if (index >= 0) imageQueue.splice(index, 1);
      reject(signal!.reason);
    };
    const start = () => {
      signal?.removeEventListener('abort', abort);
      decodingImages++;
      resolve(() => {
        decodingImages--;
        imageQueue.shift()?.();
      });
    };
    if (decodingImages < imageSlots) start();
    else {
      imageQueue.push(start);
      signal?.addEventListener('abort', abort, { once: true });
    }
  });
}

export type RasterImage =
  | HTMLImageElement
  | (HTMLCanvasElement & {
      src: string;
      readonly naturalWidth: number;
      readonly naturalHeight: number;
    });
export function releaseRasterImage(image: unknown): void {
  if (image instanceof HTMLCanvasElement) image.width = image.height = 0;
  else if (image instanceof HTMLImageElement) image.removeAttribute('src');
}

export async function loadImage(
  url: string,
  signal?: AbortSignal,
  storage: 'canvas' | 'image' = 'canvas',
): Promise<RasterImage> {
  signal?.throwIfAborted();
  const release = await acquireImageSlot(signal);
  try {
    signal?.throwIfAborted();
    if (new URL(url, location.href).pathname.includes('/media/')) {
      // A canvas pins every decoded pixel until explicitly resized. Long mobile
      // stories use encoded image sources so the browser can discard and decode
      // off-screen pixels again under memory pressure, without another download.
      const response = await fetch(
        storage === 'canvas' ? url.replace('/media/', '/media/pixels/') : url,
        { signal },
      );
      if (!response.ok) throw Error(await response.text());
      if (response.headers.get('content-type')?.startsWith('application/x-ark-rgba')) {
        const bytes = await response.arrayBuffer();
        signal?.throwIfAborted();
        const header = new DataView(bytes);
        const width = header.getUint32(0, true),
          height = header.getUint32(4, true);
        if (
          !width ||
          !height ||
          width * height > 64 * 1024 * 1024 ||
          bytes.byteLength !== 8 + width * height * 4
        )
          throw Error('图像像素数据不完整');
        const canvas = document.createElement('canvas');
        canvas.width = width;
        canvas.height = height;
        canvas
          .getContext('2d')!
          .putImageData(new ImageData(new Uint8ClampedArray(bytes, 8), width, height), 0, 0);
        Object.defineProperties(canvas, {
          naturalWidth: { get: () => canvas.width },
          naturalHeight: { get: () => canvas.height },
          src: {
            get: () => url,
            set: (value: string) => {
              if (!value) canvas.width = canvas.height = 0;
            },
          },
        });
        return canvas as RasterImage;
      }
      const objectUrl = URL.createObjectURL(await response.blob());
      const image = new Image();
      try {
        if (storage === 'image') {
          // Wait for the encoded source, not for every off-screen expression to
          // occupy a decoded image buffer. Canvas drawing decodes loaded images.
          const loaded = new Promise<void>((resolve, reject) => {
            image.onload = () => resolve();
            image.onerror = () => reject(new Error('图像读取失败'));
          });
          image.decoding = 'sync';
          image.src = objectUrl;
          await abortable(loaded, signal, () => image.removeAttribute('src'));
        } else {
          image.src = objectUrl;
          await abortable(image.decode(), signal, () => image.removeAttribute('src'));
        }
        signal?.throwIfAborted();
        return image;
      } finally {
        image.onload = image.onerror = null;
        URL.revokeObjectURL(objectUrl);
      }
    }
    const image = new Image();
    image.crossOrigin = 'anonymous';
    image.src = url;
    await abortable(image.decode(), signal, () => image.removeAttribute('src'));
    signal?.throwIfAborted();
    return image;
  } catch (error) {
    signal?.throwIfAborted();
    throw new Error(`图像加载失败：${url}`, { cause: error });
  } finally {
    release();
  }
}

const fontReleases = new WeakMap<FontFace, () => void>();
/** A registered font belongs to the loading story even before its await resumes. */
export function releaseFont(font: FontFace): void {
  if (isCommonUiFont(font)) return;
  const release = fontReleases.get(font);
  if (release) release();
  else document.fonts.delete(font);
}

export async function loadFont(
  family: string,
  url: string,
  signal?: AbortSignal,
): Promise<FontFace> {
  signal?.throwIfAborted();
  const shared = commonUiFont(family, url);
  if (shared) return shared;
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error('字体加载失败：' + family);
  const bytes = await response.arrayBuffer();
  signal?.throwIfAborted();
  const font = new FontFace(family, bytes);
  await abortable(font.load(), signal);
  signal?.throwIfAborted();
  const release = () => {
    signal?.removeEventListener('abort', release);
    fontReleases.delete(font);
    document.fonts.delete(font);
  };
  fontReleases.set(font, release);
  signal?.addEventListener('abort', release, { once: true });
  try {
    document.fonts.add(font);
  } catch (error) {
    release();
    throw error;
  }
  return font;
}
