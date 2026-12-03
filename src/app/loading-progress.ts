import type { OperationStatus } from './resource-api';
export type LoadingState = Pick<OperationStatus, 'phase' | 'message' | 'done' | 'total'> &
  Partial<OperationStatus> & { detail?: string };

/** The backend owns planning/download/conversion; decoding finishes the graph. */
export function loadingProgress(previous: number, state: LoadingState): number {
  let value = state.overallProgress;
  if (state.phase === 'decode')
    value = 0.9 + 0.09 * (state.total ? Math.min(1, state.done / state.total) : 0);
  else if (state.phase === 'seek')
    value = 0.99 + 0.009 * (state.total ? Math.min(1, state.done / state.total) : 0);
  else if (state.phase === 'started') value = 1;
  return Math.max(previous, Math.max(0, Math.min(1, Number.isFinite(value) ? value! : 0)));
}
