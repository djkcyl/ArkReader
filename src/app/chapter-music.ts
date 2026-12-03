import type { ProgressLedger } from './reading-state';

export interface ChapterOption {
  id: string;
  name: string;
  state: 'current' | 'historical' | 'lookup' | 'unavailable' | 'unconfigured' | 'silent';
  reason: string;
}
interface RuleBase {
  description: string;
}
export type ChapterRule = RuleBase &
  (
    | { kind: 'default' }
    | { kind: 'fixed'; option: string }
    | { kind: 'clock'; utcOffsetHours: number; schedule: { startHour: number; option: string }[] }
    | { kind: 'count'; stories: string[]; schedule: { count: number; option: string }[] }
    | {
        kind: 'progress';
        random: boolean;
        entries: { id: string; option: string; stories: string[] | null }[];
      }
  );
export interface ChapterTrack extends ChapterOption {
  options: ChapterOption[];
  automatic: ChapterRule;
}
export interface ChapterAutoMemory {
  seen: string[];
  selected?: string;
}
export interface ChapterSelection {
  option: ChapterOption;
  note: string;
  memory?: ChapterAutoMemory;
}
export function chapterOptionAvailable(option: ChapterOption): boolean {
  return !['unavailable', 'unconfigured'].includes(option.state);
}
export function chooseChapterMusic(
  chapter: ChapterTrack,
  manual: string | undefined,
  reading: ProgressLedger,
  now: number,
  memory?: ChapterAutoMemory,
  random = Math.random,
): ChapterSelection {
  const fallback = chapter.options.find((v) => v.id === 'default')!;
  const rule = chapter.automatic;
  let id = 'default',
    note = rule.description,
    nextMemory: ChapterAutoMemory | undefined;
  if (manual) {
    id = manual;
    note = '已固定本章曲目';
  } else if (rule.kind === 'fixed') id = rule.option;
  else if (rule.kind === 'clock') {
    const hour = new Date(now + rule.utcOffsetHours * 3600000).getUTCHours();
    id = rule.schedule.filter((v) => v.startHour <= hour).at(-1)?.option ?? 'default';
  } else if (rule.kind === 'count') {
    const count = rule.stories.filter((id) => reading[id]?.complete).length;
    id =
      rule.schedule.find((v) => v.count === count)?.option ??
      rule.schedule.find((v) => v.count === 0)?.option ??
      'default';
    note = `已看完 ${count}/${rule.stories.length} 段，按原版档位选曲`;
  } else if (rule.kind === 'progress') {
    if (rule.entries.some((e) => e.stories === null)) note = '未能对应全部关卡剧情，使用默认曲目';
    else {
      const eligible = rule.entries.filter((e) => e.stories!.every((id) => reading[id]?.complete));
      const fresh = eligible.filter((e) => e.stories!.length && !memory?.seen.includes(e.id));
      const remembered = eligible.find((e) => e.id === memory?.selected);
      const chosen =
        (rule.random ? fresh[0] : fresh.at(-1)) ??
        remembered ??
        (rule.random
          ? eligible[Math.min(eligible.length - 1, Math.floor(random() * eligible.length))]
          : eligible.at(-1));
      id = chosen?.option ?? 'default';
      nextMemory = { seen: eligible.map((e) => e.id), selected: chosen?.id };
    }
  }
  let option = chapter.options.find((v) => v.id === id);
  if (!option || !chapterOptionAvailable(option)) {
    option = fallback;
    if (id !== 'default') note = '所选曲目当前不可用，使用默认曲目';
  }
  return { option, note, memory: nextMemory };
}

/** Recheck at the next boundary and after clock changes without polling per frame. */
export function chapterClockDelay(rule: ChapterRule, now: number): number | undefined {
  if (rule.kind !== 'clock') return;
  const day = 86400000;
  const position = (((now + rule.utcOffsetHours * 3600000) % day) + day) % day;
  const next = rule.schedule.map((e) => e.startHour * 3600000).find((t) => t > position) ?? day;
  return Math.min(60000, Math.max(40, next - position + 10));
}

export function chapterPreferences(value: unknown): {
  choices: Record<string, string>;
  automatic: Record<string, ChapterAutoMemory>;
} {
  const result = {
    choices: {} as Record<string, string>,
    automatic: {} as Record<string, ChapterAutoMemory>,
  };
  if (!value || typeof value !== 'object') return result;
  const object = value as Record<string, unknown>;
  const safe = (id: string) =>
    id.length > 0 && id.length < 512 && !['__proto__', 'constructor', 'prototype'].includes(id);
  if (object.choices && typeof object.choices === 'object')
    for (const [id, choice] of Object.entries(object.choices))
      if (safe(id) && typeof choice === 'string' && choice.length < 1024)
        result.choices[id] = choice;
  if (object.automatic && typeof object.automatic === 'object')
    for (const [id, record] of Object.entries(object.automatic)) {
      if (!safe(id) || !record || typeof record !== 'object') continue;
      const row = record as Record<string, unknown>;
      if (!Array.isArray(row.seen)) continue;
      result.automatic[id] = {
        seen: row.seen
          .filter((id): id is string => typeof id === 'string' && safe(id))
          .slice(0, 100),
        selected: typeof row.selected === 'string' && safe(row.selected) ? row.selected : undefined,
      };
    }
  return result;
}
