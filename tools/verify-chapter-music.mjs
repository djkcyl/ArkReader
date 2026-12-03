import fs from 'node:fs/promises';
import assert from 'node:assert/strict';
import { build } from 'esbuild';

const bundle = await build({
  entryPoints: ['src/app/chapter-music.ts'],
  bundle: true,
  platform: 'node',
  format: 'esm',
  write: false,
});
const { chooseChapterMusic: choose, chapterClockDelay } = await import(
  'data:text/javascript;base64,' + Buffer.from(bundle.outputFiles[0].text).toString('base64')
);
const fixture = JSON.parse(await fs.readFile('tests/fixtures/chapter-music.json', 'utf8'));
const get = (id) => fixture.tracks.find((t) => t.id === id);
const watched = (ids) =>
  Object.fromEntries(ids.map((id) => [id, { percent: 100, complete: true, skipped: false }]));
const now = Date.parse('2026-12-03T04:00:00Z');

const ursus = get('act10d5');
for (let n = 0; n <= 7; n++) {
  const expected = n < 3 ? '.0' : n < 6 ? '.3' : 'default';
  assert(
    choose(ursus, undefined, watched(ursus.automatic.stories.slice(0, n)), now).option.id.endsWith(
      expected,
    ),
  );
}
assert(
  choose(
    ursus,
    undefined,
    { [ursus.automatic.stories[0]]: { complete: false, percent: 99, skipped: true } },
    now,
  ).option.id.endsWith('.0'),
);
for (const id of ['act44side', 'act53side', 'act55side']) {
  const chapter = get(id),
    gate = chapter.automatic.entries.find((e) => e.stories.length);
  const before = choose(chapter, undefined, {}, now, undefined, () => 0);
  const after = choose(chapter, undefined, watched(gate.stories), now, before.memory, () => 0);
  assert.notEqual(before.option.id, after.option.id);
  assert.equal(after.option.id, gate.option);
  assert.equal(
    choose(chapter, before.option.id, watched(gate.stories), now, after.memory).option.id,
    before.option.id,
  );
}
const clock = get('act27side');
for (const [time, day] of [
  ['2026-12-02T21:59:59.999Z', false],
  ['2026-12-02T22:00:00Z', true],
  ['2026-12-03T09:59:59.999Z', true],
  ['2026-12-03T10:00:00Z', false],
])
  assert.equal(choose(clock, undefined, {}, Date.parse(time)).option.id === 'default', day);
assert.equal(choose(clock, 'default', {}, Date.parse('2026-12-03T12:00:00Z')).option.id, 'default');
assert(chapterClockDelay(clock.automatic, Date.parse('2026-12-03T09:59:59.900Z')) <= 120);
const unknown = structuredClone(get('act55side'));
unknown.automatic.entries[1].stories = null;
assert.equal(choose(unknown, undefined, {}, now).option.id, 'default');
const unavailable = structuredClone(clock);
unavailable.options[1].state = 'unavailable';
assert.equal(choose(unavailable, unavailable.options[1].id, {}, now).option.id, 'default');
for (const id of ['act3d0', 'act45side'])
  assert.equal(choose(get(id), undefined, {}, now).option.id, 'default');
console.log(
  'Chapter music: count thresholds, story gates, clock boundaries, manual overrides and default fallback passed.',
);
