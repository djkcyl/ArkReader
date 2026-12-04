import { preloadCommonUi, type UiPreloadProgress } from './ui-resources';
import { prepareApplicationControls } from './native-controls';
import { applicationInterfaceAudio } from './interface-audio';

/** Only the controls actually used by the first page hold up entry. */
export async function prepareStartupUi(
  signal: AbortSignal,
  progress: (p: UiPreloadProgress) => void,
) {
  let done = 0;
  const total = 2;
  progress({ done, total, resource: '目录控件、字体与操作音效' });
  await Promise.all([
    prepareApplicationControls(signal).then(() => {
      signal.throwIfAborted();
      progress({ done: ++done, total, resource: '目录控件与字体' });
    }),
    applicationInterfaceAudio()
      .load(signal)
      .then(() => {
        signal.throwIfAborted();
        progress({ done: ++done, total, resource: '操作音效' });
      }),
  ]);
}

/** Keep later navigation warm, yielding to playback and source changes. */
export function warmRemainingUi() {
  let controller: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let complete = false;
  let playing = false;
  const stop = () => {
    clearTimeout(timer);
    controller?.abort();
    controller = undefined;
  };
  const schedule = () => {
    stop();
    if (
      complete ||
      playing ||
      document.hidden ||
      document.body.matches('.playing,.resource-loading')
    )
      return;
    timer = setTimeout(() => {
      const run = new AbortController();
      controller = run;
      void preloadCommonUi(run.signal, () => {}, true)
        .then(() => {
          complete = true;
        })
        .catch((error) => {
          if (!run.signal.aborted) console.warn('Common UI preload:', error);
        });
    }, 300);
  };
  document.addEventListener('arkreader-playback-state', (event) => {
    playing = !!(event as CustomEvent).detail.playing;
    schedule();
  });
  document.addEventListener('visibilitychange', schedule);
  document.addEventListener('arkreader-resource-source-changed', stop);
  document.addEventListener('arkreader-before-close', stop);
  window.addEventListener('pagehide', stop);
  schedule();
}
