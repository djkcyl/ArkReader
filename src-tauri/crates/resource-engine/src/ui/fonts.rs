//! Large fonts use the existing version-bound game client resources.
use super::builtin::MANIFEST;
use crate::{
    export::Exporter,
    media::MediaStore,
    progress::{Phase, Progress},
};
use anyhow::{Context, Result};
use std::collections::BTreeSet;

pub(crate) fn ready(store: &MediaStore) -> bool {
    MANIFEST
        .assets
        .iter()
        .filter(|a| a.get("sourceFont").is_some())
        .all(|a| a["name"].as_str().is_some_and(|name| store.contains(name)))
}

pub(crate) async fn prepare(exporter: &Exporter, job: &Progress) -> Result<()> {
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
    // ClientAssets validates cached original files and caches object locations.
    // Fonts are rebound on source/client changes; no separate font download or cache.
    let fonts = exporter.client_fonts(&wanted).await?;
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
