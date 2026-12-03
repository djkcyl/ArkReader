import { abortable } from './asset-load';

export interface PcmInfo {
  format: number;
  channels: number;
  sampleRate: number;
  bits: number;
  dataOffset: number;
  frames: number;
  byteLength: number;
  duration: number;
}
export type AudioClip = AudioBuffer | StreamAudioClip;
export type ClipSource = AudioBufferSourceNode | StreamAudioSource;
const PAGE = 8192,
  GROUP = 16;
const modules = new WeakMap<AudioContext, Promise<void>>();
export function prepareStreamAudio(context: AudioContext) {
  if (!context.audioWorklet || typeof AudioWorkletNode !== 'function')
    return Promise.reject(
      Error('当前浏览器或系统 WebView 不支持流式音频，请更新浏览器或系统 WebView。'),
    );
  let task = modules.get(context);
  if (!task) {
    task = context.audioWorklet.addModule(
      new URL('./stream-audio-worklet.js?no-inline', import.meta.url),
    );
    modules.set(context, task);
  }
  return task;
}
export async function audioInfo(url: string, signal?: AbortSignal): Promise<PcmInfo> {
  const response = await fetch(url.replace('/media/', '/media/audio-info/'), { signal });
  if (!response.ok) throw Error('无法读取音频索引：' + url);
  const info: PcmInfo = await response.json();
  if (
    !Number.isSafeInteger(info.frames) ||
    info.frames < 1 ||
    info.channels < 1 ||
    info.channels > 32 ||
    info.sampleRate < 1 ||
    info.sampleRate > 384000
  )
    throw Error('音频索引无效');
  return info;
}
export class StreamAudioClip {
  readonly duration: number;
  readonly length: number;
  readonly sampleRate: number;
  readonly numberOfChannels: number;
  private prefix?: Float32Array;
  private groups = new Map<number, Promise<Float32Array>>();
  private groupAbort = new AbortController();
  private closed = false;
  private users = 0;
  constructor(
    readonly url: string,
    readonly info: PcmInfo,
  ) {
    this.duration = info.duration;
    this.length = info.frames;
    this.sampleRate = info.sampleRate;
    this.numberOfChannels = info.channels;
  }
  async prepare(signal?: AbortSignal) {
    this.prefix = await this.read(0, Math.min(PAGE, this.length), signal);
    signal?.throwIfAborted();
  }
  private async read(start: number, count: number, signal?: AbortSignal): Promise<Float32Array> {
    if (this.closed) throw new DOMException('音频已释放', 'AbortError');
    const i = this.info,
      align = i.channels * (i.bits / 8),
      offset = i.dataOffset + start * align;
    const response = await fetch(this.url, {
      signal,
      headers: { Range: `bytes=${offset}-${offset + count * align - 1}` },
    });
    if (response.status !== 206) throw Error('音频分块读取失败');
    const raw = await response.arrayBuffer();
    signal?.throwIfAborted();
    if (raw.byteLength !== count * align) throw Error('音频分块不完整');
    const view = new DataView(raw),
      values = new Float32Array(count * i.channels),
      step = i.bits / 8;
    for (let n = 0; n < values.length; n++) {
      const at = n * step;
      values[n] =
        i.format === 3
          ? view.getFloat32(at, true)
          : i.bits === 8
            ? (view.getUint8(at) - 128) / 128
            : i.bits === 16
              ? view.getInt16(at, true) / 32768
              : i.bits === 24
                ? (view.getUint8(at) |
                    (view.getUint8(at + 1) << 8) |
                    (view.getInt8(at + 2) << 16)) /
                  8388608
                : view.getInt32(at, true) / 2147483648;
    }
    return values;
  }
  async page(index: number, signal: AbortSignal): Promise<Float32Array> {
    signal.throwIfAborted();
    if (index === 0 && this.prefix) return this.prefix.slice();
    const group = Math.floor(index / GROUP);
    let task = this.groups.get(group);
    if (!task) {
      const start = group * GROUP * PAGE;
      task = this.read(start, Math.min(GROUP * PAGE, this.length - start), this.groupAbort.signal);
      this.groups.set(group, task);
      void task.catch(() => {
        if (this.groups.get(group) === task) this.groups.delete(group);
      });
      while (this.groups.size > 2) {
        const oldest = this.groups.keys().next().value!;
        this.groups.delete(oldest);
      }
    }
    const samples = await abortable(task, signal);
    signal.throwIfAborted();
    const at = (index % GROUP) * PAGE * this.numberOfChannels;
    return samples.slice(at, at + PAGE * this.numberOfChannels);
  }
  retain() {
    if (this.closed) throw new DOMException('音频已释放', 'AbortError');
    if (!this.users++) this.groupAbort = new AbortController();
  }
  firstPage() {
    return this.prefix?.slice();
  }
  release() {
    if (this.users > 0 && !--this.users) {
      this.groupAbort.abort();
      this.groups.clear();
    }
  }
  dispose() {
    this.closed = true;
    this.prefix = undefined;
    this.groupAbort.abort();
    this.groups.clear();
  }
}

export class StreamAudioSource {
  readonly playbackRate: AudioParam;
  private node: AudioWorkletNode;
  private controller = new AbortController();
  private pending = new Set<number>();
  private stopped = false;
  loop = false;
  onended: (() => void) | null = null;
  constructor(
    private context: AudioContext,
    private clip: StreamAudioClip,
  ) {
    clip.retain();
    this.node = new AudioWorkletNode(context, 'ark-pcm-source', {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [clip.numberOfChannels],
      processorOptions: {
        rate: clip.sampleRate,
        length: clip.length,
        channels: clip.numberOfChannels,
        page: PAGE,
        prefix: clip.firstPage(),
      },
    });
    this.playbackRate = this.node.parameters.get('playbackRate')!;
    this.node.port.onmessage = ({ data }) => {
      if (data.type === 'need') void this.supply(data.index);
      else if (data.type === 'ended') {
        this.finish();
        this.onended?.();
      }
    };
  }
  private async supply(index: number) {
    if (this.stopped || this.pending.has(index) || index < 0 || index * PAGE >= this.clip.length)
      return;
    this.pending.add(index);
    try {
      const values = await this.clip.page(index, this.controller.signal);
      if (!this.stopped)
        this.node.port.postMessage({ type: 'page', index, values }, [values.buffer]);
    } catch (error) {
      if (!this.controller.signal.aborted) {
        console.error('流式音频读取失败', error);
        this.finish();
        this.onended?.();
      }
    } finally {
      this.pending.delete(index);
    }
  }
  connect(output: AudioNode) {
    this.node.connect(output);
  }
  disconnect() {
    this.finish();
    this.node.disconnect();
  }
  start(at = 0, offset = 0) {
    const frame = Math.max(0, Math.min(this.clip.length, offset * this.clip.sampleRate));
    const index = Math.floor(frame / PAGE);
    void this.supply(index);
    void this.supply(index + 1);
    this.node.port.postMessage({
      type: 'start',
      at: Math.max(this.context.currentTime, at),
      offset: frame,
      loop: this.loop,
    });
  }
  stop() {
    if (!this.stopped) {
      this.finish();
      this.onended?.();
    }
  }
  private finish() {
    if (this.stopped) return;
    this.stopped = true;
    this.controller.abort();
    this.node.port.postMessage({ type: 'stop' });
    this.node.port.onmessage = null;
    this.node.port.close();
    this.node.disconnect();
    this.clip.release();
  }
}
export function clipSource(context: AudioContext, clip: AudioClip): ClipSource {
  if (clip instanceof StreamAudioClip) return new StreamAudioSource(context, clip);
  const source = context.createBufferSource();
  source.buffer = clip;
  return source;
}
