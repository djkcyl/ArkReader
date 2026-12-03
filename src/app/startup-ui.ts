import { preloadCommonUi, type UiPreloadProgress } from './ui-resources';
import { prepareApplicationControls } from './native-controls';
import { applicationInterfaceAudio } from './interface-audio';

/** Warm code and common UI, never construct a hidden player/CG scene. */
export async function prepareStartupUi(
  signal: AbortSignal,
  progress: (p: UiPreloadProgress) => void,
) {
  const modules = Promise.all([import('./native-catalog'), import('../player/playback-resources')]);
  void modules.catch(() => {});
  let done = 0,
    total = 3;
  await preloadCommonUi(signal, (p) => {
    done = p.done;
    total = p.total + 3;
    progress({ ...p, total });
  });
  progress({ done, total, resource: '按钮、弹窗和字体' });
  await prepareApplicationControls(signal);
  signal.throwIfAborted();
  progress({ done: ++done, total, resource: '交互音效' });
  await applicationInterfaceAudio().load(signal);
  signal.throwIfAborted();
  progress({ done: ++done, total, resource: '目录与播放器界面模块' });
  await modules;
  signal.throwIfAborted();
  progress({ done: ++done, total, resource: '共用界面已就绪' });
}
