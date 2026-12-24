import { prepareRemoteOperation } from '../app/resource-api';
import type { LoadingState } from '../app/loading-progress';
import { inspectScript, ScriptCompatibilityError } from '../core/script-compatibility';
import { unsupportedStandaloneHostCommands } from '../core/story-host-requirements';
import { parseScript } from '../core/parser';
import { requirePackResources } from '../core/pack-resources';
import { StoryAudio } from './audio';
import { StageRenderer } from './renderer';
import type { Pack } from './runtime';

/** One prepared segment. Ownership moves from the single next-slot to playback;
 * cancellation releases decoded audio, images, fonts and GPU resources. */
export class PlaybackResources {
  readonly controller = new AbortController();
  readonly audio = new StoryAudio();
  readonly renderer = new StageRenderer(document.createElement('canvas'));
  readonly task: Promise<Pack>;
  ready = false;
  prepared = false;
  private beginDecoding!: () => void;
  private readonly decodeRequested: Promise<void>;
  state?: LoadingState;
  progress?: (state: LoadingState) => void;
  constructor(
    readonly story: string,
    deferDecoding = false,
  ) {
    this.decodeRequested = new Promise((resolve) => {
      this.beginDecoding = resolve;
    });
    if (!deferDecoding) this.activate();
    if (this.renderer.desktopGraphics) {
      try {
        this.renderer.highResolutionRT = localStorage.getItem('arkreader.highResRT') !== '0';
      } catch {
        /* Use the desktop high preset. */
      }
    }
    this.task = this.load().catch((error) => {
      void this.dispose();
      throw error;
    });
    // A background failure is reported only if that segment is requested.
    void this.task.catch(() => {});
  }
  private report(state: LoadingState): void {
    this.state = state;
    this.progress?.(state);
  }
  /** Small-memory devices prefetch the same validated pack, but decode it only
   * after the previous renderer has released its pixels and audio. */
  activate(): void {
    this.beginDecoding();
  }
  private async load(): Promise<Pack> {
    const signal = this.controller.signal;
    const pack = await prepareRemoteOperation<Pack>(
      '/api/prepare',
      { story: this.story },
      signal,
      (state) => this.report(state),
    );
    signal.throwIfAborted();
    const compatibility = inspectScript(pack.script, pack.variables);
    if (compatibility.status === 'unsupported')
      throw new ScriptCompatibilityError({
        ...compatibility,
        resourceVersion: pack.version,
        clientVersion: pack.clientVersion,
      });
    requirePackResources(pack);
    const external = unsupportedStandaloneHostCommands(parseScript(pack.script, pack.variables));
    if (external.length)
      throw new Error(
        `此剧情需要播放器之外的场景或信号：${external.map((c) => `${c.name}（第 ${c.line} 行）`).join('、')}`,
      );
    this.prepared = true;
    await this.decodeRequested;
    signal.throwIfAborted();
    let audioDone = 0,
      rendererDone = 0,
      rendererTotal = 1,
      resource = '';
    const audioTotal = Object.values(pack.assets).filter(
      (a) => a.kind === 'audio' || (a.kind === 'video' && a.audio),
    ).length;
    const report = () =>
      this.report({
        phase: 'decode',
        message: '加载与解码画面、声音…',
        resource,
        done: audioDone + rendererDone,
        total: audioTotal + rendererTotal,
      });
    const results = await Promise.allSettled(
      [
        this.renderer.load(pack, signal, (done, total, current) => {
          rendererDone = done;
          rendererTotal = total;
          resource = current;
          report();
        }),
        this.audio.load(pack, signal, (done, _total, current) => {
          audioDone = done;
          resource = current;
          report();
        }),
      ].map((task) =>
        task.catch((error) => {
          this.controller.abort(error);
          throw error;
        }),
      ),
    );
    for (const result of results) if (result.status === 'rejected') throw result.reason;
    signal.throwIfAborted();
    this.ready = true;
    return pack;
  }
  dispose(): Promise<void> {
    this.progress = undefined;
    this.controller.abort();
    this.beginDecoding();
    this.renderer.dispose();
    return this.audio.close();
  }
}
