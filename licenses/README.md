# Third-party notices

The Web application uses fflate to serve its packaged interface from the application cache. See the [fflate MIT license](fflate-MIT.txt).

ArkReader uses [Tauri](https://github.com/tauri-apps/tauri) (MIT/Apache-2.0), [unity-rs-core](https://github.com/seiunx-dev/unity-rs) (MIT), and [rquickjs](https://github.com/DelSkayn/rquickjs) (MIT) with QuickJS (MIT). Dependency versions are recorded in Cargo.lock and package-lock.json. Included dependency notices are in this directory.

The source-backed Vorbis seek index uses Lewton and the FMOD setup-header dictionary distributed with unity-rs-core 0.6.3. The dictionary originates from fsbex 0.3.0, copyright (c) 2023 astral4, under its MIT option; see [FSB Vorbis notice](FSB-Vorbis-MIT.md). This is codec configuration data, not downloaded game media.

The Arknights UnityFS block decoder and historical AES TextAsset envelope handling follow [Ark-Unpacker](https://github.com/isHarryh/Ark-Unpacker)'s compatibility algorithms. Copyright (c) 2022–2026 Harry Huang, BSD-3-Clause. [Full license](Ark-Unpacker.txt). Upstream credits Kengxxiao, MooncellWiki/UnityPy and ashlen.

Historical catalogue decoding uses RustCrypto AES/CBC under MIT or Apache-2.0 ([MIT notice](RustCrypto-MIT.txt), [Apache notice](RustCrypto-APACHE-2.0.txt)) and the MongoDB Rust BSON library under MIT ([notice](BSON-MIT.txt)). Versions are pinned in Cargo.lock.

Desktop and Android packages compile a minimal FFmpeg executable from the same official release source using `tools/build-media.sh`. Each package includes the corresponding license, source URL and build configuration. The component remains packaged for compatibility; current playback uses source-backed Rust readers rather than writing media conversion files. No Python interpreter is included.

The static web package links a minimal LGPL FFmpeg build into its WebAssembly resource engine. It uses the same FFmpeg source as the native packages; the current source-backed playback path does not call the legacy file remuxer. Its corresponding license, source URL and build configuration are included in the web package. `tools/build-media.sh web` and `tools/build-web.mjs` rebuild and relink the component from source.

Spine 3.8 runtime code in `src/vendor/spine38/` retains the [Spine Runtimes License Agreement](Spine-Runtimes.txt), including its editor-license conditions.

Game imagery, models, animation and audio belong to their respective rights holders. The fixed interface (fonts, buttons, dialogs, cursor, loading illustration and interaction sounds) is included in distributions; its source versions and file hashes are recorded in `src-tauri/crates/resource-engine/assets/interface-ui.json`. Chapter artwork, models, animation, music and movies are retrieved on demand. No original project open-source license is granted by this release.
