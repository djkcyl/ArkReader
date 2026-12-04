import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
const origin = process.env.ARKREADER_STREAM_ORIGIN ?? 'http://127.0.0.1:5178';
const browser = await chromium.launch({ channel: 'msedge', headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 720 } }),
  errors = [],
  requests = [];
page.on('pageerror', (error) => errors.push(error.message));
page.on('request', (r) => {
  if (r.url().includes('/media/')) requests.push(r.url());
});
try {
  await page.goto(origin + '/tests/fixtures/startup-ui.html');
  await page.waitForFunction(() => window.ready);
  await page.evaluate(() => api.prepareStartupUi(new AbortController().signal, () => {}));
  assert(
    !requests.some((url) => url.includes('native-catalog-loading.png')),
    'The entry screen must not wait for the full-size loading illustration',
  );
  const shared = await page.evaluate(async () => {
    const a = new AbortController(),
      b = new AbortController();
    const one = api.loadWidgetProfile(a.signal),
      two = api.loadWidgetProfile(b.signal);
    a.abort();
    const result = await Promise.allSettled([one, two]);
    return result.map((r) => r.status);
  });
  assert.deepEqual(shared, ['rejected', 'fulfilled']);
  const progress = await page.evaluate(async () => {
    const rows = [];
    await api.prepareStartupUi(new AbortController().signal, (p) => rows.push(p));
    await api.mountApplicationControls();
    await api.preloadCommonUi(new AbortController().signal, () => {});
    return rows;
  });
  const memory = await page.evaluate(() => api.commonUiStatus());
  assert(memory.images > 50);
  assert(memory.decodedImageBytes < 10 * 1048576);
  assert.equal(memory.pending, 0);
  const initial = requests.length;
  const reuse = await page.evaluate(async () => {
    const p = await api.loadWidgetProfile(new AbortController().signal);
    const q = await api.loadWidgetProfile(new AbortController().signal);
    const a = await api.loadFont('ArkNative', '/media/native-dialog.ttf'),
      b = await api.loadFont('ArkNative', '/media/native-dialog.ttf');
    api.releaseFont(a);
    api.releaseFont(b);
    return { sameProfile: p === q, sameFont: a === b, fontRegistered: document.fonts.has(a) };
  });
  assert.deepEqual(reuse, { sameProfile: true, sameFont: true, fontRegistered: true });
  async function motion(selector, action) {
    await page.evaluate((selector) => {
      window.samples = [];
      const end = performance.now() + 650;
      const tick = () => {
        const e = document.querySelector(selector);
        samples.push({
          t: performance.now(),
          open: e?.open,
          hidden: e?.hidden,
          opacity: e ? +getComputedStyle(e).opacity : 0,
          inert: e?.inert,
          phase: e?.dataset.uiMotion,
          backdrop: e ? +getComputedStyle(e, '::backdrop').opacity : 0,
        });
        if (performance.now() < end) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    }, selector);
    await action();
    await page.waitForTimeout(700);
    return page.evaluate(() => samples);
  }
  const entered = await motion('#action-confirm', () =>
    page.evaluate(() => {
      void api.confirmAction('确认操作', '共用原版弹窗', '确认').then((v) => (window.accepted = v));
    }),
  );
  assert(entered.some((s) => s.phase === 'enter' && s.opacity > 0 && s.opacity < 1 && s.inert));
  const exited = await motion('#action-confirm', () => page.keyboard.press('Escape'));
  assert(exited.some((s) => s.phase === 'exit' && s.opacity > 0 && s.opacity < 1 && s.inert));
  assert.equal(await page.evaluate(() => accepted), false);
  await page.evaluate(() => {
    window.promptAbort = new AbortController();
    void resume
      .ask('取消', { percent: 50, target: {} }, promptAbort.signal)
      .then((v) => (window.cancelled = v))
      .catch((e) => {
        if (e.name !== 'AbortError') throw e;
        window.cancelled = null;
      });
    promptAbort.abort();
  });
  await page.waitForTimeout(350);
  assert.equal(await page.locator('#resume-prompt[open]').count(), 0);
  const inline = await motion('#inline-prompt', () =>
    page.evaluate(() => api.setPromptVisible(document.querySelector('#inline-prompt'), true)),
  );
  assert(inline.some((s) => s.phase === 'enter' && s.opacity > 0 && s.opacity < 1));
  await page.evaluate(() =>
    api.setPromptVisible(document.querySelector('#inline-prompt'), false, true),
  );
  assert.equal(requests.length, initial, 'Opening common UI fetched/decode-loaded assets again');
  await page.screenshot({ path: 'artifacts/player-verification/ui-preload-controls.png' });
  const allRequests = requests.length;
  await page.evaluate(() => api.clearCommonUi());
  await page.route('**/media/**', async (route) => {
    await new Promise((r) => setTimeout(r, 80));
    await route.continue().catch(() => {});
  });
  await page.evaluate(async () => {
    const c = new AbortController();
    setTimeout(() => c.abort(), 30);
    try {
      await api.prepareStartupUi(c.signal, () => {});
    } catch (e) {
      if (e.name !== 'AbortError') throw e;
    }
    api.clearCommonUi();
  });
  await page.waitForTimeout(600);
  const cancelled = await page.evaluate(() => api.commonUiStatus());
  assert.deepEqual(cancelled, { images: 0, fonts: 0, decodedImageBytes: 0, pending: 0 });
  assert.deepEqual(errors, []);
  await fs.writeFile(
    'artifacts/player-verification/ui-preload-proof.json',
    JSON.stringify(
      {
        shared,
        progress,
        memory,
        reuse,
        initialMediaRequests: allRequests,
        additionalModalMediaRequests: 0,
        entered,
        exited,
        cancelled,
        errors,
      },
      null,
      2,
    ),
  );
  console.log(
    'PASS shared startup UI, real image/font reuse, prompt motion/cancellation',
    memory,
    reuse,
  );
} finally {
  await browser.close();
}
