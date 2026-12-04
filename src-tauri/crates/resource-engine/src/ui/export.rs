//! Maintainer-only extraction. Normal applications consume builtin.rs instead.
use crate::{
    artifacts,
    client_assets::ClientAssets,
    media::MediaStore,
    model::Index,
    planning,
    progress::{Phase, Progress},
    source::Source,
    unity::Unity,
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

pub async fn prepare(
    index: &Arc<Index>,
    source: &Source,
    client: &ClientAssets,
    store: Arc<MediaStore>,
    job: &Arc<Progress>,
) -> Result<(Value, BTreeSet<String>, BTreeSet<String>)> {
    let mut bundles = BTreeSet::from([
        "avg/[uc]common.ab".to_owned(),
        super::widgets::SETTINGS.into(),
    ]);
    bundles.extend(super::application::BUNDLES.iter().map(|s| s.to_string()));
    for key in [super::application::LOADING, super::cursor::RESOURCE] {
        bundles.insert(
            index
                .routes
                .get(key)
                .context("Interface route missing")?
                .bundle
                .clone(),
        );
    }
    bundles.extend(super::audio::plan(index, source).await?.bundles.into_keys());
    bundles.extend(planning::dependencies(index, &bundles));
    source
        .prefetch(&bundles.iter().cloned().collect::<Vec<_>>(), 4)
        .await?;
    let path = source.bundle("avg/[uc]common.ab").await?;
    let cancel = job.cancel.clone();
    let common = Arc::new(crate::runtime::blocking(move || Unity::open(&[path], cancel)).await??);
    job.phase(Phase::Ui, "导出原版共用界面…", 0, 1, "维护工具");
    let mut profile =
        serde_json::to_value(super::prepare_core(client, store.clone(), common.clone()).await?)?;
    profile["widgets"] = super::widgets::prepare(source, client, store.clone(), common.clone())
        .await?
        .into();
    profile["applicationWidgets"] = super::application::prepare(index, source, store.clone())
        .await?
        .into();
    profile["catalogLoading"] = super::application::loading(index, source, store.clone())
        .await?
        .into();
    profile["cursor"] = super::cursor::prepare(index, source, store.clone())
        .await?
        .into();
    profile["interactionAudio"] =
        super::audio::prepare(index, source, client, store.clone(), common)
            .await?
            .into();
    let mut files = Vec::new();
    artifacts::media_files(&profile, &mut files);
    for name in store
        .names()
        .into_iter()
        .filter(|n| n.starts_with("native-"))
    {
        files.push(format!("media/{name}"));
        if name.ends_with(".json") {
            artifacts::media_files(
                &serde_json::from_slice::<Value>(&store.metadata(&name)?)?,
                &mut files,
            );
        }
    }
    Ok((profile, files.into_iter().collect(), bundles))
}
