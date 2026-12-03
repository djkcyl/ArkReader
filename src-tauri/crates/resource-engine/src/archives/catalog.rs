use super::{Archive, Lookup};
use crate::{
    engine::Base,
    media::MediaStore,
    model::Index,
    progress::{Phase, Progress},
    unity::Unity,
};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

impl Archive {
    pub async fn enrich_catalog(
        self: &Arc<Self>,
        index: &Arc<Index>,
        base: &mut Base,
        store: &Arc<MediaStore>,
        job: &Arc<Progress>,
    ) -> Result<()> {
        let inventory = self.inventory(job).await?;
        let discovery = inventory.merge(&mut base.metadata);
        job.extra(
            "historicalCatalogue",
            serde_json::json!({"scanned":inventory.counts(),"discovery":discovery}),
        );
        let mut queries = BTreeSet::new();
        let mut script_keys = BTreeMap::new();
        let mut covers = BTreeMap::new();
        for group in &base.metadata.review {
            for name in group
                .story_entry_pic_id
                .iter()
                .chain(group.story_pic_id.iter())
                .chain(group.stories.iter().filter_map(|r| r.story_pic.as_ref()))
                .filter(|s| !s.is_empty())
            {
                let suffix = format!("/{}", name.rsplit('/').next().unwrap().to_lowercase());
                if !index
                    .routes
                    .keys()
                    .any(|key| key.starts_with("arts/ui/storyreview/") && key.ends_with(&suffix))
                {
                    queries.insert(Lookup::Suffix {
                        prefix: "arts/ui/storyreview/".into(),
                        suffix,
                    });
                }
            }
            for row in &group.stories {
                if let Some(id) = row
                    .story_txt
                    .as_deref()
                    .filter(|id| !id.is_empty() && !index.stories.contains_key(*id))
                {
                    let q = Lookup::Asset(format!("gamedata/story/{id}").to_lowercase());
                    queries.insert(q.clone());
                    script_keys.insert(q, id.to_owned());
                }
                if let Some(id) = row
                    .story_info
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .map(|id| id.strip_prefix("info/").unwrap_or(id))
                {
                    if !index.summaries.contains_key(id) {
                        queries.insert(Lookup::Asset(
                            format!("gamedata/story/[uc]info/{id}").to_lowercase(),
                        ));
                    }
                }
            }
            if base.covers.contains_key(&group.id) {
                continue;
            }
            let id = if group.id == "1stact" {
                "act1d0"
            } else {
                &group.id
            };
            if id.starts_with("act") && matches!(group.entry_type, 1..=3) {
                let q = Lookup::Suffix {
                    prefix: "arts/ui/storyreview/".into(),
                    suffix: group
                        .story_entry_pic_id
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("/{}", s.rsplit('/').next().unwrap().to_lowercase()))
                        .unwrap_or_else(|| format!("/storyentrypic_{id}")),
                };
                queries.insert(q.clone());
                covers.insert(group.id.clone(), q);
            }
        }
        for group in &base.catalog.groups {
            if base.covers.contains_key(&group.id) {
                continue;
            }
            if let Some(key) = group.art_key.as_ref().filter(|s| !s.is_empty()) {
                let q = Lookup::Asset(key.clone());
                queries.insert(q.clone());
                covers.insert(group.id.clone(), q);
            } else if group.id.starts_with("main_") {
                let q = Lookup::Asset(format!("arts/ui/mainmission/{}", group.id));
                queries.insert(q.clone());
                covers.insert(group.id.clone(), q);
            } else if group.id.starts_with("char_") {
                let q = Lookup::Assets(vec![
                    format!("arts/charportraits/{}_1", group.id),
                    format!("arts/charportraits/linkages/{}_1", group.id),
                ]);
                queries.insert(q.clone());
                covers.insert(group.id.clone(), q);
            }
        }
        for entry in &base.metadata.entries {
            if crate::scope::classify(entry).is_some() && !index.stories.contains_key(&entry.id) {
                let q = Lookup::Asset(format!("gamedata/story/{}", entry.id));
                queries.insert(q.clone());
                script_keys.insert(q, entry.id.clone());
            }
        }
        if queries.is_empty() {
            return Ok(());
        }
        let mut found = self
            .find_many(&queries, &job.cancel, |done, total, label| {
                job.phase(Phase::History, "补齐历史剧情目录…", done, total, label)
            })
            .await?;
        job.extra(
            "unavailableHistoricalEntries",
            serde_json::json!(queries
                .iter()
                .filter(|q| !found.contains_key(*q))
                .collect::<Vec<_>>()),
        );
        // Some collaborations never shipped a StoryReview cover. Their named
        // stage-home artwork is the official activity-entry image, not a CG
        // selected by visual similarity. Keep the review image first.
        let alternatives = covers
            .iter()
            .filter(|(group, query)| group.starts_with("act") && !found.contains_key(*query))
            .map(|(group, _)| {
                (
                    group.clone(),
                    Lookup::Asset(format!("arts/ui/stage/hometheme/{group}")),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if !alternatives.is_empty() {
            let entries = self
                .find_many(
                    &alternatives.values().cloned().collect(),
                    &job.cancel,
                    |done, total, label| {
                        job.phase(Phase::History, "查找官方活动入口图…", done, total, label)
                    },
                )
                .await?;
            let mut sources = BTreeMap::new();
            for (group, query) in alternatives {
                if let Some(binding) = entries.get(&query) {
                    sources.insert(group.clone(), binding.provenance());
                    base.cover_sources
                        .insert(group.clone(), "activity-entry".into());
                    covers.insert(group, query);
                }
            }
            job.extra("historicalActivityCovers", serde_json::json!(sources));
            found.extend(entries);
        }
        let mut catalog_index = index.as_ref().clone();
        for (q, id) in script_keys {
            if let Some(binding) = found.get(&q) {
                catalog_index.stories.insert(id, binding.route.clone());
            }
        }
        base.catalog = crate::catalog::build(&catalog_index, &base.metadata)?;
        drop(catalog_index);
        let restored = base
            .catalog
            .stories
            .iter()
            .filter(|s| !index.stories.contains_key(&s.id))
            .map(|s| s.id.clone())
            .collect::<Vec<_>>();
        if !restored.is_empty() {
            let mut manifest = index.source.clone();
            if !self.online {
                manifest.base_url.clear();
            }
            let stories = crate::stories::Stories {
                data: self.data.clone(),
                index: index.clone(),
                source: crate::source::Source::new(
                    self.data.join("cache"),
                    manifest,
                    job.cancel.clone(),
                )?
                .with_progress(job.clone()),
                archives: Some(self.clone()),
                progress: Some(job.clone()),
            };
            let bindings = restored
                .iter()
                .map(|id| self.cached(&Lookup::Asset(format!("gamedata/story/{id}"))))
                .collect::<Result<Vec<_>>>()?;
            let identity = crate::artifacts::fingerprint(&(
                &index.source.version,
                &index.routing.sha256,
                crate::script::Analyzer::revision(),
                &restored,
                bindings,
            ))?;
            let path = self
                .data
                .join("archives/preflight")
                .join(format!("{identity}.json"));
            let queries = if let Some(saved) = super::read::<BTreeSet<Lookup>>(&path) {
                saved
            } else {
                let mut queries = BTreeSet::new();
                for (n, id) in restored.iter().enumerate() {
                    job.phase(Phase::History, "预检历史剧情依赖…", n, restored.len(), id);
                    queries.extend(
                        crate::planning::plan_index(&stories, id)
                            .await?
                            .recovery_queries(),
                    );
                }
                super::write(&path, &queries)?;
                queries
            };
            if !queries.is_empty() {
                let found = self
                    .find_many(&queries, &job.cancel, |done, total, label| {
                        job.phase(Phase::History, "定位历史剧情素材…", done, total, label)
                    })
                    .await?;
                job.extra(
                    "unavailableHistoricalAssets",
                    serde_json::json!(queries
                        .iter()
                        .filter(|q| !found.contains_key(*q))
                        .collect::<Vec<_>>()),
                );
            }
        }
        for (group, q) in covers {
            let Some(binding) = found.get(&q) else {
                continue;
            };
            if !base.catalog.groups.iter().any(|g| g.id == group) {
                continue;
            }
            job.phase(Phase::History, "准备历史章节封面…", 0, 1, &group);
            let source = binding
                .source(&self.data, job.cancel.clone(), self.online)?
                .with_progress(job.clone());
            let names = std::iter::once(binding.route.bundle.clone())
                .chain(
                    binding
                        .manifest
                        .entries
                        .keys()
                        .filter(|n| *n != &binding.route.bundle)
                        .cloned(),
                )
                .collect::<Vec<_>>();
            let paths = source.prefetch(&names, 4).await?;
            for path in &paths {
                self.protected.lock().unwrap().insert(
                    path.strip_prefix(&self.data)?
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
            let inputs = names.into_iter().zip(paths).collect::<Vec<_>>();
            let cancel = job.cancel.clone();
            let route = binding.route.clone();
            let store = store.clone();
            let image = crate::runtime::blocking(move || {
                let env = Unity::open_named(&inputs, cancel)?;
                crate::artwork::export(&env, &store, &crate::artwork::Art::Sprite(route))
            })
            .await??;
            base.files
                .insert(image.url.trim_start_matches('/').to_owned());
            base.covers.insert(group, image);
        }
        Ok(())
    }
}
