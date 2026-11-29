/** Runs the authored focus clip forwards/backwards, retaining its current time on reversal. */
export class NativeCatalogFocus {
  private poses = new Map<string, { value: number; from: number; to: number; began: number }>();
  private views = new Set<{
    id: string;
    node: HTMLElement;
    apply: (time: number) => void;
    time: number;
  }>();
  private target?: string;
  private frame = 0;
  constructor(
    private duration: number,
    private active: () => boolean,
  ) {}

  select(id: string, animate: boolean): void {
    const now = performance.now();
    this.advance(now);
    if (this.target === id) {
      this.draw();
      return;
    }
    const animated =
      animate &&
      this.target !== undefined &&
      !matchMedia('(prefers-reduced-motion: reduce)').matches;
    this.target = id;
    if (!this.poses.has(id)) this.poses.set(id, { value: 0, from: 0, to: 0, began: now });
    for (const [key, pose] of this.poses) {
      pose.from = animated ? pose.value : key === id ? this.duration : 0;
      pose.to = key === id ? this.duration : 0;
      pose.value = pose.from;
      pose.began = now;
    }
    this.draw();
    if (animated && !this.frame) this.frame = requestAnimationFrame(this.tick);
  }
  value(id: string): number {
    let pose = this.poses.get(id);
    if (!pose) {
      const value = id === this.target ? this.duration : 0;
      pose = { value, from: value, to: value, began: performance.now() };
      this.poses.set(id, pose);
    }
    return pose.value;
  }
  bind(id: string, node: HTMLElement, apply: (time: number) => void): void {
    const time = this.value(id);
    this.views.add({ id, node, apply, time });
    apply(time);
  }
  private advance(now: number): boolean {
    let running = false;
    for (const pose of this.poses.values()) {
      const elapsed = Math.max(0, (now - pose.began) / 1000),
        distance = Math.abs(pose.to - pose.from);
      // StageMixStoryStorylineView._UpdateFocusState uses Ease.OutQuint
      // around the authored clip, including the remaining interval on reversal.
      const t = distance ? Math.min(1, elapsed / distance) : 1;
      pose.value = t === 1 ? pose.to : pose.from + (pose.to - pose.from) * (1 - Math.pow(1 - t, 5));
      running ||= pose.value !== pose.to;
    }
    return running;
  }
  private draw(): void {
    for (const view of this.views) {
      if (!view.node.isConnected) {
        this.views.delete(view);
        continue;
      }
      const selected = view.id === this.target;
      if (view.node.getAttribute('aria-pressed') !== String(selected)) {
        view.node.setAttribute('aria-pressed', String(selected));
        view.node.toggleAttribute('data-native-focus', selected);
      }
      const time = this.value(view.id);
      if (view.time !== time) {
        view.time = time;
        view.apply(time);
      }
    }
  }
  private tick = (now: number): void => {
    this.frame = 0;
    if (!this.active()) {
      for (const pose of this.poses.values()) pose.from = pose.to;
    }
    const running = this.advance(now);
    this.draw();
    if (running) this.frame = requestAnimationFrame(this.tick);
  };
  clear(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.poses.clear();
    this.views.clear();
    this.target = undefined;
  }
}
