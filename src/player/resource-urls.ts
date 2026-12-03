export function profileUrl(name: 'profile' | 'blocker-profile' | 'filter-profile'): string {
  return `/api/${name}`;
}

export function playerMediaUrl(file: string): string {
  return sharedMediaUrls.get(file) ?? '/media/' + file;
}

// Only explicitly warmed common UI has document-lifetime Blob URLs.
export const sharedMediaUrls = new Map<string, string>();
