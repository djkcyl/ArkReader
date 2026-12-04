use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
fn files(root: &Path, items: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).expect("Decoder source directory") {
        let entry = entry.expect("Decoder source file");
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            files(&path, items);
        } else {
            items.push(path);
        }
    }
}
fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("../../..")
        .canonicalize()
        .unwrap();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("emscripten") {
        let media = root.join("src-tauri/resources/web-media");
        println!("cargo:rerun-if-changed={}", media.display());
        println!("cargo:rustc-link-search=native={}", media.display());
        for name in [
            "arkreader_media",
            "avformat",
            "avcodec",
            "swresample",
            "avutil",
        ] {
            println!("cargo:rustc-link-lib=static={name}");
        }
    }
    for path in [
        "src/core",
        "tools/desktop-parser.ts",
        "tools/resource_refs.ts",
        "tools/build-native-parser.mjs",
        "tools/web-library.js",
        "package-lock.json",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("script-parser.js");
    let status = Command::new("node")
        .current_dir(&root)
        .arg(root.join("tools/build-native-parser.mjs"))
        .arg(&output)
        .status()
        .expect("Node.js is required to bundle the shared story parser when building ArkReader");
    assert!(status.success(), "Shared story parser bundling failed");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .canonicalize()
        .unwrap();
    let interface: serde_json::Value = serde_json::from_slice(
        &fs::read(manifest.join("assets/interface-ui.json")).expect("Packaged interface manifest"),
    )
    .expect("Valid packaged interface metadata");
    let interface_bytes = fs::read(manifest.join("assets/interface-ui.bin"))
        .expect("Package the common interface with tools/package-interface.mjs");
    assert_eq!(
        interface["format"], 1,
        "Unsupported interface package format"
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(interface_bytes)),
        interface["sha256"].as_str().expect("Interface checksum"),
        "Packaged interface checksum mismatch"
    );
    let mut inputs = Vec::new();
    for directory in ["src", "assets"] {
        let path = manifest.join(directory);
        println!("cargo:rerun-if-changed={}", path.display());
        files(&path, &mut inputs);
    }
    inputs.push(root.join("src-tauri/Cargo.lock"));
    inputs.push(manifest.join("Cargo.toml"));
    inputs.sort();
    let mut digest = Sha256::new();
    let mut resources = Sha256::new();
    for path in inputs {
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = fs::read(&path).unwrap();
        digest.update(relative.as_bytes());
        digest.update(&bytes);
        // Lifecycle, storage and progress changes do not change decoded assets.
        // New decoder source files are included unless explicitly administrative.
        let administrative = path.strip_prefix(&manifest).ok().is_some_and(|p| {
            matches!(
                p.to_string_lossy().replace('\\', "/").as_str(),
                "src/api.rs"
                    | "src/engine.rs"
                    | "src/artifacts.rs"
                    | "src/cache.rs"
                    | "src/jobs.rs"
                    | "src/progress.rs"
                    | "src/story_cache.rs"
                    | "src/storage.rs"
                    | "src/search.rs"
                    | "src/search/index.rs"
                    | "src/session.rs"
                    | "src/runtime.rs"
                    | "src/native_catalog/resources.rs"
                    | "src/updates.rs"
                    | "src/archives.rs"
                    | "src/archives/catalog.rs"
                    | "src/archives/metadata.rs"
                    | "src/archives/inventory.rs"
                    | "assets/historical-catalogue.json.gz"
                    | "assets/historical-bindings.json.gz"
                    | "assets/historical-resources.md"
                    | "assets/compatibility_baseline.json"
                    | "assets/interface-ui.json"
                    | "assets/interface-ui.bin"
                    | "src/ui/builtin.rs"
                    | "src/ui/export.rs"
            )
        });
        if !administrative {
            resources.update(relative.as_bytes());
            if path.ends_with("Cargo.lock") {
                // App release numbers are not decoder ABI changes.
                let lock = String::from_utf8(bytes).unwrap();
                let dependencies = lock
                    .split("[[package]]")
                    .filter(|section| {
                        !section.lines().any(|line| {
                            matches!(
                                line.trim(),
                                "name = \"arkreader-desktop\""
                                    | "name = \"arkreader-resource-engine\""
                            )
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("[[package]]");
                resources.update(dependencies.as_bytes());
            } else if path.ends_with("Cargo.toml") {
                let manifest = String::from_utf8(bytes).unwrap();
                let mut package = false;
                for line in manifest.lines() {
                    if line.starts_with('[') {
                        package = line == "[package]";
                    }
                    if !package {
                        resources.update(line.as_bytes());
                        resources.update(b"\n");
                    }
                }
            } else {
                resources.update(&bytes);
            }
        }
    }
    let parser = fs::read(output).unwrap();
    digest.update(&parser);
    resources.update(&parser);
    println!(
        "cargo:rerun-if-changed={}",
        root.join("src-tauri/Cargo.lock").display()
    );
    println!(
        "cargo:rustc-env=ARKREADER_DECODER_REVISION={:x}",
        digest.finalize()
    );
    println!(
        "cargo:rustc-env=ARKREADER_RESOURCE_REVISION={:x}",
        resources.finalize()
    );
}
