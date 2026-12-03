import type { CatalogData } from '../player/catalog-view';
import type { NativeReview } from './native-story-list';

export interface ChapterDetail {
  id: string;
  group: string;
  name: string;
  kind: number;
  year: number;
  order: number;
  kv: string;
  title: string;
  deco?: string;
  background?: string;
  scene?: string;
  description: string;
  music?: string;
  video: boolean;
  generated?: { coverUrl?: string; category: string };
}

/** Supplemental navigation stays separate from the publisher's storylines. */
export function supplementalDetails(
  catalog: CatalogData,
  authored: Record<string, ChapterDetail>,
  reviews: Record<string, NativeReview>,
): Record<string, ChapterDetail> {
  const present = new Set(Object.values(authored).map((set) => set.group));
  const result: Record<string, ChapterDetail> = {};
  for (const [order, group] of (catalog.groups ?? []).entries()) {
    const review = reviews[group.id];
    if (
      present.has(group.id) ||
      !group.stories.length ||
      !review ||
      ![1, 2, 3].includes(review.kind)
    )
      continue;
    const id = `reader-detail:${group.id}`;
    result[id] = {
      id,
      group: group.id,
      name: group.name,
      kind: review.kind === 3 ? 0 : review.kind === 2 ? 2 : 1,
      year: 0,
      order,
      kv: '',
      title: '',
      description: '',
      video: false,
      generated: {
        category: group.category,
        coverUrl:
          group.cover ??
          (group.hasCover ? '/api/catalog-art/' + encodeURIComponent(group.id) : undefined),
      },
    };
  }
  return result;
}

export function supplementalDescription(
  detail: ChapterDetail,
  catalog: CatalogData,
  summaries: Record<string, string>,
): string {
  const group = catalog.groups?.find((g) => g.id === detail.group);
  const category = catalog.categories?.find((c) => c.id === group?.category)?.name ?? '剧情回顾';
  const opening = group?.stories.find((story) => summaries[story.id]?.trim());
  const text = [`${category} · 共 ${group?.stories.length ?? 0} 段剧情`];
  if (opening)
    text.push(
      `开篇概要 · ${opening.code || opening.title || opening.label}\n${summaries[opening.id].trim()}`,
    );
  else text.push('查看本章收录的全部剧情。');
  return text.join('\n\n');
}
