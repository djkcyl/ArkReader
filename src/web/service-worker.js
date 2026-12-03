/* PRECACHE and BUILD are supplied by the static build. */
const cacheName = `arkreader-app-${BUILD}`;
self.addEventListener('install', (event) =>
  event.waitUntil(
    (async () => {
      const cache = await caches.open(cacheName);
      try {
        await cache.addAll(
          Object.entries(PRECACHE)
            .filter(([path]) => !path.startsWith('engine/'))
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
self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (url.origin !== self.location.origin) return;
  // Client packages are downloaded explicitly, never stored in the application cache.
  if (url.pathname.startsWith(new URL('downloads/', self.registration.scope).pathname)) return;
  if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/media/')) {
    event.respondWith(resource(event));
    return;
  }
  if (event.request.method !== 'GET' || !url.href.startsWith(self.registration.scope)) return;
  event.respondWith(
    (async () => {
      const cache = await caches.open(cacheName);
      const path = url.pathname.slice(new URL(self.registration.scope).pathname.length);
      const key =
        event.request.mode === 'navigate'
          ? new URL(Object.hasOwn(PRECACHE, path) ? path : 'index.html', self.registration.scope)
              .href
          : event.request;
      const saved = await cache.match(key);
      if (saved) return saved;
      for (const name of (await caches.keys()).filter(
        (name) => name.startsWith('arkreader-app-') && name !== cacheName,
      )) {
        const previous = await (await caches.open(name)).match(key);
        if (previous) return previous;
      }
      const response = await fetch(
        PRECACHE[path] ? new Request(event.request, { integrity: PRECACHE[path] }) : event.request,
      );
      if (response.ok && response.type === 'basic') await cache.put(key, response.clone());
      return response;
    })(),
  );
});
