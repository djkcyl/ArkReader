import { defineConfig, type UserConfig } from 'vite';
import { resolve } from 'node:path';
import { readFileSync } from 'node:fs';
const version = JSON.parse(readFileSync('package.json', 'utf8')).version;
const downloadContent = readFileSync('src/app/download-content.html', 'utf8').replaceAll(
  '%EXTERNAL_ARROW%',
  readFileSync('src/app/external-arrow.svg', 'utf8'),
);
export default defineConfig(({ mode }): UserConfig => {
  const verification = process.env.ARKREADER_BUILD_KIND === 'verification';
  if (mode === 'web' && !/^engine\/[a-f0-9]{64}\/$/.test(process.env.VITE_ENGINE_PATH ?? ''))
    throw new Error('Build the Web engine with npm run web:build before bundling its frontend.');
  if (
    mode === 'web' &&
    !/^interface\/[a-f0-9]{64}\.bin$/.test(process.env.VITE_INTERFACE_PATH ?? '')
  )
    throw new Error('Package the common interface with npm run web:build.');
  return {
    base: './',
    plugins: [
      {
        name: 'app-version-html',
        transformIndexHtml: {
          order: 'pre',
          handler: (html) =>
            html
              .replaceAll('%DOWNLOAD_CONTENT%', downloadContent)
              .replaceAll('%APP_VERSION%', version)
              .replace(
                '</head>',
                `${verification ? '<meta name="arkreader-verification" content="true" />' : ''}</head>`,
              ),
        },
      },
    ],
    define: {
      __APP_VERSION__: JSON.stringify(version),
      __ARKREADER_VERIFY__: verification,
    },
    build: {
      outDir: verification
        ? `artifacts/verification/${mode === 'web' ? 'web' : 'frontend'}`
        : mode === 'web'
          ? 'web-dist'
          : 'dist',
      rollupOptions: {
        input:
          mode === 'web'
            ? { web: resolve('web.html'), download: resolve('download.html') }
            : { main: resolve('index.html'), startup: resolve('startup.html') },
      },
    },
    server: {
      proxy: { '/api': 'http://127.0.0.1:8017', '/media': 'http://127.0.0.1:8017' },
      watch: { ignored: ['**/artifacts/**', '**/src-tauri/target/**'] },
    },
    worker: { format: 'es' },
  };
});
