// Budget continuous rendering. Gesture physics and interaction transitions
// run at the display cadence and must not use this limiter.
const interval = 1000 / 60;

export class FrameCadence {
  private next = 0;
  private previous = 0;
  due(now: number): boolean {
    const refresh = this.previous ? now - this.previous : interval;
    this.previous = now;
    if (this.next && now + Math.min(refresh, interval) / 2 + 0.1 < this.next) return false;
    if (!this.next || now - this.next > interval * 4) this.next = now;
    do {
      this.next += interval;
    } while (this.next <= now + 0.1);
    return true;
  }
  reset(): void {
    this.next = this.previous = 0;
  }
}

export class CatalogAnimationLoop {
  private frame = 0;
  private cadence = new FrameCadence();
  constructor(
    private draw: (time: number) => boolean,
    private changed?: () => boolean,
  ) {}
  start(): void {
    if (!this.frame) this.frame = requestAnimationFrame(this.tick);
  }
  private tick = (now: number): void => {
    this.frame = 0;
    // Pick the closest display frame and retain the clock's phase. A timer
    // followed by RAF adds a whole frame whenever that timer runs slightly late.
    if (this.cadence.due(now) || this.changed?.()) {
      if (!this.draw(now)) {
        this.stop();
        return;
      }
    }
    this.start();
  };
  stop(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.cadence.reset();
  }
}
