import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
const origin = process.env.ARKREADER_STREAM_ORIGIN ?? 'http://127.0.0.1:5178';
const browser = await chromium.launch({
  channel: 'msedge',
  headless: true,
  args: ['--autoplay-policy=no-user-gesture-required'],
});
const page = await browser.newPage({ viewport: { width: 1280, height: 720 } }),
  errors = [],
  requests = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('response', (r) => {
  if (r.url().includes('/media/')) requests.push({ url: r.url(), status: r.status() });
});
const proof = { stories: [], movies: [] };
try {
  await page.goto(origin + '/tests/fixtures/stream-playback.html');
  await page.waitForFunction(() => window.ready);
  for (const id of ['obt/guide/beg/0_welcome_to_guide', 'obt/main/level_main_08-01_beg']) {
    console.log('PREPARE', id);
    const meta = await page.evaluate((id) => openStory(id), id);
    console.log(meta);
    let state;
    for (let i = 0; i < 3000; i++) {
      state = await page.evaluate(() => {
        const p = player,
          r = resources.renderer;
        p.paused = false;
        for (let n = 0; n < 60 && !p.finished && !p.error; n++) {
          p.tick(1 / 30);
          host.continueBattle(p);
          r.draw(p);
          if (p.atEnd && p.scheduler.index === p.scheduler.commands.length - 1) break;
          if (p.choices.length) p.choose(0);
          else if (
            p.atEnd ||
            ['dialog', 'multiline', 'subtitle', 'sticker', 'stickerclear', 'stickertween'].includes(
              p.scheduler.current?.name,
            )
          )
            p.advance();
        }
        p.paused = true;
        return {
          finished: p.finished,
          atEnd: p.atEnd,
          error: p.error,
          index: p.scheduler.index,
          total: p.scheduler.commands.length,
          unknown: p.scheduler.unknownCommands,
          images: r.images.size,
        };
      });
      assert(!state.error, state.error);
      if (state.finished || (state.atEnd && state.index === state.total - 1)) break;
    }
    assert(
      state.finished || (state.atEnd && state.index === state.total - 1),
      'Story did not complete: ' + JSON.stringify(state),
    );
    assert.equal(state.unknown.length, 0);
    proof.stories.push({ ...meta, ...state });
    await page.screenshot({ path: 'artifacts/player-verification/stream-story.png' });
    await page.evaluate(() => closeStory());
    await page.waitForTimeout(100);
    assert(
      await page.evaluate(
        () =>
          old.audio.context.state === 'closed' &&
          old.audio.buffers.size === 0 &&
          old.renderer.images.size === 0,
      ),
    );
  }
  for (const id of [
    'activities/act38side/level_act38side_entry',
    'activities/act20side/level_act20side_entry',
  ]) {
    console.log('MOVIE', id);
    const meta = await page.evaluate((id) => openStory(id), id);
    console.log(meta);
    await page.evaluate(() => {
      for (let n = 0; n < 2000 && !player.video && !player.error; n++) {
        player.tick(1 / 30);
        resources.renderer.draw(player);
        if (player.choices.length) player.choose(0);
        else if (['dialog', 'multiline'].includes(player.scheduler.current?.name)) player.advance();
      }
      if (player.error) throw Error(player.error);
      player.setPaused(false);
    });
    await page.waitForFunction(() => player.host.video?.frame?.currentTime > 0.5, null, {
      timeout: 120000,
    });
    await page.waitForTimeout(700);
    await page.evaluate(() => player.setPaused(true));
    const paused = await page.evaluate(() => player.host.video.frame.currentTime);
    await page.waitForTimeout(250);
    assert(
      Math.abs((await page.evaluate(() => player.host.video.frame.currentTime)) - paused) < 0.1,
    );
    await page.evaluate(async () => {
      const video = player.host.video.frame;
      const ready = new Promise((resolve, reject) => {
        video.addEventListener('seeked', resolve, { once: true });
        setTimeout(() => reject(Error('Movie seek stalled')), 15000);
      });
      video.currentTime = 8;
      await ready;
      player.setPaused(false);
    });
    await page.waitForFunction(() => player.host.video.frame.currentTime > 8.5, null, {
      timeout: 20000,
    });
    const result = await page.evaluate(() => {
      const v = player.host.video.frame,
        c = document.createElement('canvas');
      c.width = 128;
      c.height = 72;
      const x = c.getContext('2d');
      x.drawImage(v, 0, 0, 128, 72);
      return {
        width: v.videoWidth,
        height: v.videoHeight,
        duration: v.duration,
        time: v.currentTime,
        rms: audioRms,
        visible: x.getImageData(0, 0, 128, 72).data.some((v, i) => i % 4 !== 3 && v > 20),
      };
    });
    assert(result.visible);
    assert(result.rms > 0.00001, 'Movie audio was silent');
    proof.movies.push({ ...meta, ...result });
    await page.evaluate(() => closeStory());
  }
  await page.waitForTimeout(150);
  proof.memory = await (await fetch(origin + '/api/resource-memory')).json();
  assert.equal(proof.memory.runtimeMediaFiles, 0, 'Decoded media files were written');
  assert.deepEqual(errors, []);
  assert(
    requests.every((r) => r.status < 400),
    JSON.stringify(requests.filter((r) => r.status >= 400)),
  );
  assert(requests.some((r) => r.url.includes('/pixels/')));
  assert(requests.some((r) => r.status === 206));
  await fs.writeFile(
    'artifacts/player-verification/stream-playback-proof.json',
    JSON.stringify(proof, null, 2),
  );
  console.log('PASS', JSON.stringify(proof));
} finally {
  await page.evaluate(() => window.closeStory?.()).catch(() => {});
  await browser.close();
}
