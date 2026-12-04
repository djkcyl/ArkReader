use crate::{
    artifacts,
    artwork::{self, Art},
    catalog::{self, Metadata},
    client_assets::ClientAssets,
    engine::{Base, Engine},
    export::Exporter,
    index, materials,
    media::ImageFile,
    model::Index,
    music, planning,
    progress::{Phase, Progress},
    source::Source,
    ui,
    unity::Unity,
};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub(crate) fn supports_bundle_names(manifest: &crate::source::Manifest) -> bool {
    ["avg/[uc]common.ab", "arts/avg_shader_profile.ab"]
        .into_iter()
        .all(|name| manifest.entries.contains_key(name))
}
impl Engine {
    pub(crate) async fn table(index: &Index, source: &Source, name: &str) -> Result<Vec<u8>> {
        index::read_route(source, index.table_route(name)?).await
    }

    pub(crate) async fn prepare_base(
        &self,
        index: &Arc<Index>,
        source: &Source,
        client: &ClientAssets,
        job: &Arc<Progress>,
    ) -> Result<Base> {
        let mut bundles = BTreeSet::from([
            "avg/[uc]common.ab".to_owned(),
            "arts/avg_shader_profile.ab".into(),
        ]);
        #[cfg(not(feature = "interface-export"))]
        let mut files = ui::builtin::files();
        #[cfg(not(feature = "interface-export"))]
        let profile = ui::builtin::MANIFEST.profile.clone();
        #[cfg(feature = "interface-export")]
        let (profile, mut files, exported_bundles) =
            ui::export::prepare(index, source, client, self.store.clone(), job).await?;
        #[cfg(feature = "interface-export")]
        {
            bundles.extend(exported_bundles);
        }
        job.phase(Phase::Ui, "读取内置界面与剧情效果…", 4, 6, "滤镜与遮罩");
        let common_path = source.bundle("avg/[uc]common.ab").await?;
        let cancel = job.cancel.clone();
        let common =
            Arc::new(crate::runtime::blocking(move || Unity::open(&[common_path], cancel)).await??);
        let filters = serde_json::to_value(
            materials::filters(source, common.clone(), self.store.clone()).await?,
        )?;
        let store = self.store.clone();
        let resource_version = index.source.version.clone();
        let blocker = serde_json::to_value(
            crate::runtime::blocking(move || {
                materials::blocker(&common, &store, &resource_version)
            })
            .await??,
        )?;
        for (name, value) in [
            ("native-filter-profile.json", &filters),
            ("native-blocker-profile.json", &blocker),
        ] {
            self.store.named(name, &serde_json::to_vec(value)?)?;
            files.insert(format!("media/{name}"));
            let mut references = Vec::new();
            artifacts::media_files(value, &mut references);
            files.extend(references);
        }
        job.phase(Phase::Ui, "读取主页音乐…", 5, 6, "主页音乐目录");
        let (display, audio) = tokio::try_join!(
            Self::table(index, source, "display_meta_table"),
            Self::table(index, source, "audio_data")
        )?;
        let music = crate::runtime::blocking(move || music::parse(&display, &audio)).await??;
        job.phase(Phase::BaseDownload, "整理剧情目录…", 0, 0, "章节与干员资料");
        let path = self.data.join("catalog-metadata.json");
        let metadata_key = Metadata::cache_key(index)?;
        let (metadata, catalog) =
            if let Some(saved) = crate::cache::read_metadata(&path, &metadata_key) {
                saved
            } else {
                let metadata = Metadata::load(&self.data, index, source).await?;
                let catalog = catalog::build(index, &metadata)?;
                // This optional acceleration never prevents opening a valid library.
                let _ = crate::cache::write_metadata(&path, &metadata_key, &(&metadata, &catalog));
                (metadata, catalog)
            };
        let mut artwork: BTreeMap<String, Vec<(String, Art)>> = BTreeMap::new();
        let mut cover_sources = BTreeMap::new();
        for group in &catalog.groups {
            if let Some(binding) = artwork::binding(index, group)? {
                if matches!(binding, Art::ActivityEntry(_)) {
                    cover_sources.insert(group.id.clone(), "activity-entry".into());
                }
                artwork
                    .entry(binding.bundle().into())
                    .or_default()
                    .push((group.id.clone(), binding));
            }
        }
        bundles.extend(artwork.keys().cloned());
        let common_pattern = regex::Regex::new(r"^avg/imgs/asp_cgcommon_\d+\.ab$")?;
        bundles.extend(
            index
                .source
                .entries
                .keys()
                .filter(|name| common_pattern.is_match(name))
                .cloned(),
        );
        let deps = planning::dependencies(index, &bundles);
        bundles.extend(deps);
        job.phase(
            Phase::BaseDownload,
            "检查目录封面与公共贴图…",
            0,
            bundles.len(),
            "目录与公共资源",
        );
        job.plan(bundles.iter().map(|name| {
            (
                source.transfer_key(name),
                name.clone(),
                source.manifest.entries[name].total_size,
            )
        }));
        source
            .prefetch(&bundles.iter().cloned().collect::<Vec<_>>(), 4)
            .await?;
        let cover_limit = artwork.len().max(1) * 2;
        let total = artwork.values().map(Vec::len).sum();
        let mut done = 0;
        let mut covers = BTreeMap::new();
        let exporter = Exporter {
            source: source.clone(),
            index: index.clone(),
            client: client.clone(),
            store: self.store.clone(),
        };
        for (bundle, groups) in artwork {
            job.phase(Phase::Catalog, "准备目录封面…", done, total, &bundle);
            let count = groups.len();
            let deps = planning::dependencies(index, &BTreeSet::from([bundle.clone()]));
            let key = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                &groups,
                std::iter::once(&bundle)
                    .chain(deps.iter())
                    .map(|name| {
                        let e = &source.manifest.entries[name];
                        (name, e.content_identity())
                    })
                    .collect::<Vec<_>>(),
            ))?;
            let rendered = if let Some(value) = self
                .artifacts
                .restore_shared("covers", &key, &job.cancel)
                .await?
            {
                serde_json::from_value::<BTreeMap<String, ImageFile>>(value)?
            } else {
                let env = exporter.open(&bundle).await?;
                let store = self.store.clone();
                let cancel = job.cancel.clone();
                let rendered = crate::runtime::blocking(move || {
                    let mut result = BTreeMap::new();
                    for (id, binding) in groups {
                        crate::error::checkpoint(&cancel)?;
                        result.insert(id, artwork::export(&env, &store, &binding)?);
                    }
                    Ok::<_, anyhow::Error>(result)
                })
                .await??;
                let value = serde_json::to_value(&rendered)?;
                self.artifacts
                    .store_shared("covers", &key, value, &job.cancel)
                    .await?;
                rendered
            };
            covers.extend(rendered);
            done += count;
        }
        let artifacts = self.artifacts.clone();
        crate::runtime::blocking(move || artifacts.prune("covers", cover_limit)).await??;
        job.phase(Phase::BaseVerify, "检查基础资源…", 1, 1, "界面与目录");
        let mut cover_files = Vec::new();
        artifacts::media_files(&serde_json::to_value(&covers)?, &mut cover_files);
        files.extend(cover_files);
        Ok(Base {
            catalog,
            metadata,
            music,
            profile,
            filters,
            blocker,
            covers,
            cover_sources,
            bundles,
            files,
        })
    }
}
