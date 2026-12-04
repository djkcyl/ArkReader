use super::{gallery, presentation, Catalog};
use crate::{
    artifacts,
    engine::{Engine, Version},
    export::Exporter,
    media, planning,
    progress::{Kind, Phase, Progress},
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

struct Plan {
    images: BTreeSet<String>,
    videos: BTreeSet<String>,
    pictures: BTreeMap<String, gallery::Picture>,
}
#[derive(Deserialize)]
pub struct Request {
    pub gallery: Option<String>,
    pub picture: Option<String>,
    pub pictures: Option<BTreeSet<String>>,
    #[serde(default)]
    pub preview: bool,
    pub preview_size: Option<u32>,
    pub view: Option<View>,
    pub video: Option<String>,
    #[serde(default)]
    pub background: bool,
}
#[derive(Deserialize)]
pub struct View {
    pub screen: Screen,
    pub line: String,
    pub set: Option<String>,
    pub group: Option<String>,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Screen {
    Lines,
    Overall,
    Detail,
    Collaborations,
    Gallery,
    Inspect,
    Stories,
}
impl Plan {
    fn scope(&mut self, catalog: &Catalog, view: &View) -> Result<()> {
        let selected_set = view
            .set
            .as_ref()
            .and_then(|id| catalog.sets.get(id))
            .or_else(|| {
                catalog
                    .sets
                    .values()
                    .find(|set| view.group.as_ref() == Some(&set.group))
            });
        let owner = selected_set.and_then(|set| {
            catalog.lines.iter().find(|line| {
                line.locations
                    .iter()
                    .any(|n| n.set.as_ref() == Some(&set.id))
            })
        });
        let line = catalog
            .lines
            .iter()
            .find(|line| line.id == view.line)
            .context("Unknown storyline")?;
        let line = if view.screen == Screen::Lines {
            line
        } else {
            owner.unwrap_or(line)
        };
        let mut images = BTreeSet::new();
        for line in &catalog.lines {
            images.insert(line.icon.clone());
            images.extend(line.abbr.iter().cloned());
            images.extend(
                line.locations
                    .iter()
                    .filter_map(|n| n.split_icon.as_ref())
                    .map(|name| format!("arts/ui/mixstory/splits/{}", name.to_lowercase())),
            );
        }
        if view.screen == Screen::Lines {
            images.insert(line.background.clone());
        }
        for (id, set) in &catalog.sets {
            let on_line = line.locations.iter().any(|n| n.set.as_ref() == Some(id));
            let selected = selected_set.is_some_and(|selected| selected.id == *id);
            if view.screen == Screen::Overall || on_line || selected {
                images.insert(set.title.clone());
            }
            if view.screen == Screen::Overall
                || (view.screen == Screen::Lines && on_line)
                || selected
            {
                images.insert(set.kv.clone());
                images.extend(set.deco.iter().chain(&set.background).cloned());
                if view.screen == Screen::Lines {
                    images.extend(set.scene.iter().cloned());
                }
            }
        }
        for (id, review) in &catalog.reviews {
            if (view.screen == Screen::Stories && view.group.as_ref() == Some(id))
                || (view.screen == Screen::Collaborations
                    && catalog.collaborations.iter().any(|c| c.groups.contains(id)))
            {
                images.extend(review.image.iter().cloned());
                if view.screen == Screen::Stories {
                    images.extend(review.stories.values().filter_map(|s| s.image.clone()));
                }
            }
        }
        self.images.retain(|key| images.contains(key));
        // Static posters are sufficient for entry; movies prepare after painting.
        self.videos.clear();
        Ok(())
    }
    fn new(catalog: &Catalog, index: &crate::model::Index, historical: bool) -> Self {
        let mut images = BTreeSet::new();
        let mut videos = BTreeSet::new();
        let mut background = |key: &str, movie: bool| {
            images.insert(key.to_owned());
            if movie {
                videos.insert(format!(
                    "video/mixstory/{}",
                    key.rsplit('/').next().unwrap()
                ));
            }
        };
        for line in &catalog.lines {
            background(&line.background, line.video);
        }
        for set in catalog.sets.values() {
            if let Some(scene) = &set.scene {
                background(scene, set.video);
            }
        }
        for review in catalog.reviews.values() {
            images.extend(
                review
                    .image
                    .iter()
                    .chain(review.stories.values().filter_map(|s| s.image.as_ref()))
                    .filter(|key| historical || index.routes.contains_key(*key))
                    .cloned(),
            );
        }
        for line in &catalog.lines {
            images.insert(line.icon.clone());
            images.extend(line.abbr.iter().cloned());
            images.extend(
                line.locations
                    .iter()
                    .filter(|n| n.kind == 3)
                    .filter_map(|n| {
                        n.split_icon
                            .as_ref()
                            .map(|name| format!("arts/ui/mixstory/splits/{}", name.to_lowercase()))
                    }),
            );
        }
        for set in catalog.sets.values() {
            images.extend([set.kv.clone(), set.title.clone()]);
            images.extend(set.deco.iter().chain(&set.background).cloned());
        }
        let pictures = catalog
            .galleries
            .iter()
            .filter(|(set, _)| catalog.sets.contains_key(*set))
            .flat_map(|(_, rows)| rows.iter().flat_map(|d| d.pictures.iter()))
            .map(|p| (p.id.clone(), p.clone()))
            .collect();
        Self {
            images,
            videos,
            pictures,
        }
    }
}

impl Engine {
    pub async fn start_native_catalog(self: &Arc<Self>, request: Request) -> Result<Arc<Progress>> {
        let version = self.current().await?;
        let job = self.jobs.create(
            if request.background {
                Kind::CatalogWarmup
            } else {
                Kind::Catalog
            },
            false,
        )?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            engine
                .prepare_native_catalog(version, request, progress)
                .await
        });
        Ok(job)
    }

    async fn prepare_native_catalog(
        &self,
        version: Arc<Version>,
        request: Request,
        job: Arc<Progress>,
    ) -> Result<Value> {
        let preview_size = request
            .preview
            .then_some(request.preview_size.unwrap_or(960));
        ensure!(
            preview_size.is_none_or(|size| (256..=960).contains(&size)),
            "Invalid gallery preview size"
        );
        let catalog = self.native_catalog(&version).await?;
        let mut plan = Plan::new(&catalog, &version.index, version.archives.is_some());
        let all_image_bundles = plan
            .images
            .iter()
            .filter_map(|key| version.index.routes.get(key))
            .map(|route| &route.bundle)
            .collect::<BTreeSet<_>>()
            .len();
        let all_picture_groups = plan
            .pictures
            .values()
            .map(|picture| {
                picture
                    .parts
                    .iter()
                    .filter_map(|part| version.index.routes.get(&part.key))
                    .map(|route| &route.bundle)
                    .collect::<BTreeSet<_>>()
            })
            .collect::<BTreeSet<_>>()
            .len();
        let keep = 2
            * (2 + all_image_bundles
                + plan.videos.len()
                + all_picture_groups
                + catalog
                    .reviews
                    .values()
                    .filter(|r| r.custom.is_some())
                    .count());
        let layout = request.gallery.is_none() && request.video.is_none();
        if let Some(view) = &request.view {
            plan.scope(&catalog, view)?;
        }
        if let Some(video) = &request.video {
            ensure!(plan.videos.contains(video), "Unknown catalog movie");
            plan.videos.retain(|key| key == video);
            plan.images.clear();
            plan.pictures.clear();
        }
        if let Some(set) = &request.gallery {
            let rows = catalog
                .galleries
                .get(set)
                .context("Unknown chapter gallery")?;
            let selected: BTreeSet<_> = rows
                .iter()
                .flat_map(|d| {
                    d.pictures.iter().take(
                        if request.picture.is_some() || request.pictures.is_some() {
                            usize::MAX
                        } else {
                            1
                        },
                    )
                })
                .filter(|p| request.picture.as_ref().is_none_or(|id| id == &p.id))
                .filter(|p| {
                    request
                        .pictures
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&p.id))
                })
                .map(|p| p.id.as_str())
                .collect();
            ensure!(
                !selected.is_empty(),
                "Gallery picture is not in this chapter"
            );
            ensure!(
                request
                    .pictures
                    .as_ref()
                    .is_none_or(|ids| ids.len() == selected.len()),
                "Gallery pictures are not in this chapter"
            );
            plan.pictures.retain(|id, _| selected.contains(id.as_str()));
            plan.images.clear();
            plan.videos.clear();
        } else {
            ensure!(request.picture.is_none(), "Gallery chapter is required");
            ensure!(
                request.pictures.is_none() && !request.preview,
                "Gallery chapter is required"
            );
            plan.pictures.clear();
        }
        let mut custom = BTreeMap::new();
        let mut missing_custom = BTreeSet::new();
        let mut summaries = BTreeMap::new();
        let mut archived_summaries = BTreeMap::new();
        if layout {
            for (group, review) in &catalog.reviews {
                if request.view.as_ref().is_some_and(|view| {
                    view.screen != Screen::Stories || view.group.as_ref() != Some(group)
                }) {
                    continue;
                }
                if let Some(key) = &review.custom {
                    if let Some(route) = version.index.routes.get(key) {
                        custom.insert(key.clone(), route.clone());
                    } else {
                        missing_custom.insert(key.clone());
                    }
                }
                for (id, row) in &review.stories {
                    if let Some(route) = row
                        .summary
                        .as_ref()
                        .and_then(|s| version.index.summaries.get(s))
                    {
                        summaries.insert(id.clone(), route.clone());
                    } else if let (Some(summary), Some(archives)) =
                        (&row.summary, &version.archives)
                    {
                        if let Some(binding) = archives.cached(&crate::archives::Lookup::Asset(
                            format!("gamedata/story/[uc]info/{summary}"),
                        ))? {
                            archived_summaries.insert(id.clone(), binding);
                        }
                    }
                }
            }
        }
        let missing_keys = plan
            .images
            .iter()
            .chain(&plan.videos)
            .chain(&missing_custom)
            .chain(
                plan.pictures
                    .values()
                    .flat_map(|p| p.parts.iter().map(|p| &p.key)),
            )
            .filter(|key| !version.index.routes.contains_key(*key))
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut recovered = BTreeMap::new();
        if let Some(archives) = &version.archives {
            let queries = missing_keys
                .iter()
                .map(|key| {
                    let query = if key.starts_with("arts/ui/storyreview/") {
                        crate::archives::Lookup::Suffix {
                            prefix: "arts/ui/storyreview/".into(),
                            suffix: format!("/{}", key.rsplit('/').next().unwrap()),
                        }
                    } else {
                        crate::archives::Lookup::Asset(key.clone())
                    };
                    (key.clone(), query)
                })
                .collect::<BTreeMap<_, _>>();
            if !queries.is_empty() {
                let found = archives
                    .find_many(
                        &queries.values().cloned().collect(),
                        &job.cancel,
                        |done, total, label| {
                            job.phase(Phase::History, "补齐历史目录画面…", done, total, label)
                        },
                    )
                    .await?;
                for (key, query) in queries {
                    if let Some(binding) = found.get(&query) {
                        recovered.insert(key, binding.clone());
                    }
                }
            }
        }
        for key in plan.images.iter().chain(&plan.videos) {
            ensure!(
                version.index.routes.contains_key(key) || recovered.contains_key(key),
                "原版目录资源不存在：{key}"
            );
        }
        for key in missing_custom {
            let binding = recovered
                .get(&key)
                .with_context(|| format!("故事集卡片缺少可用资源：{key}"))?;
            custom.insert(key, binding.route.clone());
        }
        let source = version.source.with_progress(job.clone());
        let exporter = Exporter {
            source: source.clone(),
            index: version.index.clone(),
            client: version.client.with_progress(job.clone()),
            store: self.store.clone(),
        };
        let image_bundles: BTreeSet<_> = plan
            .images
            .iter()
            .filter_map(|key| version.index.routes.get(key).map(|r| r.bundle.clone()))
            .collect();
        let mut bundles = image_bundles.clone();
        bundles.extend(
            plan.videos
                .iter()
                .filter_map(|key| version.index.routes.get(key).map(|r| r.bundle.clone())),
        );
        // Decode one dependency group at a time, never open the entire CG library in memory.
        let mut picture_groups: BTreeMap<Vec<String>, Vec<gallery::Picture>> = BTreeMap::new();
        let mut recovered_pictures = Vec::new();
        for picture in plan.pictures.values() {
            if picture
                .parts
                .iter()
                .any(|p| !version.index.routes.contains_key(&p.key))
            {
                ensure!(
                    picture
                        .parts
                        .iter()
                        .all(|p| version.index.routes.contains_key(&p.key)
                            || recovered.contains_key(&p.key)),
                    "回想图片缺少可用的历史资源：{}",
                    picture.id
                );
                recovered_pictures.push(picture.clone());
                continue;
            }
            let mut own = BTreeSet::new();
            for part in &picture.parts {
                own.insert(gallery::route(&version.index, part)?.bundle.clone());
            }
            own.extend(planning::dependencies(&version.index, &own));
            bundles.extend(own.iter().cloned());
            picture_groups
                .entry(own.into_iter().collect())
                .or_default()
                .push(picture.clone());
        }
        if layout {
            #[cfg(feature = "interface-export")]
            bundles.extend(presentation::BUNDLES.iter().map(|n| (*n).to_owned()));
            bundles.extend(
                custom
                    .iter()
                    .filter(|(key, _)| !recovered.contains_key(*key))
                    .map(|(_, route)| route)
                    .chain(summaries.values())
                    .map(|r| r.bundle.clone()),
            );
        }
        let all: BTreeSet<_> = bundles
            .iter()
            .cloned()
            .chain(planning::dependencies(&version.index, &bundles))
            .collect();
        job.phase(
            Phase::Download,
            if layout {
                "预载原版模式资源…"
            } else {
                "准备本章回想…"
            },
            0,
            all.len(),
            if layout {
                "目录、详情与动态背景"
            } else {
                "回想图片"
            },
        );
        job.plan(all.iter().map(|name| {
            (
                source.transfer_key(name),
                name.clone(),
                source.manifest.entries[name].total_size,
            )
        }));
        let names = all.into_iter().collect::<Vec<_>>();
        let paths = source.prefetch(&names, 4).await?;
        let downloaded: BTreeMap<_, _> = names.into_iter().zip(paths).collect();
        let total = usize::from(layout)
            + custom.len()
            + usize::from(!summaries.is_empty())
            + image_bundles.len()
            + plan.videos.len()
            + plan.pictures.len()
            + archived_summaries.len()
            + plan
                .images
                .iter()
                .filter(|key| recovered.contains_key(*key))
                .count();
        let mut done = 0;
        let mut result =
            json!({"images":{},"videos":{},"pictures":{},"summaries":{},"layout":null});
        if layout {
            job.phase(
                Phase::Convert,
                "准备原版目录界面…",
                done,
                total,
                "曲谱与章节详情",
            );
            #[cfg(not(feature = "interface-export"))]
            {
                result["layout"] = crate::ui::builtin::catalog_layout(&self.store)?;
            }
            #[cfg(feature = "interface-export")]
            {
                let mut own = presentation::BUNDLES
                    .iter()
                    .map(|n| (*n).to_owned())
                    .collect::<BTreeSet<_>>();
                own.extend(planning::dependencies(&version.index, &own));
                let signature = artifacts::fingerprint(&(
                    crate::RESOURCE_REVISION,
                    "native-catalog-layout-v3",
                    &version.client.identity.manifest_sha256,
                    own.iter()
                        .map(|name| source.manifest.entries[name].content_identity())
                        .collect::<Vec<_>>(),
                ))?;
                if let Some(value) = self.restore_catalog(&signature, &job).await? {
                    result["layout"] = value;
                } else {
                    let names = own.into_iter().collect::<Vec<_>>();
                    let paths = source
                        .prefetch(&names, 4)
                        .await
                        .context("下载原版目录预制体")?;
                    let inputs = names.into_iter().zip(paths).collect::<Vec<_>>();
                    let store = self.store.clone();
                    let cancel = job.cancel.clone();
                    let catalog_source = source.clone();
                    let _permit = self.decode.acquire().await?;
                    let mut value = crate::runtime::blocking(move || {
                        presentation::prepare(&inputs, &store, &catalog_source, cancel)
                    })
                    .await?
                    .context("读取原版目录预制体")?;
                    let fonts =
                        serde_json::from_value::<BTreeSet<String>>(value["fontNames"].clone())?;
                    value["fonts"] =
                        json!(exporter.fonts(&fonts).await.context("准备原版目录字体")?);
                    value["navigation"] = presentation::navigation(&exporter)
                        .await
                        .context("准备原版目录导航")?;
                    self.store_catalog(&signature, &value, &job, keep)
                        .await
                        .context("保存原版目录界面缓存")?;
                    result["layout"] = value;
                }
            }
        }
        done += usize::from(layout);
        for (key, route) in custom {
            job.phase(Phase::Convert, "准备故事集卡片…", done, total, &key);
            let (card_source, card_index) = if let Some(binding) = recovered.get(&key) {
                (
                    binding
                        .source(
                            &self.data,
                            job.cancel.clone(),
                            !source.manifest.base_url.is_empty(),
                        )?
                        .with_progress(job.clone()),
                    binding.index(&version.index),
                )
            } else {
                (source.clone(), version.index.clone())
            };
            let own: BTreeSet<_> = std::iter::once(route.bundle.clone())
                .chain(planning::dependencies(
                    &card_index,
                    &BTreeSet::from([route.bundle.clone()]),
                ))
                .collect();
            let signature = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                "review-custom-v1",
                &route,
                &version.client.identity,
                own.iter()
                    .map(|name| card_source.manifest.entries[name].content_identity())
                    .collect::<Vec<_>>(),
            ))?;
            let value = if let Some(value) = self.restore_catalog(&signature, &job).await? {
                value
            } else {
                let names = own.into_iter().collect::<Vec<_>>();
                let paths = card_source.prefetch(&names, 4).await?;
                if recovered.contains_key(&key) {
                    version.archives.as_ref().unwrap().protect(&paths)?;
                }
                let inputs = names.into_iter().zip(paths).collect::<Vec<_>>();
                let store = self.store.clone();
                let cancel = job.cancel.clone();
                let _permit = self.decode.acquire().await?;
                let mut value =
                    crate::runtime::blocking(move || presentation::custom(&inputs, &store, cancel))
                        .await??;
                let fonts = serde_json::from_value::<BTreeSet<String>>(value["fontNames"].clone())?;
                value["fonts"] = json!(exporter.fonts(&fonts).await?);
                self.store_catalog(&signature, &value, &job, keep + catalog.reviews.len())
                    .await?;
                value
            };
            result["layout"]["prefabs"][&key] = value["prefab"].clone();
            result["layout"]["fonts"].as_object_mut().unwrap().extend(
                value["fonts"]
                    .as_object()
                    .context("Custom review fonts missing")?
                    .clone(),
            );
            result["layout"]["animations"]
                .as_object_mut()
                .unwrap()
                .extend(
                    value["animations"]
                        .as_object()
                        .context("Custom review animations missing")?
                        .clone(),
                );
            done += 1;
        }
        if !summaries.is_empty() {
            job.phase(Phase::Convert, "准备剧情简介…", done, total, "剧情列表");
            let names = summaries
                .values()
                .map(|r| r.bundle.clone())
                .collect::<BTreeSet<_>>();
            let signature = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                "review-summaries-v1",
                &summaries,
                names
                    .iter()
                    .map(|name| source.manifest.entries[name].content_identity())
                    .collect::<Vec<_>>(),
            ))?;
            result["summaries"] =
                if let Some(value) = self.restore_catalog(&signature, &job).await? {
                    value
                } else {
                    let paths = names
                        .iter()
                        .map(|name| downloaded[name].clone())
                        .collect::<Vec<_>>();
                    let cancel = job.cancel.clone();
                    let value = crate::runtime::blocking(move || {
                        let env = crate::unity::Unity::open(&paths, cancel.clone())?;
                        let mut result = BTreeMap::new();
                        for (id, route) in summaries {
                            crate::error::checkpoint(&cancel)?;
                            let raw = env.text(
                                route
                                    .container
                                    .as_deref()
                                    .context("Story summary container missing")?,
                            )?;
                            result.insert(
                                id,
                                String::from_utf8(raw).context("Invalid story summary text")?,
                            );
                        }
                        Ok::<_, anyhow::Error>(json!(result))
                    })
                    .await??;
                    self.store_catalog(&signature, &value, &job, keep + catalog.reviews.len())
                        .await?;
                    value
                };
            done += 1;
        }
        for (id, binding) in archived_summaries {
            job.phase(Phase::Convert, "准备历史剧情简介…", done, total, &id);
            let raw = binding
                .text(
                    &self.data,
                    job.cancel.clone(),
                    !source.manifest.base_url.is_empty(),
                )
                .await?;
            result["summaries"][&id] = String::from_utf8(raw)
                .context("Invalid historical story summary")?
                .into();
            let archived = binding.source(&self.data, job.cancel.clone(), false)?;
            version
                .archives
                .as_ref()
                .unwrap()
                .protect(&[archived.cached_path(&binding.route.bundle)?])?;
        }
        for bundle in image_bundles {
            crate::error::checkpoint(&job.cancel)?;
            job.phase(Phase::Convert, "准备曲谱画面…", done, total, &bundle);
            let routes = version
                .index
                .routes
                .iter()
                .filter(|(key, route)| {
                    plan.images.contains(*key)
                        && route.bundle == bundle
                        && route
                            .container
                            .as_deref()
                            .is_some_and(|p| p.ends_with(".png") || p.ends_with(".asset"))
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<BTreeMap<_, _>>();
            let signature = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                std::iter::once(bundle.clone())
                    .chain(planning::dependencies(
                        &version.index,
                        &BTreeSet::from([bundle.clone()]),
                    ))
                    .map(|name| source.manifest.entries[&name].content_identity())
                    .collect::<Vec<_>>(),
                &routes,
            ))?;
            let images = if let Some(value) = self.restore_catalog(&signature, &job).await? {
                value
            } else {
                let env = exporter.open(&bundle).await?;
                let store = self.store.clone();
                let cancel = job.cancel.clone();
                let _permit = self.decode.acquire().await?;
                let value=crate::runtime::blocking(move || {
                    let mut images=BTreeMap::new();
                    for(key,route)in routes {
                        crate::error::checkpoint(&cancel)?;
                        let ids=env.routed_objects(&route)?;
                        if let Some(&id)=ids.iter().find(|&&id|env.object(id).is_ok_and(|o|o.class_id()==213)) {
                            let (pixels,sprite)=media::sprite(&env,id)?;
                            images.insert(key,json!({"image":store.image(&pixels)?,"sprite":media::sprite_metadata(&sprite)}));
                        }
                    }
                    Ok::<_,anyhow::Error>(json!(images))
                }).await??;
                self.store_catalog(&signature, &value, &job, keep).await?;
                value
            };
            result["images"].as_object_mut().unwrap().extend(
                images
                    .as_object()
                    .context("Invalid catalog images")?
                    .clone(),
            );
            done += 1;
        }
        for key in plan
            .images
            .iter()
            .filter(|key| !version.index.routes.contains_key(*key))
        {
            let binding = &recovered[key];
            job.phase(Phase::Convert, "准备历史目录画面…", done, total, key);
            let signature = artifacts::fingerprint(&(crate::RESOURCE_REVISION, binding, key))?;
            let value = if let Some(value) = self.restore_catalog(&signature, &job).await? {
                value
            } else {
                let (env, paths) = binding
                    .open(
                        &self.data,
                        &job,
                        !version.source.manifest.base_url.is_empty(),
                    )
                    .await?;
                version.archives.as_ref().unwrap().protect(&paths)?;
                let route = binding.route.clone();
                let store = self.store.clone();
                let value=crate::runtime::blocking(move||{
                    let ids=env.routed_objects(&route)?;
                    if let Some(&id)=ids.iter().find(|&&id|env.object(id).is_ok_and(|o|o.class_id()==213)){
                        let (pixels,sprite)=media::sprite(&env,id)?;Ok::<_,anyhow::Error>(json!({"image":store.image(&pixels)?,"sprite":media::sprite_metadata(&sprite)}))
                    }else{
                        let id=*ids.iter().find(|&&id|env.object(id).is_ok_and(|o|o.class_id()==28)).context("Historical directory image missing")?;
                        Ok(json!({"image":store.image(&media::texture(&env,id)?)?}))
                    }
                }).await??;
                self.store_catalog(&signature, &value, &job, keep).await?;
                value
            };
            result["images"][key] = value;
            done += 1;
        }
        ensure!(
            plan.images
                .iter()
                .all(|key| result["images"].get(key).is_some()),
            "目录图片未能完整准备。"
        );
        for key in &plan.videos {
            let archived = recovered.get(key);
            let movie_source = if let Some(binding) = archived {
                binding
                    .source(
                        &self.data,
                        job.cancel.clone(),
                        !source.manifest.base_url.is_empty(),
                    )?
                    .with_progress(job.clone())
            } else {
                source.clone()
            };
            let bundle = archived
                .map(|b| &b.route.bundle)
                .unwrap_or_else(|| &version.index.routes[key].bundle);
            job.phase(Phase::Convert, "准备动态背景…", done, total, bundle);
            let signature = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                "catalog-movie",
                cfg!(target_os = "emscripten"),
                movie_source.manifest.entries[bundle].content_identity(),
            ))?;
            let asset = if let Some(value) = self.restore_catalog(&signature, &job).await? {
                value
            } else {
                let _permit = self.decode.acquire().await?;
                let value = serde_json::to_value(
                    self.video
                        .export(&movie_source, bundle, &self.store)
                        .await?,
                )?;
                self.store_catalog(&signature, &value, &job, keep).await?;
                value
            };
            result["videos"][key] = asset;
            if archived.is_some() {
                version
                    .archives
                    .as_ref()
                    .unwrap()
                    .protect(&[movie_source.cached_path(bundle)?])?;
            }
            done += 1;
        }
        for (names, pictures) in picture_groups {
            crate::error::checkpoint(&job.cancel)?;
            job.phase(Phase::Convert, "准备回想图片…", done, total, "");
            let signature = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                "catalog-gallery",
                preview_size,
                &pictures,
                names
                    .iter()
                    .map(|name| source.manifest.entries[name].content_identity())
                    .collect::<Vec<_>>(),
            ))?;
            let count = pictures.len();
            let images = if let Some(value) = self.restore_catalog(&signature, &job).await? {
                value
            } else {
                let inputs = names
                    .into_iter()
                    .map(|name| {
                        let path = downloaded[&name].clone();
                        (name, path)
                    })
                    .collect::<Vec<_>>();
                let store = self.store.clone();
                let index = version.index.clone();
                let cancel = job.cancel.clone();
                let progress = job.clone();
                let _permit = self.decode.acquire().await?;
                let value = crate::runtime::blocking(move || {
                    let env = crate::unity::Unity::open_named(&inputs, cancel.clone())?;
                    let mut result = BTreeMap::new();
                    for (offset, picture) in pictures.iter().enumerate() {
                        crate::error::checkpoint(&cancel)?;
                        progress.phase(
                            Phase::Convert,
                            "准备回想图片…",
                            done + offset,
                            total,
                            &picture.id,
                        );
                        result.insert(
                            picture.id.clone(),
                            gallery::export(&env, &store, &index, picture, preview_size)?,
                        );
                    }
                    Ok::<_, anyhow::Error>(json!(result))
                })
                .await??;
                self.store_catalog(&signature, &value, &job, keep).await?;
                value
            };
            result["pictures"].as_object_mut().unwrap().extend(
                images
                    .as_object()
                    .context("Invalid gallery images")?
                    .clone(),
            );
            done += count;
        }
        for picture in recovered_pictures {
            job.phase(
                Phase::Convert,
                "准备历史回想图片…",
                done,
                total,
                &picture.id,
            );
            let mut images = Vec::new();
            for part in &picture.parts {
                let (env, route) = if let Some(route) = version.index.routes.get(&part.key) {
                    (exporter.open(&route.bundle).await?, route.clone())
                } else {
                    let binding = &recovered[&part.key];
                    let (env, _) = binding
                        .open(&self.data, &job, !source.manifest.base_url.is_empty())
                        .await?;
                    (env, binding.route.clone())
                };
                let part = part.clone();
                images.push(
                    crate::runtime::blocking(move || gallery::part(&env, &route, &part)).await??,
                );
            }
            result["pictures"][&picture.id] = serde_json::to_value(gallery::compose(
                &self.store,
                &picture,
                images,
                preview_size,
            )?)?;
            done += 1;
        }
        ensure!(
            plan.pictures
                .keys()
                .all(|key| result["pictures"].get(key).is_some()),
            "回想图片未能完整准备。"
        );
        job.phase(Phase::Verify, "目录准备完成", 1, 1, "");
        Ok(result)
    }

    async fn restore_catalog(&self, key: &str, job: &Progress) -> Result<Option<Value>> {
        let artifacts = self.artifacts.clone();
        let key = key.to_owned();
        let cancel = job.cancel.clone();
        let result =
            crate::runtime::blocking(move || artifacts.restore("native-catalog", &key, &cancel))
                .await??;
        Ok(result)
    }
    async fn store_catalog(
        &self,
        key: &str,
        value: &Value,
        job: &Progress,
        keep: usize,
    ) -> Result<()> {
        let artifacts = self.artifacts.clone();
        let key = key.to_owned();
        let cancel = job.cancel.clone();
        let metadata = value.clone();
        crate::runtime::blocking(move || {
            artifacts.store("native-catalog", &key, metadata, &cancel)?;
            artifacts.prune("native-catalog", keep)
        })
        .await??;
        Ok(())
    }
}
