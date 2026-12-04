import { builtinMediaUrl } from '../app/builtin-interface';
export function profileUrl(name: 'profile' | 'blocker-profile' | 'filter-profile'): string {
  return `/api/${name}`;
}

export function playerMediaUrl(file: string): string {
  return sharedMediaUrls.get(file) ?? builtinMediaUrl(file);
}

// Only explicitly warmed common UI has document-lifetime Blob URLs.
export const sharedMediaUrls = new Map<string, string>();
