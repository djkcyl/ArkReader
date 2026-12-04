import type { Pack } from '../player/runtime';
import { chapterPreferences, type ChapterAutoMemory } from './chapter-music';
import { prepareRemoteOperation, type OperationStatus } from './resource-api';

export interface MusicTrack {
  id: string;
  name: string;
  backgrounds: string[];
}
export interface MusicCatalog {
  version: string | null;
  default: string | null;
  tracks: MusicTrack[];
}
export interface MusicPack {
  id: string;
  name: string;
  intro: string;
  loop: string;
  volume: number;
  crossfade?: number;
  delay?: number;
  assets: Pack['assets'];
}
export const storageKey = 'arkreader.homeMusic';

export async function prepareMusic(
  id: string,
  signal: AbortSignal,
  update: (value: OperationStatus<MusicPack>) => void,
  chapter = false,
  option?: string,
): Promise<MusicPack> {
  return prepareRemoteOperation<MusicPack>(
    `/api/${chapter ? 'chapter-music' : 'home-music'}/${encodeURIComponent(id)}/prepare`,
    chapter ? { option: option ?? 'default' } : {},
    signal,
    update,
    true,
  );
}
export interface MusicSettings {
  enabled: boolean;
  followChapter: boolean;
  volume: number;
  track: string;
  chapters: { choices: Record<string, string>; automatic: Record<string, ChapterAutoMemory> };
}
export function musicSettings(): MusicSettings {
  const value: MusicSettings = {
    enabled: true,
    followChapter: true,
    volume: 0.25,
    track: '',
    chapters: chapterPreferences(undefined),
  };
  try {
    const saved = JSON.parse(localStorage.getItem(storageKey) ?? '{}');
    value.enabled = saved.enabled !== false;
    value.followChapter = saved.followChapter !== false;
    value.chapters = chapterPreferences(saved.chapters);
    if (typeof saved.track === 'string') value.track = saved.track;
    if (typeof saved.volume === 'number' && Number.isFinite(saved.volume))
      value.volume = Math.max(0, Math.min(1, saved.volume));
  } catch {}
  return value;
}
export function saveMusicSettings(value: MusicSettings) {
  try {
    localStorage.setItem(storageKey, JSON.stringify(value));
  } catch {}
}
