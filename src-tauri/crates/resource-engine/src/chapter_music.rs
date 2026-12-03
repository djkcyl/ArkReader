//! Chapter directory music follows publisher music and activity-event bindings.
use crate::{
    archives::Lookup,
    artifacts,
    engine::{Engine, Version},
    export::Exporter,
    planning,
    progress::{Kind, Phase, Progress},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod catalog;

#[derive(Clone, Serialize)]
pub struct Audio {
    pub signal: String,
    pub intro: String,
    pub r#loop: String,
    pub volume: f64,
    pub crossfade: f64,
    pub delay: f64,
    pub state: String,
    pub reason: String,
}
impl Audio {
    fn empty(reason: &str) -> Self {
        Self {
            signal: String::new(),
            intro: String::new(),
            r#loop: String::new(),
            volume: 1.0,
            crossfade: 1.0,
            delay: 0.0,
            state: "unconfigured".into(),
            reason: reason.into(),
        }
    }
    fn same(&self, other: &Self) -> bool {
        (!self.intro.is_empty() || !self.r#loop.is_empty() || self.state == "silent")
            && self.state == other.state
            && self.intro == other.intro
            && self.r#loop == other.r#loop
            && self.volume == other.volume
            && self.crossfade == other.crossfade
            && self.delay == other.delay
    }
}
#[derive(Clone, Serialize)]
pub struct Variant {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub audio: Audio,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockEntry {
    pub start_hour: u8,
    pub option: String,
}
#[derive(Clone, Serialize)]
pub struct CountEntry {
    pub count: u32,
    pub option: String,
}
#[derive(Clone, Serialize)]
pub struct ProgressEntry {
    pub id: String,
    pub option: String,
    pub stories: Option<Vec<String>>,
}
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Automatic {
    Default {
        description: String,
    },
    Fixed {
        option: String,
        description: String,
    },
    Clock {
        schedule: Vec<ClockEntry>,
        #[serde(rename = "utcOffsetHours")]
        utc_offset_hours: i32,
        description: String,
    },
    Count {
        stories: Vec<String>,
        schedule: Vec<CountEntry>,
        description: String,
    },
    Progress {
        entries: Vec<ProgressEntry>,
        random: bool,
        description: String,
    },
}
impl Default for Automatic {
    fn default() -> Self {
        Self::fallback("使用章节默认曲目")
    }
}
impl Automatic {
    fn fallback(description: &str) -> Self {
        Self::Default {
            description: description.into(),
        }
    }
}
#[derive(Clone, Serialize)]
pub struct Track {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub audio: Audio,
    pub options: Vec<Variant>,
    pub automatic: Automatic,
}
#[derive(Default, Deserialize)]
pub struct Request {
    pub option: Option<String>,
}

impl Engine {
    pub async fn chapter_music(&self, version: &Arc<Version>) -> Result<Arc<Vec<Track>>> {
        version
            .chapter_music
            .get_or_try_init(|| async {
                let native = self.native_catalog(version).await?;
                let (audio, activity, review) = tokio::try_join!(
                    Self::table(&version.index, &version.source, "audio_data"),
                    Self::table(&version.index, &version.source, "activity_table"),
                    Self::table(&version.index, &version.source, "story_review_meta_table")
                )?;
                let version = version.clone();
                crate::runtime::blocking(move || {
                    catalog::build(&version, &native, &audio, &activity, &review).map(Arc::new)
                })
                .await?
            })
            .await
            .cloned()
    }
    pub async fn start_chapter_music(
        self: &Arc<Self>,
        id: String,
        request: Request,
    ) -> Result<Arc<Progress>> {
        let version = self.current().await?;
        let tracks = self.chapter_music(&version).await?;
        let chapter = tracks.iter().find(|t| t.id == id).context("章节不存在")?;
        let option = request.option.as_deref().unwrap_or("default");
        let mut track = chapter
            .options
            .iter()
            .find(|v| v.id == option)
            .context("这首音乐不在本章列表中")?
            .clone();
        ensure!(
            !matches!(
                track.audio.state.as_str(),
                "unconfigured" | "unavailable" | "silent"
            ),
            "{}",
            track.audio.reason
        );
        track.name = format!("{} · {}", chapter.name, track.name);
        let job = self.jobs.create(Kind::HomeMusic, false)?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            engine
                .prepare_chapter_music(version, id, track, progress)
                .await
        });
        Ok(job)
    }

    async fn prepare_chapter_music(
        &self,
        version: Arc<Version>,
        chapter: String,
        track: Variant,
        job: Arc<Progress>,
    ) -> Result<Value> {
        let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut missing = BTreeSet::new();
        let mut keys = BTreeMap::new();
        for (part, raw) in [("intro", &track.audio.intro), ("loop", &track.audio.r#loop)] {
            let key = raw.rsplit('/').next().unwrap_or_default().to_lowercase();
            keys.insert(part, key.clone());
            if raw.is_empty() {
                continue;
            }
            if let Some(route) = planning::routed(&version.index, "playmusic", raw, &key) {
                wanted.entry(route.bundle.clone()).or_default().insert(key);
            } else {
                missing.insert(Lookup::Asset(raw.to_lowercase()));
            }
        }
        let recovered = if missing.is_empty() {
            BTreeMap::new()
        } else {
            version
                .archives
                .as_ref()
                .context("历史资源补齐未启用")?
                .find_many(&missing, &job.cancel, |done, total, label| {
                    job.phase(Phase::History, "查找章节音乐…", done, total, label)
                })
                .await?
        };
        ensure!(
            recovered.len() == missing.len(),
            "历史归档中仍缺少本章音乐资源"
        );
        let names = wanted.keys().cloned().collect::<BTreeSet<_>>();
        let names = names
            .iter()
            .cloned()
            .chain(planning::dependencies(&version.index, &names))
            .collect::<Vec<_>>();
        let signature = artifacts::fingerprint(&(
            crate::RESOURCE_REVISION,
            &version.content_key,
            &chapter,
            &track,
            names
                .iter()
                .map(|n| version.source.manifest.entries[n].content_identity())
                .collect::<Vec<_>>(),
            recovered.values().collect::<Vec<_>>(),
        ))?;
        if let Some(saved) = self
            .artifacts
            .restore_shared("chapter-music", &signature, &job.cancel)
            .await?
        {
            return Ok(saved);
        }
        let source = version.source.with_progress(job.clone());
        job.phase(
            Phase::Download,
            "准备章节音乐…",
            0,
            names.len(),
            &track.name,
        );
        job.plan(names.iter().map(|name| {
            (
                source.transfer_key(name),
                track.name.clone(),
                source.manifest.entries[name].total_size,
            )
        }));
        source.prefetch(&names, 4).await?;
        let exporter = Exporter {
            source,
            index: version.index.clone(),
            client: version.client.with_progress(job.clone()),
            store: self.store.clone(),
        };
        let mut assets = BTreeMap::new();
        for (bundle, keys) in wanted {
            job.phase(Phase::Convert, "载入章节音乐…", 0, 0, &track.name);
            let _permit = self.decode.acquire().await?;
            assets.extend(exporter.bundle(&bundle, &keys, &BTreeSet::new()).await?);
        }
        let mut groups: BTreeMap<_, (_, BTreeSet<String>)> = BTreeMap::new();
        for (query, binding) in &recovered {
            let key = query
                .label()
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            groups
                .entry((binding.version_id, binding.route.bundle.clone()))
                .or_insert_with(|| (binding, BTreeSet::new()))
                .1
                .insert(key);
        }
        for (binding, keys) in groups.values() {
            let source = binding
                .source(
                    &self.data,
                    job.cancel.clone(),
                    !version.source.manifest.base_url.is_empty(),
                )?
                .with_progress(job.clone());
            let names = source.manifest.entries.keys().cloned().collect::<Vec<_>>();
            job.plan(names.iter().map(|name| {
                (
                    source.transfer_key(name),
                    track.name.clone(),
                    source.manifest.entries[name].total_size,
                )
            }));
            let files = source.prefetch(&names, 4).await?;
            version.archives.as_ref().unwrap().protect(&files)?;
            let historical = Exporter {
                source,
                index: binding.index(&version.index),
                client: exporter.client.clone(),
                store: self.store.clone(),
            };
            let _permit = self.decode.acquire().await?;
            assets.extend(
                historical
                    .bundle(&binding.route.bundle, keys, &BTreeSet::new())
                    .await?,
            );
        }
        ensure!(
            keys.values().all(|key| key.is_empty()
                || matches!(assets.get(key), Some(crate::media::Asset::Audio { .. }))),
            "章节音乐未能完整读取"
        );
        let result = json!({"id":chapter,"option":track.id,"name":track.name,"version":version.index.source.version,"intro":keys["intro"],"loop":keys["loop"],"volume":track.audio.volume,"crossfade":track.audio.crossfade,"delay":track.audio.delay,"assets":assets,"source":if recovered.is_empty(){"current"}else{"historical"}});
        self.artifacts
            .store_shared("chapter-music", &signature, result.clone(), &job.cancel)
            .await?;
        self.artifacts.prune("chapter-music", 8)?;
        Ok(result)
    }
}
