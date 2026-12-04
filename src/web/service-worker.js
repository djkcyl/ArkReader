/* PRECACHE and BUILD are supplied by the static build. */
import { unzipSync } from 'fflate';
const cacheName = `arkreader-app-${BUILD}`;
self.addEventListener('install', (event) =>
  event.waitUntil(
    (async () => {
      const cache = await caches.open(cacheName);
      try {
        await cache.addAll(
          Object.entries(PRECACHE)
            .filter(([path]) => !path.startsWith('engine/') && !path.startsWith('interface/'))
            .map(
              ([path, integrity]) =>
                new Request(new URL(path, self.registration.scope).href, {
                  cache: 'reload',
                  integrity,
                }),
            ),
        );
      } catch (error) {
        await caches.delete(cacheName);
        throw error;
      }
      await self.skipWaiting();
    })(),
  ),
);
self.addEventListener('activate', (event) =>
  event.waitUntil(
    (async () => {
      const previous = (await caches.keys())
        .filter((name) => name.startsWith('arkreader-app-') && name !== cacheName)
        .reverse();
      for (const name of previous.slice(1)) await caches.delete(name);
      await self.clients.claim();
    })(),
  ),
);
async function resource(event) {
  const client = await self.clients.get(event.clientId);
  if (!client)
    return new Response(JSON.stringify({ detail: '请重新打开 ArkReader 页面。' }), {
      status: 503,
      headers: { 'content-type': 'application/json' },
    });
  const url = new URL(event.request.url);
  const body =
    event.request.method === 'GET' || event.request.method === 'HEAD'
      ? ''
      : await event.request.text();
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    let controller;
    let finished = false;
    const timer = setTimeout(() => {
      channel.port1.postMessage({ type: 'cancel' });
      channel.port1.close();
      resolve(
        new Response(JSON.stringify({ detail: '资源处理超时，请重试。' }), {
          status: 504,
          headers: { 'content-type': 'application/json' },
        }),
      );
    }, 300000);
    channel.port1.onmessage = ({ data }) => {
      if (data.type === 'begin') {
        clearTimeout(timer);
        const stream = new ReadableStream(
          {
            start(value) {
              controller = value;
            },
            pull() {
              if (!finished) channel.port1.postMessage({ type: 'pull' });
            },
            cancel() {
              finished = true;
              channel.port1.postMessage({ type: 'cancel' });
              channel.port1.close();
            },
          },
          { highWaterMark: 1 },
        );
        resolve(new Response(stream, { status: data.status, headers: data.headers }));
        return;
      }
      if (data.type === 'chunk') {
        if (!finished) controller.enqueue(data.body);
        return;
      }
      if (data.type === 'end') {
        finished = true;
        data.error ? controller.error(Error(data.error)) : controller.close();
        channel.port1.close();
        return;
      }
      clearTimeout(timer);
      channel.port1.close();
      resolve(
        new Response([204, 205, 304].includes(data.status) ? null : data.body, {
          status: data.status,
          headers: data.headers,
        }),
      );
    };
    client.postMessage(
      {
        type: 'arkreader-resource-request',
        request: {
          path: url.pathname + url.search,
          method: event.request.method,
          headers: Object.fromEntries(event.request.headers),
          body,
        },
      },
      [channel.port2],
    );
  });
}
async function appFile(request) {
  const url = new URL(request.url);
  const cache = await caches.open(cacheName);
  const path = url.pathname.slice(new URL(self.registration.scope).pathname.length);
  const key =
    request.mode === 'navigate'
      ? new URL(Object.hasOwn(PRECACHE, path) ? path : 'index.html', self.registration.scope).href
      : request;
  const saved = await cache.match(key);
  if (saved) return saved;
  for (const name of (await caches.keys()).filter(
    (name) => name.startsWith('arkreader-app-') && name !== cacheName,
  )) {
    const previous = await (await caches.open(name)).match(key);
    if (previous) {
      await cache.put(key, previous.clone());
      return previous;
    }
  }
  const response = await fetch(
    PRECACHE[path] ? new Request(request, { integrity: PRECACHE[path] }) : request,
  );
  if (response.ok && response.type === 'basic') await cache.put(key, response.clone());
  return response;
}
const interfaces = new Map();
function interfaceResponse(name, bytes) {
  const mime = {
    png: 'image/png',
    webp: 'image/webp',
    json: 'application/json',
    ttf: 'font/ttf',
    otf: 'font/otf',
    wav: 'audio/wav',
  }[name.split('.').pop()];
  return new Response(bytes, {
    headers: {
      'content-type': mime || 'application/octet-stream',
      'cache-control': 'public, max-age=31536000, immutable',
    },
  });
}
async function interfaceFile(event, id, name) {
  const cache = await caches.open(cacheName);
  const key = new URL(`interface/${id}/${name}`, self.registration.scope).href;
  for (const stored of [
    cacheName,
    ...(await caches.keys()).filter((n) => n.startsWith('arkreader-app-') && n !== cacheName),
  ]) {
    const saved = await (await caches.open(stored)).match(key);
    if (saved) {
      if (stored !== cacheName) await cache.put(key, saved.clone());
      return saved;
    }
  }
  let loading = interfaces.get(id);
  if (!loading) {
    loading = (async () => {
      const response = await appFile(
        new Request(new URL(`interface/${id}.bin`, self.registration.scope)),
      );
      if (!response.ok) throw Error('内置界面不可用，请重试。');
      const bytes = await response.arrayBuffer();
      const digest = [...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))]
        .map((n) => n.toString(16).padStart(2, '0'))
        .join('');
      if (digest !== id) throw Error('内置界面校验失败，请重新加载。');
      const files = unzipSync(new Uint8Array(bytes));
      const names = Object.keys(files);
      let next = 0;
      // Persist this immutable UI once, then release the inflated archive.
      // The requested control can be returned while other entries are saved.
      const saving = Promise.all(
        Array.from({ length: 4 }, async () => {
          while (next < names.length) {
            const name = names[next++];
            const key = new URL(`interface/${id}/${name}`, self.registration.scope).href;
            await cache.put(key, interfaceResponse(name, files[name]));
          }
        }),
      ).finally(() => interfaces.delete(id));
      event.waitUntil(saving.catch((error) => console.warn('Interface cache:', error)));
      return files;
    })();
    interfaces.set(id, loading);
    loading.catch(() => interfaces.delete(id));
  }
  const bytes = (await loading)[name];
  if (!bytes) return new Response('Interface file not found', { status: 404 });
  return interfaceResponse(name, bytes);
}
self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (url.origin !== self.location.origin) return;
  // Client packages are downloaded explicitly, never stored in the application cache.
  if (url.pathname.startsWith(new URL('downloads/', self.registration.scope).pathname)) return;
  const interfaceId = url.searchParams.get('interface');
  const interfaceName = url.pathname.match(
    /^\/media\/(?:(?:pixels|texture-info)\/)?([\w.-]+)$/,
  )?.[1];
  if (event.request.method === 'GET' && /^[a-f0-9]{64}$/.test(interfaceId || '') && interfaceName) {
    if (url.pathname.startsWith('/media/texture-info/')) {
      event.respondWith(new Response('null', { headers: { 'content-type': 'application/json' } }));
      return;
    }
    event.respondWith(
      interfaceFile(event, interfaceId, interfaceName).catch(
        (error) => new Response(String(error), { status: 503 }),
      ),
    );
    return;
  }
  if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/media/')) {
    event.respondWith(resource(event));
    return;
  }
  if (event.request.method !== 'GET' || !url.href.startsWith(self.registration.scope)) return;
  event.respondWith(appFile(event.request));
});
