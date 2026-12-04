//! The application's fixed interface, exported from verified publisher assets.
//! Scene-specific media and effect/material profiles still use the live source.
use crate::media::MediaStore;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    sync::{LazyLock, OnceLock},
};

#[derive(Deserialize)]
pub struct Interface {
    pub sha256: String,
    pub profile: Value,
    pub assets: Vec<Value>,
}
pub static MANIFEST: LazyLock<Interface> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/interface-ui.json"))
        .expect("Valid packaged interface manifest")
});

#[cfg(target_os = "emscripten")]
static ARCHIVE: OnceLock<Vec<u8>> = OnceLock::new();

#[cfg(target_os = "emscripten")]
pub fn read(name: &str) -> Result<Option<Vec<u8>>> {
    if !contains(name) {
        return Ok(None);
    }
    let bytes = ARCHIVE
        .get()
        .context("Packaged interface not initialized")?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut file = archive.by_name(name)?;
    let mut output = Vec::with_capacity(file.size() as usize);
    file.read_to_end(&mut output)?;
    Ok(Some(output))
}

pub fn archive_bytes() -> usize {
    #[cfg(target_os = "emscripten")]
    {
        ARCHIVE.get().map_or(0, Vec::len)
    }
    #[cfg(not(target_os = "emscripten"))]
    {
        0
    }
}

pub fn files() -> BTreeSet<String> {
    MANIFEST
        .assets
        .iter()
        .filter_map(|a| a["name"].as_str())
        .map(|name| format!("media/{name}"))
        .collect()
}
pub fn contains(name: &str) -> bool {
    static NAMES: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
        MANIFEST
            .assets
            .iter()
            .filter(|a| a.get("sourceFont").is_none())
            .filter_map(|a| a["name"].as_str().map(str::to_owned))
            .collect()
    });
    NAMES.contains(name)
}
pub fn catalog_layout(store: &MediaStore) -> Result<Value> {
    static LAYOUT: OnceLock<Value> = OnceLock::new();
    if let Some(layout) = LAYOUT.get() {
        return Ok(layout.clone());
    }
    let layout: Value = serde_json::from_slice(&store.metadata("native-catalog-layout.json")?)?;
    let _ = LAYOUT.set(layout.clone());
    Ok(layout)
}

pub fn font(name: &str) -> Option<&'static str> {
    match name {
        "NotoSansHans-Medium" => Some("native-dialog.ttf"),
        "Novecentowide-Medium" => Some("native-reader-auto.ttf"),
        "方正特雅宋_GBK" if !cfg!(feature = "interface-export") => {
            Some("catalog-title-font.otf")
        }
        _ => None,
    }
}

pub fn install(store: &MediaStore) -> Result<()> {
    #[cfg(not(target_os = "emscripten"))]
    let bytes = include_bytes!("../../assets/interface-ui.bin").as_slice();
    #[cfg(target_os = "emscripten")]
    let owned = std::fs::read("/builtin/interface-ui.bin")?;
    #[cfg(target_os = "emscripten")]
    let bytes = owned.as_slice();
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == MANIFEST.sha256,
        "内置界面资源校验失败，请重新下载 ArkReader。"
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        archive.len()
            == MANIFEST
                .assets
                .iter()
                .filter(|a| a.get("sourceFont").is_none())
                .count(),
        "Incomplete packaged interface"
    );
    for item in &MANIFEST.assets {
        if item.get("sourceFont").is_some() {
            continue;
        }
        let name = item["name"]
            .as_str()
            .context("Missing interface filename")?;
        let size = item["size"].as_u64().context("Missing interface size")?;
        let file = archive.by_name(name)?;
        ensure!(
            file.size() == size && size <= 32 * 1024 * 1024,
            "Invalid interface size"
        );
        #[cfg(not(target_os = "emscripten"))]
        {
            let mut file = file;
            let mut content = Vec::with_capacity(size as usize);
            file.read_to_end(&mut content)?;
            store.named(name, &content)?;
        }
    }
    store.pin(&files());
    #[cfg(target_os = "emscripten")]
    {
        drop(archive);
        let _ = ARCHIVE.set(owned);
        std::fs::remove_file("/builtin/interface-ui.bin")?;
    }
    Ok(())
}
