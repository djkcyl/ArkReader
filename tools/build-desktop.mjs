import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const args = process.argv.slice(2);
const portableOnly = args.includes('--portable-only');
const verification = args.includes('--verification');
const env = { ...process.env, ARKREADER_BUILD_KIND: verification ? 'verification' : 'production' };
if (verification) {
  env.CARGO_TARGET_DIR = path.resolve('src-tauri/target/verification');
  env.CARGO_PROFILE_RELEASE_LTO = 'false';
  env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16';
}
if (
  args.some(
    (arg) => arg === '--profile' || (arg.includes('verification') && arg !== '--verification'),
  )
)
  throw Error('Use --verification for a separate verification build.');
if (portableOnly && process.platform !== 'win32')
  throw Error('The portable-only development build targets Windows.');
const bundles = { win32: 'nsis', darwin: 'app,dmg', linux: 'appimage,deb' }[process.platform];
if (!bundles) throw Error('Unsupported desktop host: ' + process.platform);
const media = spawnSync(process.execPath, ['tools/prepare-native.mjs'], { stdio: 'inherit' });
if (media.status !== 0) process.exit(media.status ?? 1);
const result = spawnSync(
  process.execPath,
  [
    'node_modules/@tauri-apps/cli/tauri.js',
    'build',
    ...(verification
      ? [
          '--features',
          'verification',
          '--config',
          JSON.stringify({ build: { frontendDist: '../artifacts/verification/frontend' } }),
        ]
      : []),
    ...(portableOnly || (verification && process.platform === 'win32')
      ? ['--no-bundle']
      : [
          '--bundles',
          verification && process.platform === 'darwin'
            ? 'app'
            : verification
              ? 'appimage'
              : bundles,
        ]),
    ...args.filter((arg) => !['--portable-only', '--verification'].includes(arg)),
  ],
  { env, stdio: 'inherit' },
);
if (result.status !== 0) process.exit(result.status ?? 1);
if (verification) {
  const output = path.resolve('src-tauri/target/verification/release');
  if (process.platform === 'win32')
    fs.cpSync('src-tauri/resources/native', path.join(output, 'native'), { recursive: true });
  console.log('Verification build: ' + output);
  process.exit(0);
}
if (process.platform === 'win32' || process.platform === 'darwin') {
  const portable = spawnSync(process.execPath, ['tools/build-portable.mjs'], { stdio: 'inherit' });
  process.exit(portable.status ?? 1);
}
