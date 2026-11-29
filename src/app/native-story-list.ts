import type { CatalogStory } from '../player/catalog-view';
import type { ProgressLedger } from './reading-state';
import {
  NativeCatalogPainter,
  nativeRect,
  placeAuthored,
  positionNative,
  type NativeArt,
  type NativePrefab,
} from './native-catalog-art';
import { catalogScroll } from './native-catalog-gestures';
import './native-story-list.css';

export interface NativeReview {
  kind: number;
  image?: string;
  color?: string;
  custom?: string;
  stories: Record<string, { summary?: string; image?: string }>;
}
interface Options {
  painter: NativeCatalogPainter;
  review: NativeReview;
  stories: CatalogStory[];
  images: Record<string, NativeArt>;
  summaries: Record<string, string>;
  reading: ProgressLedger;
  size: [number, number];
  position: number;
  rotated: () => boolean;
  scale: () => number;
  enabled: () => boolean;
  onScroll: (position: number) => void;
  onPlay: (story: string) => void;
}
const ACTIVITY = 'activity_review_detail_state',
  ROW = 'activity_review_item';
const MINI = 'mini_review_detail_state',
  CARD = 'story_review_mini_detail_item';
const node = (className: string) => {
  const result = document.createElement('div');
  result.className = className;
  return result;
};
function active(prefab: NativePrefab, name: string, value: boolean) {
  const path = prefab.nodes[''].bindings?.[name];
  if (path && prefab.nodes[path]) prefab.nodes[path].active = value;
}
function picture(prefab: NativePrefab, path: string | undefined, image: NativeArt | undefined) {
  if (!path || !prefab.nodes[path]) return;
  const target = prefab.nodes[path];
  if (image) {
    target.graphic = image;
    delete target.solid;
    target.color = { r: 1, g: 1, b: 1, a: 1 };
  } else {
    target.active = false;
  }
}
function tint(
  prefab: NativePrefab,
  name: string,
  color: { r: number; g: number; b: number; a: number },
) {
  const path = prefab.nodes[''].bindings?.[name];
  if (path && prefab.nodes[path]) prefab.nodes[path].color = { ...color };
}
function text(
  painter: NativeCatalogPainter,
  root: string,
  prefab: NativePrefab,
  path: string,
  value: string,
  size: [number, number],
  multiline = false,
) {
  const result = painter.text(root, path, value, size),
    profile = prefab.nodes[path].text!;
  if (multiline) {
    result.style.display = 'block';
    result.style.lineHeight = `${profile.size * painter.paragraphLineHeight(prefab.nodes[path].font) * profile.lineSpacing}px`;
    result.style.whiteSpace = 'pre-wrap';
    const lineHeight = parseFloat(result.style.lineHeight),
      bounds = nativeRect(prefab, path, size);
    result.style.height = `${Math.floor(bounds[3] / lineHeight) * lineHeight}px`;
  } else if (profile.bestFit && value) {
    const context = document.createElement('canvas').getContext('2d')!;
    const max = profile.maxSize ?? profile.size;
    context.font = `${max}px ${result.style.fontFamily}`;
    const bounds = nativeRect(prefab, path, size),
      measured = context.measureText(value).width;
    const fitted = Math.max(
      profile.minSize ?? 1,
      Math.min(max, Math.floor((max * bounds[2]) / Math.max(1, measured))),
    );
    result.style.fontSize = `${fitted}px`;
    result.style.lineHeight = `${(parseFloat(result.style.lineHeight) * fitted) / profile.size}px`;
    result.style.whiteSpace = 'nowrap';
  }
  return result;
}

export function renderNativeStoryList(options: Options): {
  root: HTMLElement;
  viewport: HTMLElement;
  ready: () => void;
} {
  const { painter, review, stories, images, summaries, reading, size } = options;
  const mini = review.kind === 2,
    page = mini ? MINI : ACTIVITY,
    prefab = painter.prefab(page);
  const root = node(
    `native-catalog-layer native-review-list ${mini ? 'native-review-columns' : 'native-review-rows'}`,
  );
  root.dataset.reviewKind = mini ? (review.custom ? 'custom' : 'mini') : 'activity';
  root.setAttribute('aria-label', '原版剧情列表');
  const viewportPath = mini
    ? 'panel_detail_scroll/detail_scroll_view/panel_viewport'
    : 'page_container/panel_detail_scroll/detail_scroll_view/panel_viewport';
  const scrollPath = mini
    ? 'panel_detail_scroll/detail_scroll_view'
    : 'page_container/panel_detail_scroll/detail_scroll_view';
  const contentPath = viewportPath + '/panel_content';
  const viewport = node('native-review-viewport'),
    content = node('native-review-content');
  placeAuthored(viewport, prefab, viewportPath, size);
  viewport.style.overflowX = mini ? 'auto' : 'hidden';
  viewport.style.overflowY = mini ? 'hidden' : 'auto';
  const bounds = nativeRect(prefab, viewportPath, size),
    template = painter.prefab(mini ? CARD : ROW);
  const grid = prefab.nodes[contentPath].grid;
  const spacing = mini
    ? Number(prefab.nodes[contentPath].settings?.spacing ?? 0)
    : (grid?.spacing.y ?? 0);
  const cell: [number, number] = mini ? template.size : [grid!.cell.x, grid!.cell.y];
  content.style.gap = `${spacing}px`;
  if (mini) {
    content.style.height = `${bounds[3]}px`;
    content.style.alignItems = 'center';
  } else {
    content.style.alignItems = 'center';
    content.style.width = '100%';
  }
  const color = /^[\da-f]{6}$/i.test(review.color ?? '') ? review.color! : 'ffffff';
  const theme = {
    r: parseInt(color.slice(0, 2), 16) / 255,
    g: parseInt(color.slice(2, 4), 16) / 255,
    b: parseInt(color.slice(4, 6), 16) / 255,
    a: 1,
  };
  for (const story of stories) {
    const row = node('native-review-item');
    row.dataset.story = story.id;
    row.style.width = `${cell[0]}px`;
    row.style.height = `${cell[1]}px`;
    const read = !!reading[story.id];
    if (mini) {
      const image = images[review.stories[story.id]?.image ?? ''];
      painter.withPrefab(
        CARD,
        (p) => {
          active(p, 'unlockView', false);
          active(p, 'newTag', !read && !review.custom);
          active(p, 'newBg', !read);
          active(p, 'titlePanel', !review.custom);
          tint(p, 'newTag', theme);
          tint(p, 'newBg', theme);
          tint(p, 'decoText', { ...theme, a: theme.a * 0.75 });
          picture(p, p.nodes[''].bindings?.charImage, image);
        },
        (p) => {
          row.append(painter.graphics(CARD, '', cell));
          const title = p.nodes[''].bindings!.titleName;
          row.append(text(painter, CARD, p, title, story.title ?? '', cell));
          if (!read && !review.custom) {
            const label = p.nodes[''].bindings?.newText;
            if (label) {
              const labelNode = text(painter, CARD, p, label, '未读', cell);
              labelNode.style.color = (theme.r + theme.g + theme.b) / 3 > 0.65 ? '#313131' : '#fff';
              row.append(labelNode);
            }
          }
        },
      );
      if (review.custom) {
        painter.withPrefab(
          review.custom,
          (p) => {
            active(p, 'newTag', !read);
            active(p, 'readBg', read);
            active(p, 'readMask', read);
            active(p, 'unreadBg', !read);
            picture(p, p.nodes[''].bindings?.charImg, image);
          },
          () => row.append(painter.graphics(review.custom!, '', cell)),
        );
      }
    } else {
      painter.withPrefab(
        ROW,
        (p) => active(p, 'unlockItem', false),
        (p) => {
          row.append(painter.graphics(ROW, '', cell));
          const bindings = p.nodes[''].bindings!;
          row.append(
            text(painter, ROW, p, bindings.titleCode, story.code ?? '', cell),
            text(painter, ROW, p, bindings.titleName, story.title ?? '', cell),
            text(painter, ROW, p, bindings.storyTag, story.tag ?? '', cell),
            text(painter, ROW, p, bindings.storyInfo, summaries[story.id] ?? '', cell, true),
          );
        },
      );
    }
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'native-catalog-hit native-review-play';
    button.setAttribute(
      'aria-label',
      `播放 ${[story.code, story.title, story.tag].filter(Boolean).join(' / ')}`,
    );
    placeAuthored(button, template, mini ? 'story_info' : 'play_btn', cell);
    button.onclick = () => {
      if (options.enabled()) options.onPlay(story.id);
    };
    row.append(button);
    content.append(row);
  }
  viewport.append(content);
  root.append(viewport);
  if (!mini) {
    root.append(
      painter.graphics(
        page,
        scrollPath + '/mack_container',
        size,
        (path) => !path.startsWith(scrollPath + '/mack_container/scrollbar'),
      ),
    );
  }
  if (mini) {
    const banner = prefab.nodes[''].bindings!.chapterTitleImage;
    painter.withPrefab(
      MINI,
      (p) => picture(p, banner, images[review.image ?? '']),
      () => root.append(painter.graphics(MINI, banner, size)),
    );
  }
  const motion = catalogScroll(
    viewport,
    mini ? 'x' : 'y',
    options.rotated,
    options.scale,
    options.enabled,
    [viewport],
    prefab.nodes[scrollPath].scroll,
  );
  let updateBar = () => {};
  if (!mini) {
    const barPath = scrollPath + '/mack_container/scrollbar';
    const bounds = nativeRect(prefab, barPath, size),
      track = node('native-review-scrollbar'),
      thumb = node('native-review-scrollbar-thumb');
    const color = prefab.nodes[barPath + '/Sliding Area/Handle'].color!;
    thumb.style.backgroundColor = `rgba(${color.r * 255},${color.g * 255},${color.b * 255},${color.a})`;
    positionNative(track, [bounds[0] - 8, bounds[1], bounds[2] + 16, bounds[3]]);
    thumb.style.width = `${bounds[2]}px`;
    thumb.style.left = '8px';
    track.setAttribute('role', 'scrollbar');
    track.setAttribute('aria-label', '剧情列表滚动');
    track.setAttribute('aria-orientation', 'vertical');
    track.tabIndex = 0;
    track.append(thumb);
    root.append(track);
    updateBar = () => {
      const extent = Math.max(0, viewport.scrollHeight - viewport.clientHeight),
        length = bounds[3],
        handle = Math.max(
          12,
          (length * viewport.clientHeight) / Math.max(1, viewport.scrollHeight),
        );
      track.hidden = extent <= 0;
      thumb.style.height = `${Math.min(length, handle)}px`;
      thumb.style.transform = `translateY(${extent ? Math.max(0, Math.min(1, viewport.scrollTop / extent)) * (length - handle) : 0}px)`;
      track.setAttribute('aria-valuemin', '0');
      track.setAttribute('aria-valuemax', String(Math.round(extent)));
      track.setAttribute('aria-valuenow', String(Math.round(viewport.scrollTop)));
    };
    let drag: { id: number; origin: number; position: number } | undefined;
    const point = (event: PointerEvent) => (options.rotated() ? -event.clientX : event.clientY);
    track.onpointerdown = (event) => {
      if (event.button !== 0 || !event.isPrimary || !options.enabled()) return;
      event.preventDefault();
      event.stopPropagation();
      drag = { id: event.pointerId, origin: point(event), position: viewport.scrollTop };
      track.setPointerCapture(event.pointerId);
    };
    track.onpointermove = (event) => {
      if (!drag || drag.id !== event.pointerId) return;
      const extent = viewport.scrollHeight - viewport.clientHeight,
        handle = parseFloat(thumb.style.height);
      motion.scrollTo(
        drag.position +
          (((point(event) - drag.origin) / options.scale()) * extent) /
            Math.max(1, bounds[3] - handle),
        0,
      );
      updateBar();
    };
    for (const event of ['pointerup', 'pointercancel', 'lostpointercapture'])
      track.addEventListener(event, () => {
        drag = undefined;
      });
    track.onkeydown = (event) => {
      const extent = viewport.scrollHeight - viewport.clientHeight,
        from = viewport.scrollTop;
      const next =
        event.key === 'Home'
          ? 0
          : event.key === 'End'
            ? extent
            : event.key === 'PageDown'
              ? from + viewport.clientHeight
              : event.key === 'PageUp'
                ? from - viewport.clientHeight
                : event.key === 'ArrowDown'
                  ? from + 40
                  : event.key === 'ArrowUp'
                    ? from - 40
                    : undefined;
      if (next !== undefined) {
        event.preventDefault();
        motion.scrollTo(next, 120);
      }
    };
  }
  viewport.addEventListener(
    'scroll',
    () => {
      options.onScroll(mini ? viewport.scrollLeft : viewport.scrollTop);
      updateBar();
    },
    { passive: true },
  );
  return {
    root,
    viewport,
    ready: () => {
      motion.scrollTo(options.position, 0);
      updateBar();
    },
  };
}
