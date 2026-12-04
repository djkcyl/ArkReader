import type { CatalogData, CatalogStory } from '../player/catalog-view';
import type { PlaybackTarget } from '../player/restore-position';
import { searchStories, pauseSearchIndex, type OperationStatus } from './resource-api';
import { SearchRangeFilter } from './search-range-filter';
import type { SearchLine } from '../core/story-search';
import { bindReviewJump } from '../player/review-jump';
import { setControlLabel } from '../player/control-label';
import './story-search.css';

interface SearchGroup {
  id: string;
  titleMatch: boolean;
  script?: string | null;
  lineCount: number;
  lines: SearchLine[];
}
interface Results {
  groups: SearchGroup[];
  total: number;
  storyTotal: number;
  offset: number;
  indexed: number;
  failures: { id: string; label: string; error: string }[];
  matches: Record<string, number>;
  complete: boolean;
  indexedTotal: number;
  catalogTotal: number;
  indexing: OperationStatus | null;
}
const PAGE_SIZE = 20;
const node = <K extends keyof HTMLElementTagNameMap>(tag: K, text = '', cls = '') => {
  const value = document.createElement(tag);
  value.textContent = text;
  value.className = cls;
  return value;
};
const button = (label: string, action: () => void) => {
  const value = node('button', label);
  value.type = 'button';
  value.onclick = action;
  return value;
};
export const matchesStoryTitle = (story: CatalogStory, query: string) => {
  const haystack =
    `${story.label} ${story.id} ${story.subtitle ?? ''} ${story.operator?.name ?? ''} ${story.operator?.appellation ?? ''}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => haystack.includes(word));
};

export class StorySearchView {
  readonly root = node('section', '', 'story-search-results');
  private scope = 'all';
  private query = '';
  private key = '';
  private stories: CatalogStory[] = [];
  private range: SearchRangeFilter;
  private memoryIds?: Set<string>;
  private request?: AbortController;
  private moreRequests = new Set<AbortController>();
  private offset = 0;
  private list = node('div', '', 'search-hits');
  private status = node('p', '', 'search-status');
  private controls = node('div', '', 'search-controls');
  private pages = node('div', '', 'search-pages');
  private feedback = node('div');
  private cards = new Map<string, { signature: string; node: HTMLElement }>();
  private indexProgress = '';
  private indexBar = node('progress', '', 'search-index-bar');
  private cancel = button('暂停搜索', () => {
    this.stop();
    this.status.textContent = ['正文搜索已暂停', this.indexProgress].filter(Boolean).join(' · ');
    this.indexBar.setAttribute(
      'aria-valuetext',
      this.indexProgress ? `已暂停，${this.indexProgress}` : '已暂停',
    );
    this.feedback.replaceChildren(button('继续搜索', () => void this.run()));
  });
  constructor(
    private open: (id: string) => void,
    private play: (id: string, target: PlaybackTarget) => void,
    private categoryChanged: (category: string) => void = () => {},
  ) {
    const label = node('label');
    label.append(node('span', '匹配内容', 'search-filter-label'));
    const select = node('select');
    select.setAttribute('aria-label', '匹配内容');
    for (const [id, title] of [
      ['all', '全部内容'],
      ['title', '标题与干员资料'],
      ['text', '正文'],
      ['speaker', '发言人'],
    ]) {
      const option = node('option', title);
      option.value = id;
      select.append(option);
    }
    select.onchange = () => {
      this.scope = select.value;
      this.offset = 0;
      this.range.invalidate();
      void this.run();
    };
    label.append(select);
    this.range = new SearchRangeFilter(() => {
      this.categoryChanged(this.selectedCategory);
      this.offset = 0;
      void this.run();
    });
    this.controls.append(label, this.range.summary, this.range.clearButton, this.cancel);
    this.status.setAttribute('role', 'status');
    const info = node('div', '', 'search-info');
    const help = node('details', '', 'search-help');
    help.append(
      node('summary', '搜索说明'),
      node(
        'p',
        '空格分隔多个关键词。同一段剧情的命中合并展示，点击台词可跳转，也可从头播放。正文覆盖各个分支；跳转遇到未选择的分支时会等待你选择。首次搜索边建立索引边显示结果，切换关键词和筛选复用已完成部分。',
      ),
    );
    info.append(this.status, help);
    this.indexBar.max = 100;
    this.indexBar.value = 0;
    this.indexBar.hidden = true;
    this.indexBar.setAttribute('aria-label', '全文索引进度');
    this.root.append(
      this.controls,
      info,
      this.indexBar,
      this.range.root,
      this.feedback,
      this.list,
      this.pages,
    );
    document.addEventListener('arkreader-application-page', (event) => {
      if ((event as CustomEvent).detail.page !== 'library') this.pause();
    });
    document.addEventListener('library-tab-changed', (event) => {
      if ((event as CustomEvent).detail.tab !== 'catalog') this.pause();
    });
  }
  get selectedCategory() {
    return this.range.memoryOnly ? 'memory' : '';
  }
  private get filteredStories() {
    return this.stories.filter((story) => this.range.matches(story));
  }
  show(query: string, data: CatalogData, memoryIds?: string[]) {
    const key = JSON.stringify([
      query,
      data.stories.map((s) => [s.id, s.groupId, s.category]),
      memoryIds,
    ]);
    this.query = query;
    this.stories = data.stories;
    this.memoryIds = memoryIds ? new Set(memoryIds) : undefined;
    this.range.configure(data, memoryIds);
    if (key !== this.key) {
      this.range.invalidate();
      this.categoryChanged(this.selectedCategory);
      this.key = key;
      this.offset = 0;
      void this.run();
    }
  }
  stop(pause = true) {
    const active = !!this.request || this.moreRequests.size > 0;
    this.request?.abort();
    this.request = undefined;
    for (const request of this.moreRequests) request.abort();
    this.moreRequests.clear();
    this.cancel.hidden = true;
    if (pause && active) pauseSearchIndex();
  }
  pause() {
    if (this.request) this.cancel.click();
    else this.stop();
  }
  reset() {
    this.stop();
    this.range.invalidate();
    this.key = '';
    this.indexProgress = '';
    this.indexBar.value = 0;
    this.indexBar.hidden = true;
    this.indexBar.removeAttribute('aria-valuetext');
    this.cards.clear();
    this.list.replaceChildren();
    this.pages.replaceChildren();
    this.feedback.replaceChildren();
  }
  private highlight(parent: HTMLElement, text: string) {
    const words = this.query
      .split(/\s+/)
      .filter(Boolean)
      .sort((a, b) => b.length - a.length);
    const pattern = new RegExp(
      words.map((s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|'),
      'giu',
    );
    let end = 0;
    for (const match of text.matchAll(pattern)) {
      parent.append(document.createTextNode(text.slice(end, match.index)), node('mark', match[0]));
      end = match.index + match[0].length;
    }
    parent.append(document.createTextNode(text.slice(end)));
  }
  private logRow(group: SearchGroup, hit: SearchLine) {
    const row = node('div', '', 'search-log-row');
    row.dataset.line = String(hit.line);
    row.dataset.commandIndex = String(hit.index);
    const content = node('span', '', 'search-log-content');
    const speaker = node('span', '', 'search-log-name');
    if (hit.speaker) this.highlight(speaker, hit.speaker + '：');
    const text = node('span', '', 'search-log-text');
    this.highlight(text, hit.text);
    content.append(speaker, text);
    row.append(content, node('small', `第 ${hit.line} 行`, 'search-log-line'));
    let pressed: { x: number; y: number; top: number } | undefined;
    let dragged = false;
    const scroller = this.root.closest(
      document.body.classList.contains('mobile-app') ? '#intro' : '#catalog-content',
    );
    row.addEventListener('pointerdown', (event) => {
      dragged = false;
      pressed = { x: event.clientX, y: event.clientY, top: scroller?.scrollTop ?? 0 };
    });
    row.addEventListener('pointermove', (event) => {
      if (pressed && Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) > 6)
        dragged = true;
    });
    row.addEventListener('pointercancel', () => {
      dragged = true;
      pressed = undefined;
    });
    bindReviewJump(
      row,
      `${hit.speaker} ${hit.text}`,
      () => {
        row.dispatchEvent(new Event('native-ui-activate', { bubbles: true }));
        this.stop();
        this.play(group.id, { commandIndex: hit.index, searchScript: group.script ?? undefined });
      },
      () =>
        dragged ||
        !window.getSelection()?.isCollapsed ||
        (!!pressed && Math.abs((scroller?.scrollTop ?? 0) - pressed.top) > 2),
      'search-log-row',
    );
    return row;
  }
  private paint(groups: SearchGroup[]) {
    const next = new Map<string, { signature: string; node: HTMLElement }>();
    const stories = new Map(this.stories.map((story) => [story.id, story]));
    for (const group of groups) {
      const story = stories.get(group.id);
      if (!story) continue;
      const signature = JSON.stringify([this.query, this.scope, story.label, group]);
      const saved = this.cards.get(group.id);
      if (saved?.signature === signature) {
        next.set(group.id, saved);
        continue;
      }
      const card = node('article', '', 'search-hit');
      card.dataset.story = group.id;
      const header = node('div', '', 'search-hit-heading');
      const copy = node('div', '', 'search-hit-copy');
      const title = node('h3');
      this.highlight(title, story.label);
      copy.append(
        title,
        node(
          'small',
          [group.lineCount ? `${group.lineCount} 条命中` : '', group.titleMatch ? '标题匹配' : '']
            .filter(Boolean)
            .join(' · '),
          'search-hit-count',
        ),
      );
      const actions = node('div', '', 'search-hit-actions');
      actions.append(
        button('打开章节', () => {
          this.stop();
          this.open(group.id);
        }),
        button('从头播放', () => {
          this.stop();
          this.play(group.id, {});
        }),
      );
      header.append(copy, actions);
      card.append(header);
      if (group.lineCount) {
        const log = node('div', '', 'search-hit-log');
        log.setAttribute('aria-label', `${story.label}的命中台词`);
        log.append(...group.lines.map((line) => this.logRow(group, line)));
        card.append(log);
        if (group.lines.length < group.lineCount) {
          const footer = node('div', '', 'search-log-more');
          const message = node('span', '', 'search-note');
          message.setAttribute('role', 'status');
          const more = button('', () => void loadMore());
          const update = () =>
            setControlLabel(more, `展开更多命中 · 剩余 ${group.lineCount - group.lines.length} 条`);
          const loadMore = async () => {
            const request = new AbortController();
            this.moreRequests.add(request);
            more.disabled = true;
            message.textContent = '';
            setControlLabel(more, '正在加载命中…');
            try {
              const result = await searchStories<Results>(
                {
                  query: this.query,
                  scope: this.scope,
                  ids: [group.id],
                  lineOffset: group.lines.length,
                  lineLimit: 32,
                  startIndex: false,
                },
                request.signal,
                () => {},
                false,
              );
              request.signal.throwIfAborted();
              const next = result.groups.find((row) => row.id === group.id);
              if (
                !next ||
                next.script !== group.script ||
                next.lineCount !== group.lineCount ||
                !next.lines.length
              )
                throw Error('剧情内容已变化，请重新搜索后查看。');
              group.lines.push(...next.lines);
              log.append(...next.lines.map((line) => this.logRow(group, line)));
              if (group.lines.length >= group.lineCount) footer.remove();
            } catch (error) {
              if (!request.signal.aborted)
                message.textContent = String(error).replace(/^Error: /, '');
            } finally {
              this.moreRequests.delete(request);
              if (more.isConnected) {
                more.disabled = false;
                update();
              }
            }
          };
          update();
          footer.append(message, more);
          card.append(footer);
        }
      }
      next.set(group.id, { signature, node: card });
    }
    const nodes = [...next.values()].map((value) => value.node);
    for (const child of [...this.list.children])
      if (!nodes.includes(child as HTMLElement)) child.remove();
    nodes.forEach((child, at) => {
      if (this.list.children[at] !== child)
        this.list.insertBefore(child, this.list.children[at] ?? null);
    });
    this.cards = next;
  }
  private previousPage = button('上一页', () => {
    this.offset = Math.max(0, this.offset - PAGE_SIZE);
    this.root.closest('#catalog-content')?.scrollTo(0, 0);
    void this.run();
  });
  private nextPage = button('下一页', () => {
    this.offset += PAGE_SIZE;
    this.root.closest('#catalog-content')?.scrollTo(0, 0);
    void this.run();
  });
  private pageNumber = node('span');
  private pagination(total: number) {
    if (total <= PAGE_SIZE) {
      this.pages.replaceChildren();
      return;
    }
    if (this.pages.firstChild !== this.previousPage)
      this.pages.replaceChildren(this.previousPage, this.pageNumber, this.nextPage);
    this.previousPage.disabled = this.offset === 0;
    this.nextPage.disabled = this.offset + PAGE_SIZE >= total;
    const label = Math.floor(this.offset / PAGE_SIZE) + 1 + ' / ' + Math.ceil(total / PAGE_SIZE);
    if (this.pageNumber.textContent !== label) this.pageNumber.textContent = label;
  }
  private async run(retry = false) {
    this.stop(false);
    this.indexBar.hidden = this.scope === 'title';
    const request = new AbortController();
    this.request = request;
    this.feedback.replaceChildren();
    this.pages.replaceChildren();
    if (this.scope === 'title') {
      pauseSearchIndex();
      this.range.setMatches(
        Object.fromEntries(
          this.stories
            .filter((story) => matchesStoryTitle(story, this.query))
            .map((story) => [story.id, 1]),
        ),
      );
      this.categoryChanged(this.selectedCategory);
    }
    const filtered = this.filteredStories;
    const range = this.range.label + (this.memoryIds ? ' · 密录使用干员筛选' : '');
    const titles = filtered
      .filter((story) => matchesStoryTitle(story, this.query))
      .map((story): SearchGroup => ({ id: story.id, titleMatch: true, lineCount: 0, lines: [] }));
    if (this.scope === 'title') {
      this.paint(titles.slice(this.offset, this.offset + PAGE_SIZE));
      this.status.textContent = `找到 ${titles.length} 段剧情 · ${range}`;
      this.pagination(titles.length);
      if (!titles.length) this.list.append(node('p', '没有匹配结果，可调整分类、章节或关键词。'));
      this.request = undefined;
      return;
    }
    this.cancel.hidden = false;
    this.paint(this.scope === 'all' && this.offset === 0 ? titles.slice(0, PAGE_SIZE) : []);
    this.status.textContent = '正在搜索正文与发言人…';
    const hint = node('p', '正在建立文本索引，已完成部分会立即显示。', 'search-note');
    this.feedback.append(hint);
    const show = (result: Results) => {
      if (this.range.setMatches(result.matches, result.complete)) {
        this.categoryChanged(this.selectedCategory);
        this.offset = 0;
        void this.run();
        return false;
      }
      this.paint(result.groups);
      this.pagination(result.storyTotal);
      const percent = result.catalogTotal
        ? Math.min(100, Math.floor((result.indexedTotal * 1000) / result.catalogTotal) / 10)
        : 0;
      this.indexProgress = `已索引 ${result.indexedTotal} / ${result.catalogTotal} 段（${percent}%）`;
      this.indexBar.value = percent;
      this.indexBar.setAttribute('aria-valuetext', this.indexProgress);
      const summary = result.complete
        ? `找到 ${result.storyTotal} 段剧情 · ${result.total} 处命中 · ${range}`
        : `已找到 ${result.storyTotal} 段剧情 · ${result.total} 处命中`;
      const progress = result.complete ? `索引 ${percent}%` : this.indexProgress;
      if (this.status.textContent !== `${summary} ${progress}`)
        this.status.replaceChildren(
          node('span', summary + ' '),
          node('span', progress, 'search-index-progress'),
        );
      return true;
    };
    try {
      const result = await searchStories<Results>(
        {
          query: this.query,
          scope: this.scope,
          offset: this.offset,
          ...(filtered.length !== this.stories.length ? { ids: filtered.map((s) => s.id) } : {}),
          retry,
        },
        request.signal,
        (state) => {
          if (request !== this.request) return;
          if (state.result && !show(state.result)) return;
          const speed = state.transfers?.bytesPerSecond;
          const saving = state.result && state.result.indexedTotal === state.result.catalogTotal;
          hint.textContent = [
            this.stories.find((story) => story.id === state.resource)?.label,
            speed ? `${(speed / 1024 / 1024).toFixed(1)} MB/s` : '',
            saving
              ? '索引已建立，正在保存。'
              : '索引中，结果还在补齐；现在即可查看或播放已找到的剧情。',
          ]
            .filter(Boolean)
            .join(' · ');
        },
      );
      if (request !== this.request || request.signal.aborted) return;
      if (!show(result)) return;
      this.feedback.replaceChildren();
      if (!result.complete) {
        this.feedback.append(
          node(
            'p',
            result.indexing?.error ?? '索引已暂停，当前显示已完成部分的结果。',
            'search-note',
          ),
          button('继续建立索引', () => void this.run(true)),
        );
      }
      if (result.failures.length) {
        const details = node('details');
        details.append(
          node('summary', `${result.failures.length} 段正文暂未完成索引，搜索结果尚不完整`),
        );
        for (const row of result.failures) details.append(node('p', `${row.label}：${row.error}`));
        this.feedback.append(
          details,
          button('重试未完成部分', () => void this.run(true)),
        );
      }
      if (!result.total)
        this.list.append(
          node(
            'p',
            result.complete
              ? '没有找到匹配内容，可缩短关键词或切换搜索范围。'
              : '已完成部分暂未找到匹配内容，继续索引后结果可能增加。',
          ),
        );
    } catch (error) {
      if (request !== this.request || request.signal.aborted) return;
      pauseSearchIndex();
      this.status.textContent = `正文搜索未完成：${String(error).replace(/^Error: /, '')}`;
      this.feedback.replaceChildren(button('重试搜索', () => void this.run(true)));
    } finally {
      if (request === this.request) {
        this.cancel.hidden = true;
        this.request = undefined;
      }
    }
  }
}
