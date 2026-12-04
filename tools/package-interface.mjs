// Maintainer operation: export the common interface from a configured resource
// engine, whose source packages have already passed publisher hash validation.
import fs from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { unzipSync, zipSync } from 'fflate';
import path from 'node:path';
import { format, resolveConfig } from 'prettier';

const origin = process.argv[2];
if (!origin)
  throw Error('Usage: node tools/package-interface.mjs http://127.0.0.1:59280 | --prune');
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex');
const target = 'src-tauri/crates/resource-engine/assets';

// These game-only controls have no interaction or rendering consumer in ArkReader.
// Keep anchors where the existing layout explicitly switches the control off.
const omitted = {
  cg_gallery_collection_state: [
    'container_panel/panel_favorite_none',
    'container_panel/panel_ui/btn_favorite',
    'container_panel/panel_ui/panel_right_up_favorite',
  ],
  cg_gallery_inspect_state: ['container/panel_ui/group_favorite'],
  stage_mix_story_brief_state: [
    'content/layer_content/panel_right/variant_ss/button_story',
    'content/layer_content/panel_right/variant_ss/variant_retro/variant_unlocked/button_reward',
  ],
  activity_review_detail_state: ['page_container/panel_locked'],
  activity_review_item: ['locked_panel'],
  mini_review_detail_state: ['parent_trial'],
  stage_mix_story_overall_group_item_view: ['feature_core_reward'],
};
const rewardAnchor =
  'content/layer_switches/group_switches/group_content/group_display_features/button_core_reward';

function pruneLayout(layout) {
  let removed = 0;
  for (const [name, prefixes] of Object.entries(omitted)) {
    const prefab = layout.prefabs[name];
    if (!prefab) continue;
    const absent = (value) =>
      typeof value === 'string' && prefixes.some((p) => value === p || value.startsWith(p + '/'));
    for (const key of Object.keys(prefab.nodes))
      if (absent(key)) {
        delete prefab.nodes[key];
        removed++;
      }
    for (const node of Object.values(prefab.nodes))
      for (const [key, value] of Object.entries(node.bindings ?? {}))
        if (absent(value)) delete node.bindings[key];
  }
  const overall = layout.prefabs.stage_mix_story_overall_state;
  if (overall?.nodes[rewardAnchor]) {
    overall.nodes[rewardAnchor].active = false;
    for (const key of Object.keys(overall.nodes))
      if (key.startsWith(rewardAnchor + '/')) {
        delete overall.nodes[key];
        removed++;
      }
  }
  return removed;
}

function references(value, files) {
  const found = new Set();
  JSON.stringify(value, (_key, value) => {
    if (typeof value === 'string') {
      if (value.startsWith('/media/')) found.add(value.slice(7));
      else if (files.has(value)) found.add(value);
    }
    return value;
  });
  return found;
}

async function runtimeSources() {
  const text = [];
  async function visit(directory) {
    for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
      const name = path.join(directory, entry.name);
      if (entry.isDirectory()) await visit(name);
      else if (/\.(ts|js|css|html)$/.test(entry.name)) text.push(await fs.readFile(name, 'utf8'));
    }
  }
  await visit('src');
  for (const name of await fs.readdir('.'))
    if (name.endsWith('.html')) text.push(await fs.readFile(name, 'utf8'));
  return text.join('\n');
}

async function writeInterface(source, profile, files, assets) {
  const before = new Set(files.keys());
  let layout = JSON.parse(new TextDecoder().decode(files.get('native-catalog-layout.json')));
  for (const [oldName, asset] of [...assets]) {
    if (asset.kind !== 'font' || asset.size <= 1024 * 1024) continue;
    const family =
      asset.sourceFont ??
      Object.entries(layout.fonts).find(([, url]) => url === '/media/' + oldName)?.[0];
    if (!family) throw Error('Game font binding missing: ' + oldName);
    const name = family === '方正特雅宋_GBK' ? 'catalog-title-font.otf' : oldName;
    asset.sourceFont = family;
    if (name === oldName) continue;
    assets.delete(oldName);
    assets.set(name, { ...asset, name, url: '/media/' + name });
    if (files.has(oldName)) {
      files.set(name, files.get(oldName));
      files.delete(oldName);
    }
    for (const [key, bytes] of files) {
      if (!key.endsWith('.json')) continue;
      const text = new TextDecoder()
        .decode(bytes)
        .replaceAll('/media/' + oldName, '/media/' + name);
      const updated = new TextEncoder().encode(text);
      files.set(key, updated);
      Object.assign(assets.get(key), {
        size: updated.length,
        bytes: updated.length,
        sha256: sha(updated),
      });
    }
    layout = JSON.parse(new TextDecoder().decode(files.get('native-catalog-layout.json')));
  }
  const removedNodes = pruneLayout(layout);
  const bytes = new TextEncoder().encode(JSON.stringify(layout));
  files.set('native-catalog-layout.json', bytes);
  Object.assign(assets.get('native-catalog-layout.json'), {
    size: bytes.length,
    bytes: bytes.length,
    sha256: sha(bytes),
  });
  // Source literals cover direct UI/CSS consumers. JSON traversal covers nested
  // sprites, state variants, animation textures, fonts, cursor frames and sounds.
  // The catalogue layout itself is entered through the Rust resource engine.
  const sourceText = await runtimeSources();
  const pending = [
    'native-catalog-layout.json',
    ...references(profile, files),
    ...[...files.keys()].filter((name) => sourceText.includes(name)),
  ];
  const used = new Set();
  while (pending.length) {
    const name = pending.pop();
    if (used.has(name)) continue;
    const bytes = files.get(name);
    if (!bytes && !assets.get(name)?.sourceFont)
      throw Error('Missing packaged interface dependency: ' + name);
    used.add(name);
    if (bytes && name.endsWith('.json'))
      pending.push(...references(JSON.parse(new TextDecoder().decode(bytes)), files));
  }
  for (const name of files.keys())
    if (!used.has(name)) {
      files.delete(name);
      assets.delete(name);
    }
  // Game fonts remain named dependencies, supplied by ClientAssets at initialization.
  const packaged = new Map([...files].filter(([name]) => !assets.get(name)?.sourceFont));
  const ordered = [...packaged.entries()].sort(([a], [b]) => a.localeCompare(b));
  const archive = zipSync(
    Object.fromEntries(
      ordered.map(([name, bytes]) => [name, [bytes, { mtime: new Date(2000, 0, 1) }]]),
    ),
    { level: 9 },
  );
  const manifest = {
    format: 1,
    source,
    sha256: sha(archive),
    profile,
    assets: [...assets.values()].sort((a, b) => a.name.localeCompare(b.name)),
  };
  await fs.writeFile(target + '/interface-ui.bin', archive);
  const manifestPath = target + '/interface-ui.json';
  await fs.writeFile(
    manifestPath,
    await format(JSON.stringify(manifest), {
      ...(await resolveConfig(manifestPath)),
      filepath: manifestPath,
    }),
  );
  console.log(
    JSON.stringify(
      {
        files: assets.size,
        bundledFiles: packaged.size,
        gameFonts: [...assets.values()].filter((a) => a.sourceFont).length,
        removed: [...before].filter((name) => !used.has(name)),
        removedNodes,
        archiveBytes: archive.length,
        contentBytes: ordered.reduce((sum, [, b]) => sum + b.length, 0),
        sha256: manifest.sha256,
        source,
      },
      null,
      2,
    ),
  );
}

if (origin === '--prune') {
  const manifest = JSON.parse(await fs.readFile(target + '/interface-ui.json', 'utf8'));
  const bytes = await fs.readFile(target + '/interface-ui.bin');
  if (sha(bytes) !== manifest.sha256) throw Error('Packaged interface checksum mismatch');
  const files = new Map(Object.entries(unzipSync(bytes)));
  for (const asset of manifest.assets) {
    if (asset.sourceFont && !files.has(asset.name)) continue;
    const bytes = files.get(asset.name);
    if (!bytes || bytes.length !== asset.size || sha(bytes) !== asset.sha256)
      throw Error('Packaged interface asset changed: ' + asset.name);
  }
  await writeInterface(
    manifest.source,
    manifest.profile,
    files,
    new Map(manifest.assets.map((asset) => [asset.name, asset])),
  );
  process.exit(0);
}
async function read(path) {
  const response = await fetch(new URL(path, origin));
  if (!response.ok) throw Error(`${path}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}
const json = async (path) => JSON.parse(new TextDecoder().decode(await read(path)));
const status = await json('/api/status');
if (!status.baseResources?.ready) throw Error('Finish source initialization first');
if (!status.interfaceExport)
  throw Error('Build resource_probe with --features interface-export to read live source assets');
const profile = await json('/api/profile');
const inventory = await json('/api/ui-resources');
const catalogue = await json('/api/native-catalog');
const operation = await (
  await fetch(new URL('/api/native-catalog/prepare', origin), {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ view: { screen: 'lines', line: catalogue.lines[0].id } }),
  })
).json();
if (!operation.id) throw Error(operation.detail || 'Cannot prepare catalogue interface');
let prepared;
for (;;) {
  const state = await json(`/api/operations/${operation.id}`);
  if (!state.running) {
    if (state.state !== 'completed') throw Error(state.error || 'Catalogue preparation failed');
    prepared = state.result;
    break;
  }
  await new Promise((resolve) => setTimeout(resolve, 200));
}
const layout = prepared.layout;
if (!layout?.prefabs || !layout.fontNames) throw Error('Missing original catalogue interface');
if (Object.keys(layout.prefabs).some((key) => key.includes('/')))
  throw Error('Rebuild interface-export with scoped catalogue support before packaging');
// Per-activity card prefabs remain bound to their own live resource versions.
for (const key of Object.keys(layout.prefabs)) if (key.includes('/')) delete layout.prefabs[key];
layout.fonts = Object.fromEntries(
  Object.entries(layout.fonts).filter(([name]) => layout.fontNames.includes(name)),
);
const excluded = new Set(['native-filter-profile.json', 'native-blocker-profile.json']);
const files = new Map();
const assets = new Map();
const pending = inventory.assets.filter((item) => !excluded.has(item.name));
const aliases = new Map();
function enqueue(value) {
  JSON.stringify(value, (_key, value) => {
    if (typeof value === 'string' && value.startsWith('/media/')) {
      const name = value.slice('/media/'.length);
      if (!files.has(name) && !pending.some((row) => row.name === name))
        pending.push({
          name,
          url: value,
          kind: /\.(ttf|otf)$/.test(name)
            ? 'font'
            : name.endsWith('.json')
              ? 'json'
              : name.endsWith('.wav')
                ? 'audio'
                : 'image',
        });
    }
    return value;
  });
}
enqueue(layout);
while (pending.length) {
  const item = pending.shift();
  if (!/^[a-zA-Z0-9._-]+$/.test(item.name)) throw Error('Invalid interface filename');
  if (files.has(item.name)) continue;
  const bytes = await read(item.url);
  files.set(item.name, bytes);
  const entry = { ...item, sha256: sha(bytes), size: bytes.length };
  if (item.kind === 'image') {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (view.getUint32(0) !== 0x89504e47) throw Error('Expected PNG: ' + item.name);
    entry.width = view.getUint32(16);
    entry.height = view.getUint32(20);
  }
  if (item.kind === 'json') {
    const value = JSON.parse(new TextDecoder().decode(bytes));
    enqueue(value);
  }
  assets.set(item.name, entry);
}
const byContent = new Map(
  [...assets.values()].filter((a) => a.name.startsWith('native-')).map((a) => [a.sha256, a.name]),
);
for (const item of assets.values()) {
  if (item.name.startsWith('native-')) continue;
  const canonical = byContent.get(item.sha256) ?? item.sha256 + '.' + item.name.split('.').pop();
  if (canonical !== item.name) aliases.set(item.name, canonical);
}
for (const [oldName, name] of aliases) {
  if (files.has(name)) {
    files.delete(oldName);
    assets.delete(oldName);
    continue;
  }
  files.set(name, files.get(oldName));
  files.delete(oldName);
  const entry = assets.get(oldName);
  assets.delete(oldName);
  assets.set(name, { ...entry, name, url: '/media/' + name });
}
files.set('native-catalog-layout.json', new TextEncoder().encode(JSON.stringify(layout)));
assets.set('native-catalog-layout.json', {
  name: 'native-catalog-layout.json',
  url: '/media/native-catalog-layout.json',
  kind: 'json',
});
for (const [name, bytes] of files) {
  if (!name.endsWith('.json')) continue;
  let text = new TextDecoder().decode(bytes);
  for (const [oldName, name] of aliases)
    text = text.replaceAll('/media/' + oldName, '/media/' + name);
  const updated = new TextEncoder().encode(text);
  files.set(name, updated);
  Object.assign(assets.get(name), {
    sha256: sha(updated),
    size: updated.length,
    bytes: updated.length,
  });
}
await writeInterface(
  {
    origin: status.resourceSource,
    resourceVersion: status.version,
    clientVersion: status.clientVersion,
    interfaceClient: profile.source,
  },
  profile,
  files,
  assets,
);
