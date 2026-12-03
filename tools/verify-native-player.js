// Runs in the packaged app with an isolated profile.
void (async () => {
  const invoke = window.__TAURI__.core.invoke,
    sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    check = (v, m) => {
      if (!v) throw Error(m);
    };
  const until = async (f, label) => {
    const end = Date.now() + 240000;
    while (!(await f())) {
      if (Date.now() > end) throw Error(label);
      await sleep(40);
    }
  };
  const click = (s) => {
    const e = document.querySelector(s);
    check(e, 'Missing ' + s);
    e.click();
  };
  const errors = [];
  window.addEventListener('error', (e) => errors.push(e.message));
  window.addEventListener('unhandledrejection', (e) => errors.push(String(e.reason)));
  try {
    click('[data-page="library"]');
    click('#library-tab-catalog');
    const catalog = await (await fetch('/api/catalog')).json(),
      id = 'obt/guide/beg/0_welcome_to_guide',
      group = catalog.groups.find((g) => g.stories.some((s) => s.id === id));
    click(`#catalog-nav [data-category="${group.category}"]`);
    click(`.archive-card[data-group="${group.id}"]`);
    click(`.story-track[data-story="${id}"]`);
    click('#start');
    await until(() => window.arkreader?.player?.pack.id === id, 'Guide did not start');
    for (let i = 0; i < 8; i++) {
      arkreader.player.advance();
      arkreader.player.tick(1);
      await sleep(30);
    }
    click('#settings');
    await until(() => document.querySelector('#reading-settings').open, 'Settings missing');
    await sleep(300);
    document
      .querySelector('#reading-settings')
      .dispatchEvent(new Event('cancel', { cancelable: true }));
    await sleep(220);
    click('#leave-story');
    await until(() => document.querySelector('#player-panel').hidden, 'Story exit failed');
    const old = window.fetch,
      calls = [];
    window.fetch = (input, init) => {
      if (String(input).includes('/native-catalog/prepare')) calls.push(String(input));
      return old(input, init);
    };
    click('.catalog-native-toggle');
    const ready = () => {
      const root = document.querySelector('.native-catalog-host');
      if (
        root.querySelector('.native-catalog-status').dataset.mode === 'error' &&
        !root.querySelector('.native-catalog-status').hidden
      )
        throw Error(root.textContent);
      return (
        !root.hidden &&
        root.querySelector('.native-catalog-status').hidden &&
        !root.querySelector('.native-catalog-canvas').inert
      );
    };
    await until(ready, 'Original catalog missing');
    if (!document.querySelector('.native-catalog-host [aria-label="乐章收录"]')) {
      click('.native-catalog-host [aria-label="返回"]');
      await until(
        () => ready() && document.querySelector('.native-catalog-host [aria-label="乐章收录"]'),
        'Storyline page missing',
      );
    }
    click('.native-catalog-host [aria-label="乐章收录"]');
    await until(() => document.querySelector('.native-catalog-overall-story'), 'Overview missing');
    await until(
      () =>
        ready() &&
        document.querySelectorAll('.native-catalog-host .native-catalog-page').length === 1,
      'Overview did not finish painting',
    );
    const root = document.querySelector('.native-catalog-host'),
      cards = root.querySelectorAll('.native-catalog-overall-story').length,
      images = root.querySelectorAll('img').length;
    check(cards > images, 'Overview expanded all offscreen images');
    const count = calls.length;
    click('[data-page="resources"]');
    await until(() => root.hidden, 'Original mode not suspended');
    click('[data-page="library"]');
    await until(ready, 'Original catalog did not resume');
    check(calls.length === count, 'Warm view repeated preparation');
    click('.native-catalog-host [aria-label="返回剧情目录"]');
    document.dispatchEvent(new Event('arkreader-release-idle-ui'));
    const music = document.querySelector('#home-music-enabled');
    if (music.checked) music.click();
    await until(
      async () => (await (await fetch('/api/resource-memory')).json()).leases === 0,
      'Resources not released',
    );
    const memory = await (await fetch('/api/resource-memory')).json();
    check(memory.runtimeMediaFiles === 0, 'Media written to disk');
    check(!errors.length, errors.join('\n'));
    window.fetch = old;
    await invoke('app_frontend_log', {
      message:
        'ARKREADER_PLAYER_VERIFIED ' +
        JSON.stringify({
          story: id,
          overview: { cards, images },
          prepareCalls: count,
          memory,
          errors,
        }),
    });
  } catch (error) {
    await invoke('app_frontend_log', {
      message: 'ARKREADER_PLAYER_FAILED ' + String(error) + '\n' + error.stack,
    });
  } finally {
    await invoke('app_quit');
  }
})();
