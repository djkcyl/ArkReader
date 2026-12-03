import type { Pack } from '../player/runtime';
import { confirmAction } from './action-confirm';

/** Only called when entering playback; preparing a next-story slot is silent. */
export async function confirmPlaybackWarnings(
  pack: Pack,
  signal: AbortSignal,
  title: string,
  acceptGesture: () => void,
): Promise<boolean> {
  const warnings = pack.warnings ?? [];
  if (!warnings.length) return true;
  const details = warnings.map((warning) => {
    const resources = warning.resources ?? [];
    const names = resources
      .slice(0, 3)
      .map((key) => (key.length > 96 ? key.slice(0, 93) + '…' : key))
      .join('、');
    return (
      warning.message +
      (names ? `\n${names}${resources.length > 3 ? ` 等 ${resources.length} 项` : ''}` : '')
    );
  });
  return confirmAction('播放前检查提示', [title, ...details].join('\n\n'), '继续播放', {
    signal,
    cancelLabel: '返回目录',
    acceptGesture,
  });
}
