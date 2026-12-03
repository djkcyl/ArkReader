/** Keep authored item boxes/order, mount artwork only near the visible rows. */
export class CatalogVirtualItems {
  private mounted = new Map<HTMLElement, HTMLElement>();
  private frame = 0;
  private disposed = false;
  private observer: ResizeObserver;
  constructor(
    private viewport: HTMLElement,
    private items: { box: HTMLElement; art: () => HTMLElement }[],
  ) {
    viewport.addEventListener('scroll', this.schedule, { passive: true });
    this.observer = new ResizeObserver(this.schedule);
    this.observer.observe(viewport);
    this.update();
  }
  private schedule = () => {
    if (!this.frame && !this.disposed)
      this.frame = requestAnimationFrame(() => {
        this.frame = 0;
        this.update();
      });
  };
  private update() {
    if (this.disposed || !this.viewport.getClientRects().length) return;
    const height = this.viewport.clientHeight,
      top = this.viewport.scrollTop - height,
      bottom = top + height * 3;
    // Read layout before inserting/removing artwork to avoid layout/read cycles.
    const visible = this.items.map((item) => {
      let y = 0,
        n: HTMLElement | null = item.box;
      while (n && n !== this.viewport) {
        y += n.offsetTop;
        n = n.offsetParent as HTMLElement | null;
      }
      return { item, show: y + item.box.offsetHeight >= top && y <= bottom };
    });
    for (const { item, show } of visible) {
      const previous = this.mounted.get(item.box);
      if (show && !previous) {
        const art = item.art();
        this.mounted.set(item.box, art);
        item.box.prepend(art);
      } else if (!show && previous) {
        previous.remove();
        this.mounted.delete(item.box);
      }
    }
  }
  dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.observer.disconnect();
    this.viewport.removeEventListener('scroll', this.schedule);
    this.mounted.clear();
  }
}
