// Keep the recently hidden original catalog. Hidden views stop their
// clocks; cleanup/source changes and a two-minute idle timeout retire them.
const retained = new Map<object, { release: () => void; timer: ReturnType<typeof setTimeout> }>();
export function resumeWarmView(owner: object) {
  const value = retained.get(owner);
  if (!value) return;
  clearTimeout(value.timer);
  retained.delete(owner);
}
export function releaseWarmViews() {
  const previous = [...retained.values()];
  retained.clear();
  for (const value of previous) {
    clearTimeout(value.timer);
    value.release();
  }
}
export function retainWarmView(owner: object, release: () => void) {
  resumeWarmView(owner);
  if (retained.size >= 1) {
    const [old, value] = retained.entries().next().value!;
    resumeWarmView(old);
    value.release();
  }
  const value = {
    release,
    timer: setTimeout(() => {
      if (retained.get(owner) !== value) return;
      resumeWarmView(owner);
      release();
    }, 120000),
  };
  retained.set(owner, value);
}
window.addEventListener('pagehide', (event) => {
  if (!event.persisted) releaseWarmViews();
});
document.addEventListener('arkreader-before-close', releaseWarmViews);
document.addEventListener('arkreader-resource-source-changed', releaseWarmViews);
document.addEventListener('arkreader-release-idle-ui', releaseWarmViews);
document.addEventListener('arkreader-playback-state', (event) => {
  if ((event as CustomEvent).detail.playing) releaseWarmViews();
});
