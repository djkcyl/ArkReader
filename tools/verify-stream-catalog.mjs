import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
const origin = process.env.ARKREADER_STREAM_ORIGIN ?? 'http://127.0.0.1:5178';
const browser = await chromium.launch({ channel: 'msedge', headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 720 } }),
  failures = [],
  errors = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('response', (r) => {
  if (r.status() >= 400 && r.url().includes('/media/')) failures.push(r.status() + ' ' + r.url());
});
const idle = () =>
  page.waitForFunction(
    () => {
      if (window.view?.status.dataset.mode === 'error' && !view.status.hidden)
        throw Error(view.status.textContent);
      return (
        window.view?.preloaded &&
        !view.navigationBusy &&
        view.status.hidden &&
        view.root.getBoundingClientRect().width > 1000 &&
        view.root.getBoundingClientRect().height > 500 &&
        view.motion.frames.size === 0
      );
    },
    null,
    { timeout: 180000 },
  );
try {
  await page.goto(origin + '/tests/fixtures/stream-catalog.html');
  await page.waitForFunction(() => window.ready, null, { timeout: 240000 });
  await idle();
  const screen = async (state) => {
    await page.evaluate(async (state) => {
      view.state = { ...view.state, ...state };
      await view.navigate();
    }, state);
    await idle();
  };
  const data = await page.evaluate(() => ({
    lines: view.data.lines.filter((l) => l.locations.some((n) => n.kind === 0)),
    galleries: view.data.galleries,
    sets: view.data.sets,
  }));
  for (const line of data.lines.slice(0, 3)) {
    await screen({
      screen: 'lines',
      line: line.id,
      focus: line.locations.find((n) => n.kind === 0).set,
      expanded: true,
    });
  }
  for (const sort of ['year', 'line']) {
    await screen({ screen: 'overall', sort, horizontal: 0, vertical: 0 });
    if (sort !== 'year') continue;
    await page.evaluate(() => {
      view.scroll.scrollTop = view.scroll.scrollHeight;
    });
    await page.waitForFunction(
      () =>
        [...view.root.querySelectorAll('.native-catalog-overall-story')].at(-1).querySelector('img')
          ?.naturalWidth > 0,
    );
    const scroll = await page.evaluate(() => view.scroll.scrollTop);
    assert(scroll > 0, 'Overview did not scroll');
    await page.evaluate(() => view.hide(true));
    await page.evaluate(() => view.show());
    await idle();
    assert.equal(
      await page.evaluate(() => view.scroll.scrollTop),
      scroll,
      'Scroll was not restored',
    );
  }
  const [set, displays] = Object.entries(data.galleries).find(
    ([id, rows]) =>
      rows.some((r) => r.pictures.length > 1) &&
      data.sets[id] &&
      (!process.env.ARKREADER_VERIFY_GROUP ||
        data.sets[id].group === process.env.ARKREADER_VERIFY_GROUP),
  );
  const display = displays.find((d) => d.pictures.length > 1);
  await screen({ screen: 'detail', set });
  await screen({ screen: 'gallery', set, display: display.id });
  await screen({ screen: 'inspect', set, display: display.id, picture: 0 });
  await screen({ screen: 'inspect', picture: 1 });
  await page.screenshot({ path: 'artifacts/player-verification/stream-gallery.png' });
  await screen({ screen: 'detail', set });
  await screen({ screen: 'stories', set, group: data.sets[set].group });
  if (process.env.ARKREADER_VERIFY_GROUP) {
    const group = process.env.ARKREADER_VERIFY_GROUP;
    const catalog = await (await fetch(origin + '/api/catalog')).json();
    const expected = catalog.groups.find((g) => g.id === group).stories.map((s) => s.id);
    const shown = await page
      .locator('[data-story]')
      .evaluateAll((rows) => rows.map((r) => r.dataset.story));
    assert.deepEqual(shown, expected, 'Original list differs from the current official catalog');
    await page.locator('.native-review-play').first().click();
    assert.equal(await page.evaluate(() => window.opened?.story), expected[0]);
  }
  const loops = [];
  for (let n = 0; n < 3; n++) {
    await page.evaluate(() => view.hide(true, false, true));
    await page.waitForTimeout(200);
    const released = await page.evaluate(() => ({
      painter: !!view.painter,
      particles: !!view.particles,
      backdrop: !!view.detailBackdrop,
      images: [...view.root.querySelectorAll('img')].filter((i) => i.hasAttribute('src')).length,
    }));
    assert.deepEqual(released, { painter: false, particles: false, backdrop: false, images: 0 });
    await page.evaluate(() => view.show());
    await idle();
    await screen({ screen: 'lines', line: data.lines[n % data.lines.length].id, expanded: true });
    loops.push(await (await fetch(origin + '/api/resource-memory')).json());
  }
  await page.screenshot({ path: 'artifacts/player-verification/stream-catalog.png' });
  assert.deepEqual(failures, []);
  assert.deepEqual(errors, []);
  await page.evaluate(() => view.hide(true, false, true));
  await page.waitForTimeout(200);
  const result = {
    lines: data.lines.slice(0, 3).map((l) => l.id),
    gallery: set,
    display: display.id,
    loops,
    failures,
    errors,
  };
  await fs.writeFile(
    'artifacts/player-verification/stream-catalog-proof.json',
    JSON.stringify(result, null, 2),
  );
  console.log(
    'PASS original catalog, both sorts, gallery variants, story list, three exit/re-entry cycles',
    JSON.stringify(result),
  );
} finally {
  await page.evaluate(() => window.view?.hide(true, false, true)).catch(() => {});
  await browser.close();
}
