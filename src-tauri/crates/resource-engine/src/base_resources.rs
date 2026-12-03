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
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub(crate) fn supports_bundle_names(manifest: &crate::source::Manifest) -> bool {
    [
        "avg/[uc]common.ab",
        "arts/avg_shader_profile.ab",
        ui::widgets::SETTINGS,
    ]
    .into_iter()
    .chain(ui::application::BUNDLES)
    .all(|name| manifest.entries.contains_key(name))
}
impl Engine {
    pub(crate) async fn table(index: &Index, source: &Source, name: &str) -> Result<Vec<u8>> {
        let routes = index
            .routes
            .iter()
            .filter(|(key, _)| {
                key.strip_prefix("gamedata/excel/")
                    .is_some_and(|key| index::table_name(key, name))
            })
            .map(|(_, route)| route)
            .collect::<Vec<_>>();
        ensure!(
            routes.len() == 1,
            "Official metadata table is not unique: {name}"
        );
        index::read_route(source, routes[0]).await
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
            ui::widgets::SETTINGS.into(),
        ]);
        bundles.extend(ui::application::BUNDLES.iter().map(|s| s.to_string()));
        bundles.insert(
            index
                .routes
                .get(ui::application::LOADING)
                .context("Official loading illustration route missing")?
                .bundle
                .clone(),
        );
        bundles.insert(
            index
                .routes
                .get(ui::cursor::RESOURCE)
                .context("Official cursor route missing")?
                .bundle
                .clone(),
        );
        let sound = ui::audio::plan(index, source).await?;
        bundles.extend(sound.bundles.keys().cloned());
        let deps = planning::dependencies(index, &bundles);
        bundles.extend(deps);
        let ui_key = artifacts::fingerprint(&(
            crate::RESOURCE_REVISION,
            &client.identity,
            &sound.cues,
            &sound.bundles,
            bundles
                .iter()
                .map(|name| {
                    let e = source.manifest.entries.get(name).with_context(|| {
                        format!("资源清单缺少必要资源：{name}。请切换资源来源，或等待新版适配。")
                    })?;
                    Ok((name, e.content_identity()))
                })
                .collect::<Result<Vec<_>>>()?,
            index.routes.get(ui::application::LOADING),
            index.routes.get(ui::cursor::RESOURCE),
        ))?;
        job.phase(Phase::Ui, "读取已缓存的界面…", 0, 6, "字体、按钮与公共画面");
        let saved = self
            .artifacts
            .restore_shared("ui", &ui_key, &job.cancel)
            .await?;
        job.extra("interfaceCacheHit", json!(saved.is_some()));
        let (profile, mut filters, mut blocker, mut files) = if let Some(saved) = saved {
            (
                saved["profile"].clone(),
                saved["filters"].clone(),
                saved["blocker"].clone(),
                serde_json::from_value::<BTreeSet<String>>(saved["files"].clone())?,
            )
        } else {
            job.phase(
                Phase::UiDownload,
                "检查并补齐界面资源…",
                0,
                bundles.len(),
                "播放器界面",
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
            let common_path = source.bundle("avg/[uc]common.ab").await?;
            let cancel = job.cancel.clone();
            let common = Arc::new(
                crate::runtime::blocking(move || Unity::open(&[common_path], cancel)).await??,
            );
            job.phase(Phase::Ui, "准备播放界面…", 0, 6, "字体与播放按钮");
            let mut profile = serde_json::to_value(
                ui::prepare_core(client, self.store.clone(), common.clone()).await?,
            )?;
            job.phase(Phase::Ui, "准备设置与弹窗…", 1, 6, "设置控件");
            profile["widgets"] =
                ui::widgets::prepare(source, client, self.store.clone(), common.clone())
                    .await?
                    .into();
            profile["applicationWidgets"] =
                ui::application::prepare(index, source, self.store.clone())
                    .await?
                    .into();
            profile["catalogLoading"] = ui::application::loading(index, source, self.store.clone())
                .await?
                .into();
            job.phase(Phase::Ui, "准备光标与点击反馈…", 2, 6, "PRTS 光标");
            profile["cursor"] = ui::cursor::prepare(index, source, self.store.clone())
                .await?
                .into();
            job.phase(Phase::Ui, "准备交互音效…", 3, 6, "按钮音效");
            profile["interactionAudio"] =
                ui::audio::prepare(index, source, client, self.store.clone(), common.clone())
                    .await?
                    .into();
            job.phase(Phase::Ui, "准备公共画面效果…", 4, 6, "滤镜与遮罩");
            let filters = serde_json::to_value(
                materials::filters(source, common.clone(), self.store.clone()).await?,
            )?;
            let input = common.clone();
            let store = self.store.clone();
            let resource_version = index.source.version.clone();
            let blocker = crate::runtime::blocking(move || {
                materials::blocker(&input, &store, &resource_version)
            })
            .await??;
            let blocker = serde_json::to_value(blocker)?;
            drop(common);
            let mut value = json!({"profile":profile,"filters":filters,"blocker":blocker});
            let mut files = Vec::new();
            artifacts::media_files(&value, &mut files);
            for name in self
                .store
                .names()
                .into_iter()
                .filter(|n| n.starts_with("native-"))
            {
                files.push(format!("media/{name}"));
                if name.ends_with(".json") {
                    let data: Value = serde_json::from_slice(&self.store.metadata(&name)?)?;
                    artifacts::media_files(&data, &mut files);
                }
            }
            let files = files.into_iter().collect::<BTreeSet<_>>();
            value["files"] = json!(files);
            self.artifacts
                .store_shared("ui", &ui_key, value, &job.cancel)
                .await?;
            (profile, filters, blocker, files)
        };
        // These version labels describe the current bindings, not the cached pixel bytes.
        filters["version"] = index.source.version.clone().into();
        blocker["version"] = index.source.version.clone().into();
        self.store
            .named("native-filter-profile.json", &serde_json::to_vec(&filters)?)?;
        self.store.named(
            "native-blocker-profile.json",
            &serde_json::to_vec(&blocker)?,
        )?;
        job.phase(Phase::Ui, "读取主页音乐…", 5, 6, "主页音乐目录");
        let (display, audio) = tokio::try_join!(
            Self::table(index, source, "display_meta_table"),
            Self::table(index, source, "audio_data")
        )?;
        let music = crate::runtime::blocking(move || music::parse(&display, &audio)).await??;
        job.phase(Phase::BaseDownload, "整理剧情目录…", 0, 0, "章节与干员资料");
        let metadata = Metadata::load(&self.data, index, source).await?;
        let catalog = catalog::build(index, &metadata)?;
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
