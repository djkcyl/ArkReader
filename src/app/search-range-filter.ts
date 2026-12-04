import type { CatalogData, CatalogStory } from '../player/catalog-view';
import './operator-filter.css';

interface Selection {
  categories: string[];
  chapters: string[];
}
interface Chapter {
  id: string;
  name: string;
  category: string;
  count: number;
  pending?: boolean;
}
const empty = (): Selection => ({ categories: [], chapters: [] });
const node = <K extends keyof HTMLElementTagNameMap>(tag: K, text = '', cls = '') => {
  const value = document.createElement(tag);
  value.textContent = text;
  value.className = cls;
  return value;
};
const action = (text: string, fn: () => void) => {
  const value = node('button', text);
  value.type = 'button';
  value.onclick = fn;
  return value;
};

/** Inline facets cover the whole query, independent of the visible result page. */
export class SearchRangeFilter {
  readonly root = node('section', '', 'search-range-panel');
  readonly summary = node('span', '全部剧情', 'search-range-summary');
  readonly clearButton = action('清除范围', () => {
    this.current = empty();
    this.commit();
  });
  private data: CatalogData = { stories: [] };
  private memoryIds?: Set<string>;
  private chapters: Chapter[] = [];
  private current = empty();
  private ready = false;
  private complete = false;
  private fingerprint = '';
  private choices = new Map<string, HTMLLabelElement>();
  private note = node('p', '正在统计可选范围…', 'search-range-note');
  private categories = node('div', '', 'filter-choices');
  private chapterList = node('div', '', 'search-range-chapters filter-choices');
  private categoryRow = node('div', '', 'search-range-row');
  private chapterRow = node('div', '', 'search-range-row');
  private categoryAll: HTMLButtonElement;
  private chapterAll: HTMLButtonElement;
  constructor(private changed: () => void) {
    this.root.setAttribute('aria-label', '搜索结果范围');
    this.clearButton.className = 'search-range-clear';
    const heading = (text: string, id: string) => {
      const value = node('span', text, 'search-range-label');
      value.id = id;
      return value;
    };
    this.categoryRow.setAttribute('role', 'group');
    this.categoryRow.setAttribute('aria-labelledby', 'search-range-categories');
    this.chapterRow.setAttribute('role', 'group');
    this.chapterRow.setAttribute('aria-labelledby', 'search-range-chapters');
    this.categoryAll = action('不限', () => {
      this.current.categories = [];
      this.commit();
    });
    this.categoryAll.dataset.unlimited = 'categories';
    this.categoryAll.className = 'filter-chip filter-unlimited';
    this.chapterAll = action('不限', () => {
      this.current.chapters = [];
      this.commit();
    });
    this.chapterAll.dataset.unlimited = 'chapters';
    this.chapterAll.className = 'filter-chip filter-unlimited';
    this.categoryRow.append(heading('分类', 'search-range-categories'), this.categories);
    this.chapterRow.append(heading('章节', 'search-range-chapters'), this.chapterList);
    this.root.append(this.note, this.categoryRow, this.chapterRow);
    this.invalidate();
  }
  configure(data: CatalogData, memoryIds?: string[]) {
    this.data = data;
    this.memoryIds = memoryIds ? new Set(memoryIds) : undefined;
  }
  invalidate() {
    this.ready = false;
    this.complete = false;
    this.fingerprint = '';
    this.root.hidden = false;
    this.root.setAttribute('aria-busy', 'true');
    this.note.hidden = false;
    this.categoryRow.hidden = this.chapterRow.hidden = true;
    this.updateSummary();
  }
  private eligible(story: CatalogStory) {
    return story.category !== 'memory' || !this.memoryIds || this.memoryIds.has(story.id);
  }
  matches(story: CatalogStory) {
    return (
      this.eligible(story) &&
      (!this.current.categories.length || this.current.categories.includes(story.category ?? '')) &&
      (!this.current.chapters.length || this.current.chapters.includes(story.groupId ?? story.id))
    );
  }
  get memoryOnly() {
    if (this.current.chapters.length)
      return this.current.chapters.every(
        (id) => this.chapters.find((row) => row.id === id)?.category === 'memory',
      );
    return this.current.categories.length === 1 && this.current.categories[0] === 'memory';
  }
  get label() {
    return this.summary.textContent!;
  }
  setMatches(counts: Record<string, number>, complete = true): boolean {
    const fingerprint = JSON.stringify([counts, complete]);
    if (this.ready && fingerprint === this.fingerprint) return false;
    this.fingerprint = fingerprint;
    this.ready = true;
    this.complete = complete;
    const grouped = new Map<string, Chapter>();
    for (const story of this.data.stories) {
      const count = counts[story.id];
      if (!(count > 0) || !this.eligible(story)) continue;
      const id = story.groupId ?? story.id;
      const group = grouped.get(id) ?? {
        id,
        name: story.groupName ?? story.label,
        category: story.category ?? '',
        count: 0,
      };
      group.count += count;
      grouped.set(id, group);
    }
    this.chapters = [...grouped.values()];
    if (!complete) {
      for (const id of this.current.chapters) {
        if (grouped.has(id)) continue;
        const story = this.data.stories.find((s) => (s.groupId ?? s.id) === id);
        if (story)
          this.chapters.push({
            id,
            name: story.groupName ?? story.label,
            category: story.category ?? '',
            count: 0,
            pending: true,
          });
      }
    }
    const before = JSON.stringify(this.current);
    this.current = this.normalize(this.current);
    this.updateSummary();
    this.render();
    return before !== JSON.stringify(this.current);
  }
  private normalize(value: Selection): Selection {
    const available = this.complete
      ? this.chapters
      : this.data.stories
          .filter((story) => this.eligible(story))
          .map((story) => ({ id: story.groupId ?? story.id, category: story.category ?? '' }));
    const categories = value.categories.filter((id) =>
      available.some((row) => row.category === id),
    );
    return {
      categories,
      chapters: value.chapters.filter((id) =>
        available.some(
          (row) => row.id === id && (!categories.length || categories.includes(row.category)),
        ),
      ),
    };
  }
  private updateSummary() {
    this.clearButton.hidden = !this.current.categories.length && !this.current.chapters.length;
    const names = this.current.chapters.length
      ? this.chapters.filter((row) => this.current.chapters.includes(row.id)).map((row) => row.name)
      : this.current.categories.map(
          (id) => this.data.categories?.find((row) => row.id === id)?.name ?? id,
        );
    this.summary.textContent =
      names.length > 2
        ? `${names.slice(0, 2).join('、')} 等 ${names.length} ${this.current.chapters.length ? '章' : '类'}`
        : names.join('、') || '全部剧情';
    this.summary.title = names.join('、');
  }
  private commit() {
    this.current = this.normalize(this.current);
    this.updateSummary();
    if (this.ready) this.render();
    this.changed();
  }
  private choice(field: keyof Selection, id: string, name: string, count: number, pending = false) {
    const key = field + ':' + id;
    const saved = this.choices.get(key);
    if (saved) {
      saved.querySelector('input')!.checked = this.current[field].includes(id);
      if (saved.querySelector('input')!.getAttribute('aria-label') !== name)
        saved.querySelector('input')!.setAttribute('aria-label', name);
      const countText = pending ? '…' : String(count);
      if (saved.querySelector('small')!.textContent !== countText)
        saved.querySelector('small')!.textContent = countText;
      if (saved.querySelector('span')!.textContent !== name)
        saved.querySelector('span')!.textContent = name;
      return saved;
    }
    const label = node('label', '', 'filter-chip');
    label.dataset.rangeField = field;
    label.dataset.rangeId = id;
    const input = node('input');
    input.type = 'checkbox';
    input.checked = this.current[field].includes(id);
    input.setAttribute('aria-label', name);
    input.onchange = () => {
      this.current[field] = input.checked
        ? [...this.current[field], id]
        : this.current[field].filter((value) => value !== id);
      this.commit();
      this.root
        .querySelector<HTMLInputElement>(
          `[data-range-field="${field}"][data-range-id="${CSS.escape(id)}"] input`,
        )
        ?.focus({ preventScroll: true });
    };
    label.append(
      input,
      node('span', name),
      node('small', pending ? '…' : String(count), 'filter-count'),
    );
    this.choices.set(key, label);
    return label;
  }
  private render() {
    this.root.setAttribute('aria-busy', 'false');
    this.note.hidden = true;
    this.root.hidden = !this.chapters.length && !this.current.categories.length;
    this.categoryRow.hidden = this.chapterRow.hidden = false;
    const categoryNodes: HTMLElement[] = [this.categoryAll],
      chapterNodes: HTMLElement[] = [this.chapterAll];
    const categoryIds = [
      ...new Set([...this.chapters.map((row) => row.category), ...this.current.categories]),
    ];
    const categories = (this.data.categories ?? categoryIds.map((id) => ({ id, name: id }))).filter(
      (row) => categoryIds.includes(row.id),
    );
    for (const category of categories) {
      const chapters = this.chapters.filter((row) => row.category === category.id);
      categoryNodes.push(
        this.choice(
          'categories',
          category.id,
          category.name,
          chapters.reduce((sum, row) => sum + row.count, 0),
          !chapters.some((row) => row.count > 0),
        ),
      );
      if (this.current.categories.length && !this.current.categories.includes(category.id))
        continue;
      for (const chapter of chapters) {
        const choice = this.choice(
          'chapters',
          chapter.id,
          chapter.name,
          chapter.count,
          chapter.pending,
        );
        choice.title = `${category.name} · ${chapter.name}`;
        chapterNodes.push(choice);
      }
    }
    for (const [parent, nodes] of [
      [this.categories, categoryNodes],
      [this.chapterList, chapterNodes],
    ] as const) {
      for (const child of [...parent.children])
        if (!nodes.includes(child as HTMLElement)) child.remove();
      nodes.forEach((child, at) => {
        if (parent.children[at] !== child) parent.insertBefore(child, parent.children[at] ?? null);
      });
    }
    for (const [key, choice] of this.choices) if (!choice.parentElement) this.choices.delete(key);
    this.categoryAll.setAttribute('aria-pressed', String(!this.current.categories.length));
    this.chapterAll.setAttribute('aria-pressed', String(!this.current.chapters.length));
  }
}
