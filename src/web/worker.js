import { browserNetwork } from './network';
import { mountStorage } from './storage';
import '../../tools/desktop-parser';

let module, storage;
let scheduled = false,
  stopped = false;
const pending = [];
const streams = new Map();
let streamSequence = 0x40000000;
// Emscripten's window postMessage scheduler is not valid in a dedicated worker.
const immediate = new MessageChannel(),
  callbacks = new Map();
let immediateId = 0;
immediate.port1.onmessage = ({ data }) => {
  const callback = callbacks.get(data);
  callbacks.delete(data);
  callback?.();
};
self.setImmediate = (callback) => {
  const id = ++immediateId;
  callbacks.set(id, callback);
  immediate.port2.postMessage(id);
  return id;
};
self.clearImmediate = (id) => callbacks.delete(id);
self.onmessage = async ({ data }) => {
  if (data.type === 'start') {
    try {
      const create = (await import(/* @vite-ignore */ new URL('arkreader-web.js', data.base).href))
        .default;
      const [runtime, interfaceBytes] = await Promise.all([
        create({
          locateFile: (name) => new URL(name, data.base).href,
          printErr: (message) => console.warn(message),
        }),
        (async () => {
          const response = await fetch(
            new URL('../../' + import.meta.env.VITE_INTERFACE_PATH, data.base),
          );
          if (!response.ok) throw Error('内置界面下载失败，请重试。');
          return new Uint8Array(await response.arrayBuffer());
        })(),
      ]);
      module = runtime;
      module.FS.mkdirTree('/builtin');
      module.FS.writeFile('/builtin/interface-ui.bin', interfaceBytes);
      storage = await mountStorage(module.FS);
      module.arkStorage = storage;
      module.arkNet = browserNetwork(module);
      let parsed;
      module.arkAnalyze = (mode, payload, output, length) => {
        if (!output) {
          let result;
          try {
            result = { value: self.arkreaderAnalyze(mode, payload) };
          } catch (error) {
            result = { error: String(error) };
          }
          parsed = new TextEncoder().encode(JSON.stringify(result));
        } else if (length >= parsed.length) module.HEAPU8.set(parsed, output);
        return parsed.length;
      };
      module.arkFatal = (message) => {
        stopped = true;
        self.postMessage({ type: 'fatal', message: String(message) });
      };
      module.arkReply = async (id, status, headers, body) => {
        id >>>= 0;
        const stream = streams.get(id);
        if (stream) {
          stream.port.postMessage(
            stream.started
              ? { type: 'end', error: new TextDecoder().decode(body) }
              : { status, headers, body },
            stream.started ? [] : [body.buffer],
          );
          stream.port.close();
          streams.delete(id);
          return;
        }
        try {
          await storage.flush();
          self.postMessage({ type: 'response', id, status, headers, body }, [body.buffer]);
        } catch (error) {
          self.postMessage({
            type: 'response',
            id,
            status: 507,
            headers: { 'content-type': 'application/json' },
            body: new TextEncoder().encode(
              JSON.stringify({ detail: `浏览器缓存保存失败：${error}` }),
            ),
          });
        }
      };
      module.arkStreamBegin = (id, status, headers) => {
        id >>>= 0;
        const stream = streams.get(id);
        if (!stream) return;
        stream.started = true;
        stream.port.postMessage({ type: 'begin', status, headers });
      };
      module.arkStreamReady = (id) => {
        id >>>= 0;
        const stream = streams.get(id);
        if (!stream) return -1;
        if (stream.credit > 0) {
          stream.credit--;
          return 1;
        }
        return 0;
      };
      module.arkStreamChunk = (id, body) => {
        id >>>= 0;
        streams.get(id)?.port.postMessage({ type: 'chunk', body }, [body.buffer]);
      };
      module.arkStreamEnd = (id, error) => {
        id >>>= 0;
        const stream = streams.get(id);
        if (!stream) return;
        stream.port.postMessage({ type: 'end', error });
        stream.port.close();
        streams.delete(id);
      };
      module.arkReady = () => {
        self.postMessage({ type: 'ready' });
        for (const message of pending.splice(0)) send(message);
      };
      module._ark_init();
      pump();
    } catch (error) {
      self.postMessage({ type: 'fatal', message: String(error) });
    }
    return;
  }
  if (!module) {
    pending.push(data);
    return;
  }
  send(data);
};
function send(data) {
  if (data.type === 'stream') {
    const id = ++streamSequence,
      stream = { port: data.port, credit: 0, started: false };
    streams.set(id, stream);
    stream.port.onmessage = ({ data }) => {
      if (data.type === 'pull') {
        stream.credit = Math.min(2, stream.credit + 1);
        pump();
      } else if (data.type === 'cancel') {
        streams.delete(id);
        stream.port.close();
        pump();
      }
    };
    data = { type: 'request', id, request: { ...data.request, stream: true } };
  }
  if (data.type === 'playing') {
    module._ark_playing(data.playing ? 1 : 0);
    return;
  }
  if (data.type !== 'request') return;
  const bytes = new TextEncoder().encode(JSON.stringify(data.request));
  const pointer = module._malloc(bytes.length) >>> 0;
  try {
    module.HEAPU8.set(bytes, pointer);
    module._ark_request(data.id, pointer, bytes.length);
  } finally {
    module._free(pointer);
  }
  pump();
}
function pump() {
  if (scheduled || stopped) return;
  scheduled = true;
  setTimeout(() => {
    scheduled = false;
    try {
      if (module._ark_poll()) pump();
    } catch (error) {
      module.arkFatal(error);
    }
  }, 4);
}
