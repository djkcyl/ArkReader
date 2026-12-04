import { ReaderScroll, type ScrollSettings } from '../core/reader-scroll';

export interface CatalogImagePose {
  zoom: number;
  x: number;
  y: number;
}
export function catalogScroll(
  viewport: HTMLElement,
  axis: 'x' | 'y',
  rotated: () => boolean,
  scale: () => number,
  enabled: () => boolean = () => true,
  surfaces: HTMLElement[] = [viewport],
  settings: ScrollSettings = {},
  dimensions?: () => { viewport: number; content: number },
  changed?: () => void,
): { scrollTo: (position: number, duration?: number, ease?: number) => void } {
  const motion = new ReaderScroll(settings);
  viewport.classList.add('native-catalog-scroll');
  let frame = 0,
    previousTime = 0,
    applied = 0,
    wheelRemaining = 0,
    over = 0;
  let destination:
    { from: number; to: number; start: number; duration: number; ease: number } | undefined;
  let pointer:
    | {
        id: number;
        start: number;
        rotated: boolean;
        scale: number;
        dragging: boolean;
      }
    | undefined;
  let suppressClick = false;
  const coordinate = (event: PointerEvent) =>
    axis === 'x'
      ? rotated()
        ? event.clientY
        : event.clientX
      : rotated()
        ? -event.clientX
        : event.clientY;
  const read = () => (axis === 'x' ? viewport.scrollLeft : viewport.scrollTop);
  const measure = () => {
    if (dimensions) {
      const size = dimensions();
      motion.viewport = size.viewport;
      motion.extent = Math.max(0, size.content - size.viewport);
      return;
    }
    viewport.style.setProperty('--catalog-scroll-offset', '0px');
    motion.viewport = axis === 'x' ? viewport.clientWidth : viewport.clientHeight;
    motion.extent = Math.max(
      0,
      (axis === 'x' ? viewport.scrollWidth : viewport.scrollHeight) - motion.viewport,
    );
    viewport.style.setProperty('--catalog-scroll-offset', `${over}px`);
  };
  const draw = () => {
    const oldPosition = applied,
      oldOver = over;
    if (axis === 'x') viewport.scrollLeft = motion.bounded;
    else viewport.scrollTop = motion.bounded;
    applied = read();
    over = applied - motion.position;
    viewport.style.setProperty('--catalog-scroll-offset', `${over}px`);
    if (applied !== oldPosition || over !== oldOver) changed?.();
  };
  viewport.style.setProperty(
    '--catalog-scroll-x',
    axis === 'x' ? 'var(--catalog-scroll-offset)' : '0px',
  );
  viewport.style.setProperty(
    '--catalog-scroll-y',
    axis === 'y' ? 'var(--catalog-scroll-offset)' : '0px',
  );
  const tick = (now: number) => {
    frame = 0;
    if (
      !viewport.isConnected ||
      !viewport.getClientRects().length ||
      (!enabled() && !destination)
    ) {
      pointer = undefined;
      wheelRemaining = 0;
      motion.reset(motion.bounded);
      draw();
      return;
    }
    const dt = Math.min(0.05, Math.max(0.001, (now - previousTime) / 1000));
    previousTime = now;
    if (destination) {
      const t = Math.min(1, (now - destination.start) / destination.duration);
      const progress =
        destination.ease === 18 ? (t === 1 ? 1 : 1 - Math.pow(2, -10 * t)) : 1 - Math.pow(1 - t, 4);
      motion.reset(destination.from + (destination.to - destination.from) * progress);
      if (t === 1) destination = undefined;
      draw();
      if (destination) frame = requestAnimationFrame(tick);
      return;
    }
    motion.tick(dt);
    if (Math.abs(wheelRemaining) > 0.05) {
      const delta = wheelRemaining * (1 - Math.exp(-dt / 0.065));
      motion.wheel(delta);
      wheelRemaining -= delta;
    } else wheelRemaining = 0;
    if (
      !motion.dragging &&
      !wheelRemaining &&
      Math.abs(motion.position - motion.bounded) < 0.05 &&
      !motion.velocity
    )
      motion.reset(motion.bounded);
    draw();
    if (motion.dragging || wheelRemaining || motion.velocity || motion.position !== motion.bounded)
      frame = requestAnimationFrame(tick);
  };
  const wake = () => {
    if (frame) return;
    previousTime = performance.now();
    frame = requestAnimationFrame(tick);
  };
  const down = (event: PointerEvent) => {
    if (!enabled() || event.button !== 0 || !event.isPrimary || pointer) return;
    measure();
    destination = undefined;
    if (!frame) motion.reset(read());
    wheelRemaining = 0;
    motion.begin();
    wake();
    suppressClick = false;
    pointer = {
      id: event.pointerId,
      start: coordinate(event),
      rotated: rotated(),
      scale: scale(),
      dragging: false,
    };
  };
  const move = (event: PointerEvent) => {
    if (!pointer || event.pointerId !== pointer.id) return;
    if (!enabled() || pointer.rotated !== rotated() || pointer.scale !== scale()) {
      pointer = undefined;
      suppressClick = true;
      motion.end();
      return;
    }
    const delta = coordinate(event) - pointer.start;
    if (pointer.dragging || Math.abs(delta) > 6) {
      pointer.dragging = true;
      suppressClick = true;
      if (event.pointerType === 'mouse') viewport.setPointerCapture(event.pointerId);
      if (motion.extent > 0) motion.drag(delta / pointer.scale);
      draw();
    }
  };
  const end = (event: PointerEvent) => {
    if (pointer?.id === event.pointerId) {
      suppressClick = pointer.dragging || event.type === 'pointercancel';
      pointer = undefined;
      motion.end();
      if (event.type === 'pointercancel') motion.velocity = 0;
    }
  };
  for (const surface of new Set([viewport, ...surfaces])) {
    surface.style.touchAction = 'none';
    surface.addEventListener('pointerdown', down);
    surface.addEventListener('pointermove', move);
    surface.addEventListener('pointerup', end);
    surface.addEventListener('pointercancel', end);
    surface.addEventListener(
      'touchmove',
      (event) => {
        if (pointer?.dragging) event.preventDefault();
      },
      { passive: false },
    );
    surface.addEventListener('lostpointercapture', (event) => {
      if (event.target === viewport) end(event);
    });
    surface.addEventListener(
      'click',
      (event) => {
        if (suppressClick) {
          event.preventDefault();
          event.stopPropagation();
          suppressClick = false;
        }
      },
      true,
    );
    surface.addEventListener(
      'wheel',
      (event) => {
        if (!enabled() || event.ctrlKey || event.metaKey) return;
        measure();
        destination = undefined;
        if (!frame) motion.reset(read());
        if (pointer || !motion.extent) {
          event.preventDefault();
          return;
        }
        const delta =
          axis === 'x'
            ? Math.abs(event.deltaX) > Math.abs(event.deltaY)
              ? event.deltaX
              : event.deltaY
            : event.deltaY;
        const unit =
          event.deltaMode === 1
            ? 16
            : event.deltaMode === 2
              ? axis === 'x'
                ? viewport.clientWidth
                : viewport.clientHeight
              : 1;
        const distance = (delta * unit * (settings.sensitivity ?? 1)) / scale();
        if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
          motion.reset(Math.max(0, Math.min(motion.extent, read() + distance)));
          draw();
        } else {
          if (wheelRemaining * distance < 0) wheelRemaining = 0;
          motion.velocity = 0;
          wheelRemaining += distance;
          wake();
        }
        event.preventDefault();
      },
      { passive: false },
    );
  }
  viewport.addEventListener(
    'scroll',
    () => {
      if (Math.abs(read() - applied) > 0.75) {
        measure();
        motion.reset(read());
        wheelRemaining = 0;
        draw();
      }
    },
    { passive: true },
  );
  return {
    scrollTo: (position, duration = 500, ease = 12) => {
      measure();
      wheelRemaining = 0;
      pointer = undefined;
      motion.reset(read());
      const to = Math.max(0, Math.min(motion.extent, position));
      if (!duration || matchMedia('(prefers-reduced-motion: reduce)').matches) {
        destination = undefined;
        motion.reset(to);
        draw();
      } else {
        destination = { from: motion.position, to, start: performance.now(), duration, ease };
        wake();
      }
    },
  };
}
/** The original CG inspector uses a fit scale of 1 and a maximum zoom of 3. */
export function catalogImageZoom(
  viewport: HTMLElement,
  image: HTMLElement,
  width: number,
  height: number,
  stageWidth: number,
  rotated: () => boolean,
  scale: () => number,
  onTap: () => void,
  initial?: CatalogImagePose,
  stageHeight = 720,
  onSwipe?: (direction: number) => void,
): { snapshot: () => CatalogImagePose } {
  const plane = document.createElement('div');
  plane.style.position = 'relative';
  viewport.replaceChildren(plane);
  plane.append(image);
  image.style.position = 'absolute';
  const fit = Math.min(stageWidth / width, stageHeight / height),
    points = new Map<number, { x: number; y: number; startX: number; startY: number }>();
  const horizontal = new ReaderScroll(),
    vertical = new ReaderScroll();
  let frame = 0,
    lastTime = 0,
    wheelZoom: { value: number; anchor: { x: number; y: number } } | undefined;
  let zoom = 1,
    moved = false,
    pinched = false;
  const point = (e: { clientX: number; clientY: number }) => {
    const rect = viewport.getBoundingClientRect();
    return rotated()
      ? { x: (e.clientY - rect.top) / scale(), y: (rect.right - e.clientX) / scale() }
      : { x: (e.clientX - rect.left) / scale(), y: (e.clientY - rect.top) / scale() };
  };
  const geometry = (z: number) => {
    const w = width * fit * z,
      h = height * fit * z,
      pw = Math.max(stageWidth, w),
      ph = Math.max(stageHeight, h);
    return { w, h, pw, ph, left: (pw - w) / 2, top: (ph - h) / 2 };
  };
  const apply = (
    next: number,
    anchor = { x: stageWidth / 2, y: stageHeight / 2 },
    destination = anchor,
  ) => {
    const old = geometry(zoom),
      u = (horizontal.position + anchor.x - old.left) / old.w,
      v = (vertical.position + anchor.y - old.top) / old.h;
    zoom = Math.max(1, Math.min(3, next));
    const g = geometry(zoom);
    Object.assign(plane.style, { width: `${g.pw}px`, height: `${g.ph}px` });
    Object.assign(image.style, {
      width: `${g.w}px`,
      height: `${g.h}px`,
      left: `${g.left}px`,
      top: `${g.top}px`,
    });
    viewport.scrollLeft = g.left + u * g.w - destination.x;
    viewport.scrollTop = g.top + v * g.h - destination.y;
    plane.style.translate = '';
    horizontal.viewport = stageWidth;
    horizontal.extent = g.pw - stageWidth;
    vertical.viewport = stageHeight;
    vertical.extent = g.ph - stageHeight;
    horizontal.reset(viewport.scrollLeft);
    vertical.reset(viewport.scrollTop);
  };
  apply(initial?.zoom ?? 1);
  if (initial) {
    viewport.scrollLeft = initial.x * plane.offsetWidth - stageWidth / 2;
    viewport.scrollTop = initial.y * plane.offsetHeight - stageHeight / 2;
    horizontal.reset(viewport.scrollLeft);
    vertical.reset(viewport.scrollTop);
  }
  const draw = () => {
    viewport.scrollLeft = horizontal.bounded;
    viewport.scrollTop = vertical.bounded;
    plane.style.translate = `${viewport.scrollLeft - horizontal.position}px ${viewport.scrollTop - vertical.position}px`;
  };
  const tick = (now: number) => {
    frame = 0;
    if (!viewport.isConnected || !viewport.getClientRects().length) return;
    const dt = Math.min(0.05, Math.max(0.001, (now - lastTime) / 1000));
    lastTime = now;
    if (wheelZoom) {
      const target = wheelZoom.value;
      apply(zoom + (target - zoom) * (1 - Math.exp(-dt / 0.065)), wheelZoom.anchor);
      if (Math.abs(zoom - target) < 0.0001) {
        apply(target, wheelZoom.anchor);
        wheelZoom = undefined;
      }
    } else {
      for (const motion of [horizontal, vertical]) {
        motion.tick(dt);
        if (
          !motion.dragging &&
          !motion.velocity &&
          Math.abs(motion.position - motion.bounded) < 0.05
        )
          motion.reset(motion.bounded);
      }
      draw();
    }
    if (
      wheelZoom ||
      points.size ||
      [horizontal, vertical].some((s) => s.velocity || s.position !== s.bounded)
    )
      frame = requestAnimationFrame(tick);
  };
  const wake = () => {
    if (frame) return;
    lastTime = performance.now();
    frame = requestAnimationFrame(tick);
  };
  const beginPan = () => {
    horizontal.begin();
    vertical.begin();
  };
  viewport.style.touchAction = 'none';
  viewport.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || points.size >= 2) return;
    const p = point(e);
    if (!points.size) {
      moved = false;
      pinched = false;
      wheelZoom = undefined;
      beginPan();
    }
    points.set(e.pointerId, { ...p, startX: p.x, startY: p.y });
    if (e.pointerType === 'mouse') viewport.setPointerCapture(e.pointerId);
    if (points.size === 2) moved = pinched = true;
    wake();
  });
  viewport.addEventListener('pointermove', (e) => {
    const previous = points.get(e.pointerId);
    if (!previous) return;
    const old = [...points.values()],
      next = point(e);
    points.set(e.pointerId, { ...previous, ...next });
    if (points.size === 2) {
      const current = [...points.values()],
        before = Math.hypot(old[0].x - old[1].x, old[0].y - old[1].y),
        after = Math.hypot(current[0].x - current[1].x, current[0].y - current[1].y);
      if (before > 0)
        apply(
          (zoom * after) / before,
          { x: (old[0].x + old[1].x) / 2, y: (old[0].y + old[1].y) / 2 },
          { x: (current[0].x + current[1].x) / 2, y: (current[0].y + current[1].y) / 2 },
        );
      return;
    }
    if (Math.hypot(next.x - previous.startX, next.y - previous.startY) * scale() > 6) moved = true;
    if (zoom > 1) {
      if (horizontal.extent > 0) horizontal.drag(next.x - previous.startX);
      if (vertical.extent > 0) vertical.drag(next.y - previous.startY);
      draw();
    } else if (onSwipe && !pinched) {
      plane.style.translate = `${(next.x - previous.startX) * 0.35}px 0`;
    }
  });
  const release = (e: PointerEvent) => {
    if (!points.has(e.pointerId)) return;
    const released = points.get(e.pointerId)!;
    const swipe =
      !pinched &&
      points.size === 1 &&
      zoom <= 1.001 &&
      e.type === 'pointerup' &&
      Math.abs(released.x - released.startX) > 60 &&
      Math.abs(released.x - released.startX) > Math.abs(released.y - released.startY) * 1.3;
    points.delete(e.pointerId);
    horizontal.end();
    vertical.end();
    if (points.size === 1) {
      const p = [...points.values()][0];
      p.startX = p.x;
      p.startY = p.y;
      beginPan();
    }
    if (e.type === 'pointercancel') {
      moved = true;
      horizontal.velocity = vertical.velocity = 0;
    }
    if (zoom <= 1.001) {
      const from = plane.style.translate;
      plane.style.translate = '';
      if (swipe && onSwipe) onSwipe(released.x < released.startX ? 1 : -1);
      else if (from && !matchMedia('(prefers-reduced-motion: reduce)').matches)
        plane.animate([{ translate: from }, { translate: '0px 0px' }], {
          duration: 180,
          easing: 'ease-out',
        });
    }
  };
  viewport.addEventListener('pointerup', release);
  viewport.addEventListener('pointercancel', release);
  viewport.addEventListener(
    'touchmove',
    (event) => {
      if (moved || points.size > 1) event.preventDefault();
    },
    { passive: false },
  );
  viewport.addEventListener('lostpointercapture', (event) => {
    if (event.target === viewport) release(event);
  });
  viewport.addEventListener('click', () => {
    if (!moved) onTap();
  });
  viewport.addEventListener(
    'wheel',
    (e) => {
      e.preventDefault();
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? stageHeight : 1;
      if (points.size) return;
      const target = Math.max(
        1,
        Math.min(3, (wheelZoom?.value ?? zoom) * Math.exp(-e.deltaY * unit * 0.002)),
      );
      if (matchMedia('(prefers-reduced-motion: reduce)').matches) apply(target, point(e));
      else {
        wheelZoom = { value: target, anchor: point(e) };
        wake();
      }
    },
    { passive: false },
  );
  return {
    snapshot: () => ({
      zoom,
      x: (viewport.scrollLeft + stageWidth / 2) / plane.offsetWidth,
      y: (viewport.scrollTop + stageHeight / 2) / plane.offsetHeight,
    }),
  };
}
