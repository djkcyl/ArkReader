import { sha256, assets } from '../../src-tauri/crates/resource-engine/assets/interface-ui.json';

const packaged = new Set(
  assets.filter((asset) => !('sourceFont' in asset)).map((asset) => asset.name),
);

/** Web UI bytes are served from the app cache, outside the busy resource worker. */
export function builtinMediaUrl(file: string): string {
  const path = '/media/' + file;
  return import.meta.env.VITE_RUNTIME === 'web' && packaged.has(file)
    ? `${path}?interface=${sha256}`
    : path;
}
