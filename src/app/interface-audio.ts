import { playerMediaUrl } from '../player/resource-urls';
import { audioLevels } from './audio-levels';
import { sharedUiJson, sharedUiTask } from './ui-resources';

let shared: InterfaceAudio | undefined;
export function applicationInterfaceAudio() {
  return (shared ??= new InterfaceAudio());
}

interface Cue {
  key: string;
  url: string;
  volume: number;
  pitch: number;
}
interface AudioProfile {
  cues: Record<string, Cue>;
  bindings: Record<string, { cue: string | null; source: string }>;
}
/** Unscaled UI audio has its own lifetime and bus; story pause, stop and seeking
 * must neither suspend a confirmation click nor replay earlier UI sounds. */
export class InterfaceAudio {
  context?: AudioContext;
  master?: GainNode;
  private profile?: AudioProfile;
  private buffers = new Map<string, AudioBuffer>();
  private sources = new Set<AudioBufferSourceNode>();
  private volume = 1;
  private pending = 0;
  constructor() {
    this.volume = audioLevels.get('ui') / 100;
    const unlisten = audioLevels.subscribe((channel, value) => {
      if (channel === 'ui') this.setVolume(value / 100);
    });
    window.addEventListener('blur', () => this.stop());
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) this.stop();
    });
    window.addEventListener('pagehide', (event) => {
      this.stop();
      if (event.persisted) void this.context?.suspend().catch(() => {});
      else {
        unlisten();
        void this.context?.close();
      }
    });
  }
  async load(signal?: AbortSignal): Promise<void> {
    signal?.throwIfAborted();
    if (this.profile) return;
    return sharedUiTask(
      'interface-audio',
      async (signal) => {
        const profile = await sharedUiJson<AudioProfile>('native-ui-audio.json', signal);
        this.context ??= new AudioContext();
        this.master ??= this.context.createGain();
        this.master.gain.value = this.volume;
        this.master.connect(this.context.destination);
        const buffers = new Map<string, AudioBuffer>();
        await Promise.all(
          Object.entries(profile.cues).map(async ([name, cue]) => {
            const response = await fetch(playerMediaUrl(cue.url.split('/').at(-1)!), { signal });
            if (!response.ok) throw Error('交互音效加载失败：' + cue.key);
            const buffer = await this.context!.decodeAudioData(await response.arrayBuffer());
            signal.throwIfAborted();
            buffers.set(name, buffer);
          }),
        );
        signal.throwIfAborted();
        this.buffers = buffers;
        this.profile = profile;
      },
      signal,
    );
  }
  unlock() {
    if (!this.context || this.context.state === 'running' || this.context.state === 'closed')
      return Promise.resolve();
    return this.context.resume().catch(() => {});
  }
  setVolume(value: number) {
    this.volume = Math.max(0, Math.min(1, value));
    if (this.master) this.master.gain.setValueAtTime(this.volume, this.context!.currentTime);
  }
  play(role: string) {
    const pending = ++this.pending;
    if (this.context && this.context.state !== 'running' && this.context.state !== 'closed') {
      void this.unlock().then(() => {
        if (pending === this.pending && this.context?.state === 'running') this.start(role);
      });
    } else this.start(role);
  }
  private start(role: string) {
    const name = role.startsWith('shell.') ? role.slice(6) : this.profile?.bindings[role]?.cue;
    const cue = name ? this.profile?.cues[name] : undefined,
      buffer = name ? this.buffers.get(name) : undefined;
    if (!cue || !buffer || !this.context || this.context.state !== 'running' || document.hidden)
      return;
    const source = this.context.createBufferSource(),
      gain = this.context.createGain();
    source.buffer = buffer;
    source.playbackRate.value = cue.pitch;
    gain.gain.value = cue.volume;
    source.connect(gain);
    gain.connect(this.master!);
    this.sources.add(source);
    source.onended = () => {
      source.disconnect();
      gain.disconnect();
      this.sources.delete(source);
    };
    source.start();
    document.dispatchEvent(
      new CustomEvent('arkreader-ui-audio', {
        detail: { role, cue: name, key: cue.key, volume: cue.volume * this.volume },
      }),
    );
  }
  stop() {
    this.pending++;
    for (const source of this.sources) {
      try {
        source.stop();
      } catch {}
    }
  }
}

interface Target {
  element: HTMLElement;
  role: string;
  disabledAudio?: boolean;
  phase?: 'activate' | 'change' | 'explicit';
}
const applicationSurfaces =
  '#intro,.desktop-page,.desktop-rail,#app-loading,#home-music-panel,#home-music-button,#operator-filter-dialog,#version-notice,.ark-select-options';
function targetFor(target: EventTarget | null): Target | undefined {
  if (!(target instanceof Element) || target.closest('[inert],[hidden]')) return;
  const settings = document.getElementById('reading-settings') as HTMLDialogElement | null;
  const mode = settings?.open
    ? settings.classList.contains('reader-settings-native')
      ? 'reader'
      : 'normal'
    : document.getElementById('stage')?.classList.contains('reader-active')
      ? 'reader'
      : 'normal';
  const skip = target.closest<HTMLDialogElement>('#skip-confirm');
  if (skip?.open && !skip.dataset.audioClosing)
    return {
      element: target.closest<HTMLButtonElement>('button') ?? skip,
      role: target.closest('#confirm-skip') ? 'normal.skip-confirm' : 'normal.skip-cancel',
    };
  let element = target.closest<HTMLElement>(
    'button,input,select,summary,a[href],[role="button"],[role="tab"]',
  );
  const label = target.closest('label');
  if (label?.control instanceof HTMLInputElement && !element?.matches('button,a[href]'))
    element = label.control;
  if (!element) {
    if (target === settings && settings.open && !settings.dataset.audioClosing)
      return { element: settings, role: mode + '.settings-background' };
    return;
  }
  if (element.closest('[data-audio-closing]')) return;
  let role: string | undefined;
  const id = element.id;
  if (element.matches('.search-log-row'))
    return { element, role: 'normal.log-back', phase: 'explicit' };
  if (['settings', 'auto', 'auto-speed', 'skip', 'hide', 'reader-mode'].includes(id))
    role = mode + '.' + id;
  else if (id === 'close-settings') role = mode + '.settings-close';
  else if (id === 'log') role = 'normal.log';
  else if (id === 'close-log') role = 'normal.log-back';
  else if (element.closest('#choices'))
    return { element, role: 'normal.choice', disabledAudio: true };
  else if (element.closest('.reader-live-decision')) role = 'reader.choice';
  else if (element.matches('.reader-top')) role = 'reader.top';
  else if (element.matches('[data-quick-speed]')) role = 'normal.quick-speed';
  else if (element.matches('input[name="dialog-size"]')) role = 'normal.font';
  else if (element.matches('input[name="reader-font"]')) role = 'reader.font';
  else if (element.matches('input[name="reader-spacing"]')) role = 'reader.spacing';
  else if (element.matches('input[name="reader-alpha"]')) role = 'reader.alpha';
  else if (id === 'reader-show-characters') role = 'reader.pure';
  else if (['native-story-settings-tab', 'native-playback-settings-tab'].includes(id))
    role = 'settings.tab';
  else if (['high-res-rt', 'quick-skip-decisions'].includes(id)) role = 'settings.toggle';
  else if (['pause', 'window-full', 'full', 'share-story'].includes(id)) role = 'settings.action';
  else if (id === 'resume') role = 'prompt.ok';
  else if (id === 'script-close') role = 'shell.cancel';
  else if (
    id === 'script-toggle' ||
    (element.matches('button,summary') && element.closest('#script-panel'))
  )
    role = 'shell.tab';
  else if (['end-continue', 'error-retry', 'resume-continue', 'action-confirm-accept'].includes(id))
    role = 'prompt.confirm';
  else if (['library', 'error-library', 'resume-restart', 'action-confirm-cancel'].includes(id))
    role = 'prompt.cancel';
  else if (['leave-story', 'catalog-back', 'load-cancel', 'cache-cancel'].includes(id))
    role = 'shell.cancel';
  else if (
    element.matches(
      'input[type="checkbox"],input[type="radio"],select,[role="option"],[data-unlimited],.search-range-clear,#operator-filter-reset',
    ) &&
    element.closest(applicationSurfaces)
  )
    role = 'shell.checkbox';
  else if (element.matches('[role="tab"],[data-page],.archive-tab')) role = 'shell.tab';
  else if (
    element.matches(
      '#home-music-close,[data-action="cancel"],.audio-return,.native-catalog-navigation',
    ) &&
    element.closest(applicationSurfaces)
  )
    role = 'shell.cancel';
  else if (element.matches('.ark-select-button'))
    role = element.getAttribute('aria-expanded') === 'true' ? 'shell.cancel' : 'shell.default';
  else if (element.matches('.brand a[href]')) role = 'shell.tab';
  else if (
    element.matches('button,summary,a[href],[role="button"]') &&
    element.closest(applicationSurfaces)
  )
    role = 'shell.default';
  if (!role) return;
  const phase = role.startsWith('shell.')
    ? element.matches('.ark-select-button')
      ? 'explicit'
      : element.matches('input[type="checkbox"],input[type="radio"],select')
        ? 'change'
        : 'activate'
    : undefined;
  return { element, role, phase };
}

export function mountInterfaceSounds(audio: InterfaceAudio) {
  // A label's forwarded click has detail=0, just like keyboard activation.
  // Identify that dispatch itself instead of guessing from press duration.
  const forwarded = new WeakSet<Element>();
  const enabled = (item: Target) =>
    item.disabledAudio || !item.element.matches(':disabled,[aria-disabled="true"]');
  const play = (item: Target | undefined) => {
    if (item && enabled(item)) audio.play(item.role);
  };
  document.addEventListener(
    'pointerdown',
    (event) => {
      if (!event.isTrusted || !event.isPrimary) return;
      audio.unlock();
      const item = targetFor(event.target);
      if (item && !item.phase && (event.button === 0 || item.disabledAudio)) {
        play(item);
      }
    },
    true,
  );
  document.addEventListener(
    'keydown',
    (event) => {
      if (event.isTrusted) void audio.unlock();
    },
    true,
  );
  document.addEventListener(
    'click',
    (event) => {
      if (!event.isTrusted) return;
      const label = event.target instanceof Element ? event.target.closest('label') : null;
      if (label?.control && event.target !== label.control) {
        const control = label.control;
        forwarded.add(control);
        setTimeout(() => forwarded.delete(control), 0);
      }
      const item = targetFor(event.target);
      if (!item || !enabled(item) || forwarded.has(item.element)) return;
      if (item.phase === 'activate') {
        // Capture before handlers remove/disable the control, but let cancelled
        // drag clicks finish propagating before deciding whether it activated.
        setTimeout(() => {
          if (!event.defaultPrevented || item.element.matches('a[href]')) audio.play(item.role);
        }, 0);
      } else if (!item.phase && event.detail === 0) play(item);
    },
    true,
  );
  document.addEventListener(
    'change',
    (event) => {
      if (!event.isTrusted) return;
      const item = targetFor(event.target);
      if (item?.phase === 'change') play(item);
    },
    true,
  );
  document.addEventListener('native-ui-activate', (event) => play(targetFor(event.target)), true);
  document.addEventListener(
    'cancel',
    (event) => {
      const dialog = event.target;
      if (
        !(dialog instanceof HTMLDialogElement) ||
        !dialog.open ||
        dialog.inert ||
        dialog.dataset.audioClosing
      )
        return;
      if (dialog.id === 'skip-confirm') audio.play('normal.skip-cancel');
      if (dialog.id === 'reading-settings')
        audio.play(
          (dialog.classList.contains('reader-settings-native') ? 'reader' : 'normal') +
            '.settings-close',
        );
      if (dialog.id === 'history') audio.play('normal.log-back');
      if (dialog.id === 'resume-prompt') audio.play('prompt.cancel');
      if (dialog.id === 'operator-filter-dialog') audio.play('shell.cancel');
    },
    true,
  );
}
