import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const env = { ...process.env };
const sdk = env.ANDROID_HOME ?? env.ANDROID_SDK_ROOT;
if (!sdk) throw new Error('Set ANDROID_HOME to the Android SDK directory.');
if (!env.NDK_HOME) {
  const versions = fs
    .readdirSync(path.join(sdk, 'ndk'))
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  env.NDK_HOME = path.join(sdk, 'ndk', versions.at(-1));
}
const hosts = fs.readdirSync(path.join(env.NDK_HOME, 'toolchains/llvm/prebuilt'));
const host = hosts.find((name) =>
  name.startsWith({ win32: 'windows', linux: 'linux', darwin: 'darwin' }[process.platform]),
);
if (!host) throw new Error('The NDK has no toolchain for this build host.');
const toolchain = path.join(env.NDK_HOME, 'toolchains/llvm/prebuilt', host);
const clang = fs
  .readdirSync(path.join(toolchain, 'lib/clang'))
  .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }))
  .at(-1);
const quote = (value) => `"${value.replaceAll('\\', '/')}"`;
for (const [target, triple] of [
  ['aarch64_linux_android', 'aarch64-linux-android'],
  ['armv7_linux_androideabi', 'armv7a-linux-androideabi'],
  ['i686_linux_android', 'i686-linux-android'],
  ['x86_64_linux_android', 'x86_64-linux-android'],
]) {
  env[`BINDGEN_EXTRA_CLANG_ARGS_${target}`] =
    `--target=${triple}24 --sysroot=${quote(path.join(toolchain, 'sysroot'))} -resource-dir=${quote(path.join(toolchain, 'lib/clang', clang))}`;
}
const args = process.argv.slice(2);
const action = args.shift() ?? 'build';
const verification = args.includes('--verification');
if (verification && (action !== 'build' || !args.includes('--debug')))
  throw Error('Android verification requires a debug build.');
env.ARKREADER_BUILD_KIND = verification ? 'verification' : 'production';
// The mobile config uses the same production frontend location. Verification
// overrides it explicitly and is never part of a signed release APK.
const verificationArgs = verification
  ? [
      '--features',
      'verification',
      '--config',
      JSON.stringify({ build: { frontendDist: '../artifacts/verification/frontend' } }),
    ]
  : [];
const iconOutput = fs.mkdtempSync(path.join(os.tmpdir(), 'arkreader-icons-'));
try {
  const icons = spawnSync(
    process.execPath,
    [
      'node_modules/@tauri-apps/cli/tauri.js',
      'icon',
      'src-tauri/icons/icon.json',
      '--output',
      iconOutput,
    ],
    { env, stdio: 'inherit' },
  );
  if (icons.status !== 0) throw new Error('Failed to generate Android launcher icons.');
  const resources = 'src-tauri/gen/android/app/src/main/res';
  for (const directory of fs.readdirSync(path.join(iconOutput, 'android'))) {
    if (directory === 'mipmap-anydpi-v26') continue;
    fs.cpSync(path.join(iconOutput, 'android', directory), path.join(resources, directory), {
      recursive: true,
    });
  }
  fs.copyFileSync(
    path.join(resources, 'mipmap-anydpi-v26/ic_launcher.xml'),
    path.join(resources, 'mipmap-anydpi-v26/ic_launcher_round.xml'),
  );
} finally {
  fs.rmSync(iconOutput, { recursive: true, force: true });
}
const assets = 'src-tauri/gen/android/app/src/main/assets/licenses';
fs.mkdirSync(assets, { recursive: true });
fs.cpSync('licenses', assets, { recursive: true });
const result = spawnSync(
  process.execPath,
  [
    'node_modules/@tauri-apps/cli/tauri.js',
    'android',
    action,
    '--config',
    'src-tauri/tauri.mobile.conf.json',
    ...verificationArgs,
    ...args.filter((arg) => arg !== '--verification'),
  ],
  { env, stdio: 'inherit' },
);
process.exit(result.status ?? 1);
