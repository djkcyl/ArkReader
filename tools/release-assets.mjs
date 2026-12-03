import fs from 'node:fs/promises';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { unzipSync, zipSync } from 'fflate';

const { version } = JSON.parse(await fs.readFile('package.json', 'utf8'));
const sourceCommit = spawnSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).stdout.trim();
if (!/^\d+\.\d+\.\d+$/.test(version) || !/^[a-f0-9]{40}$/.test(sourceCommit))
  throw Error('Invalid release identity');
async function manifest(id, files) {
  await fs.writeFile(
    `release/build-${id}.json`,
    JSON.stringify({ format: 1, id, version, sourceCommit, files }, null, 2) + '\n',
  );
}
// Let the selected mode finish naturally. process.exit() can deadlock V8
// shutdown while a background compiler is waiting for main-thread GC.
// https://github.com/nodejs/node/issues/64274
if (process.argv.includes('--web')) {
  const root = path.resolve('web-dist'),
    files = {};
  const build = JSON.parse(await fs.readFile(path.join(root, 'build.json'), 'utf8'));
  if (build.verification) throw Error('Verification builds cannot be released.');
  if (build.version !== version || build.sourceCommit !== sourceCommit)
    throw Error('Web build does not match release source');
  if (!/^engine\/[a-f0-9]{64}\/$/.test(build.engine ?? ''))
    throw Error('Web engine identity missing');
  async function collect(folder) {
    for (const item of await fs.readdir(folder, { withFileTypes: true })) {
      const file = path.join(folder, item.name);
      if (item.isDirectory()) await collect(file);
      else if (item.isFile())
        files[path.relative(root, file).replaceAll('\\', '/')] = new Uint8Array(
          await fs.readFile(file),
        );
      else throw Error('Unexpected web deployment entry');
    }
  }
  await collect(root);
  for (const name of [
    'index.html',
    'sw.js',
    build.engine + 'arkreader-web.js',
    build.engine + 'arkreader_web.wasm',
    'licenses/FFmpeg-LICENSE.txt',
    'licenses/FFmpeg-SOURCE.txt',
    '.nojekyll',
  ])
    if (!files[name]) throw Error('Incomplete web deployment: ' + name);
  const name = `ArkReader-${version}-web.zip`,
    bytes = zipSync(files, { level: 6 });
  await fs.mkdir('release', { recursive: true });
  await fs.writeFile(path.join('release', name), bytes);
  const hash = createHash('sha256').update(bytes).digest('hex');
  await fs.writeFile('release/SHA256SUMS-web.txt', `${hash}  ${name}\n`);
  await manifest('web', { [name]: hash });
  console.log(`${hash}  ${name}`);
} else if (process.argv.includes('--android')) {
  const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT;
  if (!sdk) throw new Error('ANDROID_HOME is required to verify the release APKs');
  const versions = (await fs.readdir(path.join(sdk, 'build-tools')))
    .filter((name) => /^\d+\.\d+\.\d+$/.test(name))
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  if (!versions.length) throw new Error('Android build-tools are missing');
  const buildTools = path.join(sdk, 'build-tools', versions.at(-1));
  const java = process.env.JAVA_HOME
    ? path.join(process.env.JAVA_HOME, 'bin', process.platform === 'win32' ? 'java.exe' : 'java')
    : 'java';
  const run = (command, args) => {
    const result = spawnSync(command, args, { encoding: 'utf8', windowsHide: true });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error(result.stderr || 'APK verification failed');
    return result.stdout;
  };
  const abiFormats = {
    'arm64-v8a': [2, 183],
    'armeabi-v7a': [1, 40],
    x86: [1, 3],
    x86_64: [2, 62],
  };
  let certificate, versionCode;
  const packages = [];
  for (const [arch, abis] of [
    ['arm64', ['arm64-v8a']],
    ['universal', Object.keys(abiFormats)],
  ]) {
    const folder = `src-tauri/gen/android/app/build/outputs/apk/${arch}/release`;
    const files = (await fs.readdir(folder)).filter((name) => name.endsWith('.apk'));
    if (files.length !== 1) throw Error(`Expected one Android ${arch} APK, found ${files.length}`);
    const source = path.join(folder, files[0]);
    const badging = run(
      path.join(buildTools, process.platform === 'win32' ? 'aapt2.exe' : 'aapt2'),
      ['dump', 'badging', source],
    );
    const actualAbis = [...(badging.match(/^native-code:(.*)$/m)?.[1] ?? '').matchAll(/'([^']+)'/g)]
      .map((match) => match[1])
      .sort();
    const code = badging.match(/\bversionCode='(\d+)'/)?.[1];
    if (
      !badging.includes("package: name='io.arkreader.mobile'") ||
      !badging.includes(`versionName='${version}'`) ||
      !code ||
      (versionCode && code !== versionCode) ||
      JSON.stringify(actualAbis) !== JSON.stringify([...abis].sort())
    )
      throw Error(`The Android ${arch} APK identity or ABI set does not match the release`);
    versionCode = code;
    const signatureInfo = run(java, [
      '-jar',
      path.join(buildTools, 'lib/apksigner.jar'),
      'verify',
      '--print-certs',
      source,
    ]);
    const certificates = [
      ...new Set(
        [...signatureInfo.matchAll(/\bcertificate SHA-256 digest: ([a-f0-9]{64})/gi)].map((match) =>
          match[1].toLowerCase(),
        ),
      ),
    ].sort();
    if (!certificates.length) throw Error(`Could not read Android ${arch} signing certificates`);
    const identity = JSON.stringify(certificates);
    if (certificate && certificate !== identity)
      throw Error('Android APKs must use the same release signing certificate');
    certificate = identity;
    const bytes = await fs.readFile(source);
    const libraries = unzipSync(bytes, { filter: (file) => file.name.startsWith('lib/') });
    for (const abi of abis) {
      const [elfClass, machine] = abiFormats[abi];
      for (const name of ['libarkreader_app.so', 'libarkreader_ffmpeg.so']) {
        const elf = libraries[`lib/${abi}/${name}`];
        if (
          !elf ||
          elf.length < 20 ||
          elf[0] !== 0x7f ||
          elf[1] !== 0x45 ||
          elf[2] !== 0x4c ||
          elf[3] !== 0x46 ||
          elf[4] !== elfClass ||
          elf[5] !== 1 ||
          (elf[18] | (elf[19] << 8)) !== machine
        )
          throw Error(`Missing or wrong-architecture Android library: ${abi}/${name}`);
      }
    }
    packages.push({ arch, name: `ArkReader-${version}-android-${arch}.apk`, bytes });
  }
  await fs.mkdir('release', { recursive: true });
  for (const { arch, name, bytes } of packages) {
    const hash = createHash('sha256').update(bytes).digest('hex');
    await fs.writeFile(path.join('release', name), bytes);
    await fs.writeFile(`release/SHA256SUMS-android-${arch}.txt`, `${hash}  ${name}\n`);
    await manifest(`android-${arch}`, { [name]: hash });
    console.log(`${hash}  ${name}`);
  }
} else {
  const platform = { win32: 'windows', darwin: 'macos', linux: 'linux' }[process.platform];
  const arch = process.arch === 'arm64' ? 'arm64' : 'x64';
  const formats = {
    windows: [
      ['portable', '.zip', 'portable.zip'],
      ['nsis', '-setup.exe', 'setup.exe'],
    ],
    macos: [
      ['portable', '.zip', 'app.zip'],
      ['dmg', '.dmg', 'dmg'],
    ],
    linux: [
      ['appimage', '.AppImage', 'AppImage'],
      ['deb', '.deb', 'deb'],
    ],
  }[platform];
  await fs.mkdir('release', { recursive: true });
  const checksums = [];
  for (const [directory, extension, suffix] of formats) {
    const folder = `src-tauri/target/release/bundle/${directory}`;
    const files = (await fs.readdir(folder)).filter(
      (name) => name.includes(version) && name.endsWith(extension),
    );
    if (files.length !== 1)
      throw new Error(`Expected one ${directory} package for ${version}, found ${files.length}`);
    const source = path.join(folder, files[0]);
    const separator = ['dmg', 'deb', 'AppImage'].includes(suffix) ? '.' : '-';
    const name = `ArkReader-${version}-${platform}-${arch}${separator}${suffix}`;
    const bytes = await fs.readFile(source);
    await fs.writeFile(path.join('release', name), bytes);
    checksums.push(`${createHash('sha256').update(bytes).digest('hex')}  ${name}`);
  }
  await fs.writeFile(`release/SHA256SUMS-${platform}-${arch}.txt`, checksums.join('\n') + '\n');
  await manifest(
    `${platform}-${arch}`,
    Object.fromEntries(
      checksums.map((line) => {
        const [hash, file] = line.split('  ');
        return [file, hash];
      }),
    ),
  );
  console.log(checksums.join('\n'));
}
