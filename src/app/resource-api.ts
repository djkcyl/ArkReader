import { ScriptCompatibilityError, type ScriptCompatibility } from '../core/script-compatibility';
import { invoke } from '@tauri-apps/api/core';
import { isMobile, isNative } from './platform';
export interface OperationStatus<T = unknown> {
  id: string;
  kind:
    | 'import'
    | 'prepare'
    | 'cache'
    | 'home-music'
    | 'catalog'
    | 'storage'
    | 'search'
    | 'search-index';
  state: 'queued' | 'running' | 'cancelling' | 'completed' | 'failed' | 'cancelled';
  running: boolean;
  phase: string;
  message: string;
  done: number;
  total: number;
  elapsed: number;
  error: string | null;
  resource?: string;
  downloaded?: number;
  downloadTotal?: number;
  result?: T;
  automatic?: boolean;
  overallProgress?: number;
  transfers?: TransferSummary;
  compatibility?: ScriptCompatibility;
}
export interface TransferSummary {
  totalFiles: number;
  readyFiles: number;
  cachedFiles: number;
  totalBytes: number;
  readyBytes: number;
  downloadedBytes: number;
  activeDownloads: number;
  bytesPerSecond?: number;
  items: {
    number: number;
    name: string;
    total: number;
    downloaded: number;
    state: string;
    bytesPerSecond?: number;
  }[];
}

export async function resourceRequest<T>(
  url: string,
  body?: unknown,
  signal?: AbortSignal,
): Promise<T> {
  if (isNative && isMobile && body !== undefined) {
    signal?.throwIfAborted();
    // Android WebView's custom protocol cannot forward POST bodies.
    const response = await invoke<{ status: number; body: T & { detail?: string } }>(
      'app_request',
      {
        path: url,
        body,
      },
    );
    if (response.status < 200 || response.status >= 300)
      throw Error(response.body.detail ?? '资源操作失败，请重试。');
    return response.body;
  }
  const response = await fetch(url, {
    signal,
    keepalive:
      url === '/api/resources/release' || url === '/api/search/pause' || url.endsWith('/cancel'),
    ...(body === undefined
      ? {}
      : {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        }),
  });
  const data = await response.json().catch(() => ({ detail: '暂时无法加载资源，请重试。' }));
  if (!response.ok) throw Error(data.detail ?? '资源操作失败，请重试。');
  return data as T;
}

export function waitForPoll(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted();
    const abort = () => {
      clearTimeout(timer);
      reject(signal.reason);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', abort);
      resolve();
    }, ms);
    signal.addEventListener('abort', abort, { once: true });
  });
}

const preparationLanes = [Promise.resolve(), Promise.resolve()];
let searchLane = Promise.resolve();
let searchIdleTimer: ReturnType<typeof setTimeout> | undefined;
/** Text indexing has its own queue so cancellation cannot hold up music or artwork. */
export async function searchStories<T>(
  body: unknown,
  signal: AbortSignal,
  progress: (state: OperationStatus<T>) => void,
  follow = true,
): Promise<T> {
  clearTimeout(searchIdleTimer);
  let first = true;
  let polls = 0;
  try {
    for (;;) {
      signal.throwIfAborted();
      const payload = { ...(body as Record<string, unknown>), ...(!first ? { retry: false } : {}) };
      const task = searchLane.then(() => runPreparation<T>('/api/search', payload, signal));
      searchLane = task.then(
        () => {},
        () => {},
      );
      const result = await task;
      signal.throwIfAborted();
      const snapshot = result as T & { complete: boolean; indexing: OperationStatus | null };
      if (snapshot.indexing) progress({ ...snapshot.indexing, result });
      if (!follow || snapshot.complete || !snapshot.indexing?.running) return result;
      first = false;
      await waitForPoll(polls++ < 3 ? 50 : 350, signal);
    }
  } finally {
    clearTimeout(searchIdleTimer);
    // The Web engine sleeps when idle; wake it once to release its search corpus.
    searchIdleTimer = setTimeout(() => {
      void resourceRequest('/api/search/release', {}).catch(() => {});
    }, 121000);
  }
}
export function pauseSearchIndex(): void {
  const task = searchLane.then(() => resourceRequest('/api/search/pause', {}));
  searchLane = task.then(
    () => {},
    () => {},
  );
}
const liveLeases = new Map<string, () => void>();
const liveOperations = new Map<string, () => void>();
export function trackResourceOperation(id: string, cancel: () => void) {
  liveOperations.set(id, cancel);
  return () => liveOperations.delete(id);
}
export function retainPreparedResources(
  value: unknown,
  signal: AbortSignal,
  leaseSignal: AbortSignal = signal,
): void {
  const lease = (value as { _resourceLease?: string } | undefined)?._resourceLease;
  if (!lease) return;
  let released = false;
  const release = () => {
    if (released) return;
    released = true;
    liveLeases.delete(lease);
    leaseSignal.removeEventListener('abort', release);
    void resourceRequest('/api/resources/release', { id: lease }).catch(() => {});
  };
  liveLeases.set(lease, release);
  if (signal.aborted || leaseSignal.aborted) release();
  else leaseSignal.addEventListener('abort', release, { once: true });
}
export function releasePreparedResources(value: unknown): void {
  const lease = (value as { _resourceLease?: string } | undefined)?._resourceLease;
  if (lease) liveLeases.get(lease)?.();
}
window.addEventListener('pagehide', (event) => {
  if (event.persisted) return;
  for (const cancel of liveOperations.values()) cancel();
  for (const release of [...liveLeases.values()]) release();
  void resourceRequest('/api/search/pause', {}).catch(() => {});
});

/** Keep foreground preparation ordered, including cancellation of the previous job. */
export function prepareRemoteOperation<T>(
  url: string,
  body: unknown,
  signal: AbortSignal,
  progress?: (state: OperationStatus<T>) => void,
  background = false,
  leaseSignal: AbortSignal = signal,
): Promise<T> {
  const lane = background ? 1 : 0;
  const task = preparationLanes[lane].then(() =>
    runPreparation<T>(url, body, signal, progress, leaseSignal),
  );
  preparationLanes[lane] = task.then(
    () => {},
    () => {},
  );
  return task;
}

async function runPreparation<T>(
  url: string,
  body: unknown,
  signal: AbortSignal,
  progress?: (state: OperationStatus<T>) => void,
  leaseSignal: AbortSignal = signal,
): Promise<T> {
  signal.throwIfAborted();
  // Obtain the ID even if the user leaves during this request, so that the
  // server's download/conversion task can always be cancelled explicitly.
  const operation = await resourceRequest<OperationStatus<T>>(url, body);
  const cancel = () => {
    void resourceRequest(`/api/operations/${operation.id}/cancel`, {}).catch(() => {});
  };
  liveOperations.set(operation.id, cancel);
  signal.addEventListener('abort', cancel, { once: true });
  try {
    if (signal.aborted) {
      cancel();
    }
    let pollDelay = 16;
    for (;;) {
      const state = await resourceRequest<OperationStatus<T>>(`/api/operations/${operation.id}`);
      if (!signal.aborted) progress?.(state);
      if (!state.running) {
        retainPreparedResources(state.result, signal, leaseSignal);
        signal.throwIfAborted();
        if (state.state === 'completed' && state.result !== undefined) return state.result;
        if (state.compatibility) throw new ScriptCompatibilityError(state.compatibility);
        if (state.state === 'cancelled') throw new DOMException('已取消', 'AbortError');
        throw Error(state.error ?? '资源准备失败');
      }
      // Cached preparations often finish within a frame. Do not add a fixed
      // 120 ms wait to every small batch; back off for real downloads/conversion.
      await new Promise((resolve) => setTimeout(resolve, pollDelay));
      pollDelay = Math.min(120, pollDelay * 2);
    }
  } catch (error) {
    cancel();
    throw error;
  } finally {
    liveOperations.delete(operation.id);
    signal.removeEventListener('abort', cancel);
  }
}
