//! Large fonts use the existing version-bound game client resources.
use super::builtin::MANIFEST;
use crate::{
    artifacts,
    cache::{write_atomic, write_json},
    export::Exporter,
    media::MediaStore,
    progress::{Phase, Progress},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Serialize, Deserialize)]
struct FontReceipt {
    key: String,
    sha256: String,
}

pub(crate) fn ready(store: &MediaStore) -> bool {
    MANIFEST
        .assets
        .iter()
        .filter(|a| a.get("sourceFont").is_some())
        .all(|a| a["name"].as_str().is_some_and(|name| store.contains(name)))
}

fn read_cached_font(root: &Path, key: &str) -> Option<Vec<u8>> {
    let receipt: FontReceipt =
        serde_json::from_slice(&fs::read(root.join(format!("{key}.json"))).ok()?).ok()?;
    if receipt.key != key {
        return None;
    }
    let bytes = fs::read(root.join(format!("{key}.bin"))).ok()?;
    (format!("{:x}", Sha256::digest(&bytes)) == receipt.sha256).then_some(bytes)
}

fn write_cached_font(root: &Path, key: &str, bytes: &[u8]) -> Result<()> {
    let sha256 = format!("{:x}", Sha256::digest(bytes));
    write_atomic(&root.join(format!("{key}.bin")), bytes)?;
    write_json(
        &root.join(format!("{key}.json")),
        &FontReceipt {
            key: key.to_owned(),
            sha256,
        },
    )
}

fn prune_stale_fonts(root: &Path, keep: &BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let stem = name
            .strip_suffix(".bin")
            .or_else(|| name.strip_suffix(".json"));
        if stem.is_some_and(|s| !keep.contains(s)) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub(crate) async fn prepare(data: &Path, exporter: &Exporter, job: &Progress) -> Result<()> {
    let assets = MANIFEST
        .assets
        .iter()
        .filter(|a| a.get("sourceFont").is_some())
        .collect::<Vec<_>>();
    let wanted = assets
        .iter()
        .map(|a| {
            a["sourceFont"]
                .as_str()
                .context("字体资源名称缺失")
                .map(str::to_owned)
        })
        .collect::<Result<BTreeSet<_>>>()?;
    job.phase(
        Phase::UiDownload,
        "读取游戏界面字体…",
        0,
        wanted.len(),
        "正文与原版目录字体",
    );
    let cache_dir = data.join("font-cache");
    let manifest_sha = exporter.client.identity.manifest_sha256.clone();
    let keys = wanted
        .iter()
        .map(|family| {
            Ok((
                family.clone(),
                artifacts::fingerprint(&(&manifest_sha, family))?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut fonts = BTreeMap::new();
    let mut missing = BTreeSet::new();
    for (family, key) in &keys {
        crate::error::checkpoint(&job.cancel)?;
        let dir = cache_dir.clone();
        let k = key.clone();
        if let Some(bytes) = crate::runtime::blocking(move || read_cached_font(&dir, &k)).await? {
            fonts.insert(family.clone(), bytes);
        } else {
            missing.insert(family.clone());
        }
    }
    if !missing.is_empty() {
        let extracted = exporter.client_fonts(&missing).await?;
        let keep = keys.values().cloned().collect::<BTreeSet<_>>();
        let dir = cache_dir.clone();
        let to_save = extracted
            .iter()
            .filter_map(|(family, bytes)| Some((keys.get(family)?.clone(), bytes.clone())))
            .collect::<Vec<_>>();
        let _ = crate::runtime::blocking(move || {
            for (key, bytes) in &to_save {
                let _ = write_cached_font(&dir, key, bytes);
            }
            prune_stale_fonts(&dir, &keep);
        })
        .await;
        fonts.extend(extracted);
    }
    for (n, asset) in assets.into_iter().enumerate() {
        crate::error::checkpoint(&job.cancel)?;
        let family = asset["sourceFont"].as_str().unwrap();
        let bytes = fonts.get(family).context("游戏字体尚未准备完成")?;
        exporter
            .store
            .named(asset["name"].as_str().context("字体逻辑名称缺失")?, bytes)?;
        job.phase(
            Phase::UiDownload,
            "读取游戏界面字体…",
            n + 1,
            wanted.len(),
            family,
        );
    }
    Ok(())
}
