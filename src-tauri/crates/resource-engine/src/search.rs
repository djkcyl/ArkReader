//! On-demand, version-bound text search. No artwork/audio preparation or startup work.
use crate::{
    artifacts::fingerprint,
    engine::{Engine, Version},
    error::checkpoint,
    model::Route,
    progress::{Kind, Phase, Progress},
    script::Analyzer,
    source::Source,
    stories::Stories,
    unity::Unity,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
mod index;
use index::Index;

#[cfg(test)]
#[path = "../tests/unit/search-index.rs"]
mod tests;

#[derive(Default)]
pub struct Cache(Mutex<CacheState>);
#[derive(Default)]
struct CacheState {
    data: Option<SearchData>,
    job: Option<Arc<Progress>>,
    complete: bool,
    validated: bool,
    used: Option<Instant>,
    timer: bool,
}
enum SearchData {
    Saved(Box<Index>),
    Building(Box<index::Builder>),
}
impl SearchData {
    fn index(&self) -> &Index {
        match self {
            Self::Saved(index) => index,
            Self::Building(builder) => builder.index(),
        }
    }
}
impl Cache {
    pub fn release_idle(&self) {
        let mut state = self.0.lock().unwrap();
        if state
            .used
            .is_some_and(|time| time.elapsed() >= Duration::from_secs(120))
            && !state.job.as_ref().is_some_and(|job| job.running())
        {
            state.data = None;
            state.job = None;
        }
    }
}
#[derive(Default)]
struct Corpus {
    revision: String,
    entries: BTreeMap<String, Entry>,
    saved: Option<Arc<Index>>,
    changed: bool,
}
struct Entry {
    identity: String,
    title: String,
    error: bool,
    document: Packed,
}
enum Packed {
    Bytes(Vec<u8>),
    Stored(Arc<Index>, usize),
}
impl Packed {
    fn bytes(&self) -> Result<Vec<u8>> {
        match self {
            Self::Bytes(bytes) => Ok(bytes.clone()),
            Self::Stored(index, number) => index.block(*number),
        }
    }
}
impl Entry {
    fn new(identity: String, document: Document) -> Result<Self> {
        Ok(Self {
            identity,
            title: String::new(),
            error: document.error.is_some(),
            document: Packed::Bytes(index::pack(&document)?),
        })
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    script: String,
    #[serde(default)]
    lines: Vec<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Line {
    index: usize,
    line: usize,
    speaker: String,
    text: String,
}
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    All,
    Text,
    Speaker,
}
#[derive(Deserialize)]
pub struct Query {
    query: String,
    scope: Scope,
    #[serde(default)]
    offset: usize,
    #[serde(default, rename = "lineOffset")]
    line_offset: usize,
    #[serde(default = "initial_lines", rename = "lineLimit")]
    line_limit: usize,
    #[serde(default)]
    ids: Option<BTreeSet<String>>,
    #[serde(default)]
    retry: bool,
    #[serde(default = "build_requested", rename = "startIndex")]
    start_index: bool,
}
fn build_requested() -> bool {
    true
}
fn initial_lines() -> usize {
    8
}
struct Bundle {
    source: Source,
    variables: Arc<BTreeMap<String, Value>>,
    rows: Vec<(String, String, Route)>,
}

impl Engine {
    fn ensure_search_index(self: &Arc<Self>, version: &Arc<Version>, retry: bool) -> Result<()> {
        let mut state = version.search.0.lock().unwrap();
        if state.job.as_ref().is_some_and(|job| job.running())
            || (!retry && state.complete && state.data.is_some())
            || (!retry
                && state
                    .job
                    .as_ref()
                    .is_some_and(|job| job.snapshot(false)["state"] == "failed"))
        {
            return Ok(());
        }
        let job = self.jobs.create(Kind::SearchIndex, false)?;
        state.complete = false;
        state.job = Some(job.clone());
        let engine = self.clone();
        let current = version.clone();
        let progress = job.clone();
        self.jobs.spawn(job, async move {
            let path = engine.data.join("search-index.bin");
            let lock = crate::source::path_lock(&path)?;
            let _guard = tokio::select! {biased;
                _ = progress.cancel.cancelled() => return Err(crate::error::Error::Cancelled.into()),
                guard = lock.lock() => guard
            };
            let result = build(&engine, &current, &progress).await;
            let complete = result.is_ok() && !progress.cancel.is_cancelled();
            progress.phase(Phase::Index, "保存已完成的搜索索引…", 0, 0, "");
            let version = current.clone();
            let count = crate::runtime::blocking(move || {
                let mut state = version.search.0.lock().unwrap();
                if let Some(SearchData::Building(builder)) = state.data.as_mut() {
                    if !builder.index().entries().is_empty() {
                        let saved = builder.finish(&path)?;
                        state.data = Some(SearchData::Saved(Box::new(saved)));
                    }
                }
                state.complete = complete;
                state.validated = state.data.is_some();
                state.used = Some(Instant::now());
                Ok::<_, anyhow::Error>(state.data.as_ref().map_or(0, |data| data.index().entries().len()))
            }).await??;
            result?;
            Ok(json!({"indexed": count}))
        });
        Ok(())
    }

    pub async fn pause_search_index(&self) -> Result<Value> {
        let version = self.current().await?;
        let state = version.search.0.lock().unwrap();
        if let Some(job) = &state.job {
            if job.running() {
                job.cancel();
            }
            return Ok(job.snapshot(false));
        }
        Ok(json!({"running":false}))
    }

    pub async fn start_search(self: &Arc<Self>, query: Query) -> Result<Arc<Progress>> {
        ensure!(
            !query.query.trim().is_empty() && query.query.chars().count() <= 256,
            "请输入 1～256 个字符的搜索内容。"
        );
        let version = self.current().await?;
        if query.start_index {
            self.ensure_search_index(&version, query.retry)?;
        }
        let job = self.jobs.create(Kind::Search, false)?;
        let progress = job.clone();
        let path = self.data.join("search-index.bin");
        {
            let mut state = version.search.0.lock().unwrap();
            state.used = Some(Instant::now());
            if !state.timer {
                state.timer = true;
                let weak = Arc::downgrade(&version);
                tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(120)).await;
                        let Some(version) = weak.upgrade() else {
                            break;
                        };
                        version.search.release_idle();
                        let mut state = version.search.0.lock().unwrap();
                        if state.data.is_none()
                            && !state.job.as_ref().is_some_and(|job| job.running())
                        {
                            state.timer = false;
                            break;
                        }
                    }
                });
            }
        }
        self.jobs.spawn(job.clone(), async move {
            let cancel = progress.cancel.clone();
            crate::runtime::blocking(move || {
                let mut state = version.search.0.lock().unwrap();
                if !query.start_index && state.data.is_none() && state.validated {
                    let index = Index::open(&path).context("已保存的搜索索引不可用，请重新搜索")?;
                    ensure!(
                        index.revision() == Analyzer::revision(),
                        "搜索索引版本已变化，请重新搜索"
                    );
                    state.data = Some(SearchData::Saved(Box::new(index)));
                }
                let empty = Index::empty();
                let index = state.data.as_ref().map_or(&empty, SearchData::index);
                let indexing = state.job.as_ref().map(|job| job.snapshot(false));
                let mut result = search(&version, index, &query, &cancel, !state.complete)?;
                result["complete"] = state.complete.into();
                result["indexing"] = indexing.unwrap_or(Value::Null);
                result["indexedTotal"] = index
                    .entries()
                    .iter()
                    .filter(|e| e.error.is_none())
                    .count()
                    .into();
                result["catalogTotal"] = version.base.catalog.stories.len().into();
                state.used = Some(Instant::now());
                Ok(result)
            })
            .await?
        });
        Ok(job)
    }
}

async fn build(engine: &Engine, version: &Arc<Version>, job: &Arc<Progress>) -> Result<()> {
    job.phase(Phase::Index, "读取搜索索引…", 0, 0, "");
    let revision = Analyzer::revision();
    let path = engine.data.join("search-index.bin");
    let read = path.clone();
    let old = engine.data.join("search-index.json");
    let mut corpus: Corpus = crate::runtime::blocking(move || {
        if let Ok(index) = Index::open(&read) {
            let index = Arc::new(index);
            return Corpus {
                revision: index.revision().to_owned(),
                entries: index
                    .entries()
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        (
                            e.id.clone(),
                            Entry {
                                identity: e.identity.clone(),
                                title: e.title.clone(),
                                error: e.error.is_some(),
                                document: Packed::Stored(index.clone(), i),
                            },
                        )
                    })
                    .collect(),
                saved: Some(index),
                changed: false,
            };
        }
        // Import the generated text index once, without preparing scripts or media again.
        // Compress each entry during deserialization. Parsing the input slice avoids
        // serde's per-byte Read path, which is especially slow in the Web worker;
        // the input buffer is dropped before constructing the posting lists.
        #[derive(Deserialize)]
        struct Previous {
            revision: String,
            entries: BTreeMap<String, PreviousEntry>,
        }
        struct PreviousEntry(Entry);
        impl<'de> Deserialize<'de> for PreviousEntry {
            fn deserialize<D: serde::Deserializer<'de>>(
                d: D,
            ) -> std::result::Result<Self, D::Error> {
                #[derive(Deserialize)]
                struct Old {
                    identity: String,
                    document: Document,
                }
                let entry = Old::deserialize(d)?;
                Entry::new(entry.identity, entry.document)
                    .map(Self)
                    .map_err(serde::de::Error::custom)
            }
        }
        fs::read(old)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Previous>(&bytes).ok())
            .map(|v| Corpus {
                revision: v.revision,
                entries: v.entries.into_iter().map(|(id, e)| (id, e.0)).collect(),
                changed: true,
                saved: None,
            })
            .unwrap_or_else(|| Corpus {
                changed: true,
                ..Default::default()
            })
    })
    .await?;
    if corpus.revision != revision {
        corpus = Corpus {
            changed: true,
            ..Default::default()
        };
    }
    corpus.revision = revision;
    // Content binding is recomputed below, also for historical and partially failed entries.
    let stories = Stories {
        data: engine.data.clone(),
        index: version.index.clone(),
        source: version.source.with_progress(job.clone()),
        archives: version.archives.clone(),
        progress: Some(job.clone()),
    };
    let total = version.base.catalog.stories.len();
    let mut bundles: BTreeMap<String, Bundle> = BTreeMap::new();
    let mut variables = BTreeMap::from([(0, Arc::new(version.index.variables.clone()))]);
    let mut variable_keys = BTreeMap::from([(0, fingerprint(&version.index.variables)?)]);
    let mut done = 0;
    let ids: BTreeSet<_> = version
        .base
        .catalog
        .stories
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let before = corpus.entries.len();
    corpus.entries.retain(|id, _| ids.contains(id));
    corpus.changed |= before != corpus.entries.len();
    for story in &version.base.catalog.stories {
        checkpoint(&job.cancel)?;
        if let Some(entry) = corpus.entries.get_mut(&story.id) {
            let title = story_title(story).to_lowercase();
            corpus.changed |= entry.title != title;
            entry.title = title;
        }
        job.phase(Phase::Index, "核对剧情文本索引…", done, total, &story.label);
        let binding: Result<_> = async {
            let (source, route, vars, vars_key) =
                if let Some(route) = version.index.stories.get(&story.id) {
                    (
                        stories.source.clone(),
                        route.clone(),
                        variables[&0].clone(),
                        variable_keys[&0].clone(),
                    )
                } else {
                    let binding = stories
                        .archive_binding(&story.id, false)
                        .await?
                        .context("历史剧情文本尚未找到")?;
                    let vars = if let Some(vars) = variables.get(&binding.version_id) {
                        vars.clone()
                    } else {
                        let vars = Arc::new(stories.variables(&story.id).await?.values);
                        variable_keys.insert(binding.version_id, fingerprint(vars.as_ref())?);
                        variables.insert(binding.version_id, vars.clone());
                        vars
                    };
                    (
                        binding
                            .source(
                                &engine.data,
                                job.cancel.clone(),
                                !version.source.manifest.base_url.is_empty(),
                            )?
                            .with_progress(job.clone()),
                        binding.route,
                        vars,
                        variable_keys[&binding.version_id].clone(),
                    )
                };
            let entry = source
                .manifest
                .entries
                .get(&route.bundle)
                .context("剧情文本包未找到")?;
            let identity = fingerprint(&(
                source.manifest.platform,
                &route,
                entry.content_identity(),
                &vars_key,
            ))?;
            let bundle_key = fingerprint(&(
                source.manifest.platform,
                entry.content_identity(),
                &vars_key,
            ))?;
            Ok((identity, bundle_key, source, route, vars))
        }
        .await;
        match binding {
            Ok((identity, key, source, route, vars)) => {
                if corpus
                    .entries
                    .get(&story.id)
                    .is_some_and(|e| e.identity == identity && !e.error)
                {
                    done += 1;
                } else {
                    corpus.changed = true;
                    corpus.entries.remove(&story.id);
                    bundles
                        .entry(key)
                        .or_insert_with(|| Bundle {
                            source,
                            variables: vars,
                            rows: Vec::new(),
                        })
                        .rows
                        .push((story.id.clone(), identity, route));
                }
            }
            Err(error) => {
                checkpoint(&job.cancel)?;
                corpus.changed = true;
                corpus.entries.insert(
                    story.id.clone(),
                    Entry::new(
                        String::new(),
                        Document {
                            error: Some(error.to_string()),
                            ..Default::default()
                        },
                    )?,
                );
                done += 1;
            }
        }
    }
    if !corpus.changed {
        checkpoint(&job.cancel)?;
        corpus.entries.clear();
        let index = Arc::try_unwrap(corpus.saved.take().unwrap())
            .map_err(|_| anyhow::anyhow!("搜索索引仍在使用"))?;
        version.search.0.lock().unwrap().data = Some(SearchData::Saved(Box::new(index)));
        return Ok(());
    }
    let titles: Arc<BTreeMap<String, String>> = Arc::new(
        version
            .base
            .catalog
            .stories
            .iter()
            .map(|story| (story.id.clone(), story_title(story).to_lowercase()))
            .collect(),
    );
    let mut builder = index::Builder::new(&path, corpus.revision)?;
    done = 0;
    // Valid cached documents are copied completely even while pausing, so a
    // partial checkpoint never discards previously indexed valid stories.
    let mut cached = corpus.entries.into_iter();
    loop {
        let batch: Vec<_> = cached.by_ref().take(16).collect();
        if batch.is_empty() {
            break;
        }
        let titles = titles.clone();
        let count = batch.len();
        builder = crate::runtime::blocking(move || {
            for (id, entry) in batch {
                builder.add(
                    id.clone(),
                    entry.identity,
                    titles[&id].clone(),
                    &entry.document.bytes()?,
                )?;
            }
            Ok::<_, anyhow::Error>(builder)
        })
        .await??;
        done += count;
        job.phase(Phase::Index, "载入已准备的文本索引…", done, total, "");
    }
    version.search.0.lock().unwrap().data = Some(SearchData::Building(Box::new(builder)));
    drop(corpus.saved);
    let positions: BTreeMap<_, _> = version
        .base
        .catalog
        .stories
        .iter()
        .enumerate()
        .map(|(n, story)| (story.id.as_str(), n))
        .collect();
    let mut bundles: Vec<_> = bundles.into_values().collect();
    bundles.sort_by_key(|bundle| {
        bundle
            .rows
            .iter()
            .map(|(id, _, _)| positions[id.as_str()])
            .min()
    });
    for bundle in bundles {
        if job.cancel.is_cancelled() {
            break;
        }
        let rows = bundle.rows;
        job.phase(
            Phase::Index,
            "准备正文与发言人索引…",
            done,
            total,
            &rows[0].0,
        );
        let opened = async {
            let path = bundle.source.bundle(&rows[0].2.bundle).await?;
            let cancel = job.cancel.clone();
            crate::runtime::blocking(move || Unity::open(&[path], cancel)).await?
        }
        .await;
        let mut env = match opened {
            Ok(env) => Some(env),
            Err(error) => {
                if job.cancel.is_cancelled() {
                    break;
                }
                let error = format!("{error:#}");
                append_documents(
                    version,
                    &titles,
                    rows.iter()
                        .map(|(id, identity, _)| {
                            (
                                id.clone(),
                                identity.clone(),
                                Document {
                                    error: Some(error.clone()),
                                    ..Default::default()
                                },
                            )
                        })
                        .collect(),
                )
                .await?;
                done += rows.len();
                None
            }
        };
        if env.is_none() {
            continue;
        }
        for chunk in rows.chunks(16) {
            if job.cancel.is_cancelled() {
                break;
            }
            let environment = env.take().unwrap();
            let chunk = chunk.to_vec();
            let count = chunk.len();
            let label = chunk[0].0.clone();
            let variables = bundle.variables.clone();
            let cancel = job.cancel.clone();
            let (returned, documents) = crate::runtime::blocking(move || {
                let result = (|| -> Result<Vec<Document>> {
                    let texts: Vec<Result<String>> = chunk
                        .iter()
                        .map(|(_, _, route)| {
                            let ids: Vec<_> = environment
                                .routed_objects(route)?
                                .into_iter()
                                .filter(|&id| {
                                    environment.object(id).is_ok_and(|o| o.class_id() == 49)
                                })
                                .collect();
                            ensure!(ids.len() == 1, "剧情文本对象缺失或不唯一");
                            Ok(String::from_utf8(
                                environment
                                    .object(ids[0])?
                                    .read_text_bytes(128 * 1024 * 1024)?,
                            )?)
                        })
                        .collect();
                    let valid: Vec<_> = texts
                        .iter()
                        .filter_map(|s| s.as_ref().ok().cloned())
                        .collect();
                    let mut parsed = Analyzer::search(&valid, &variables, &cancel)?.into_iter();
                    texts
                        .into_iter()
                        .map(|text| match text {
                            Ok(_) => parsed.next().context("搜索解析结果不完整"),
                            Err(error) => Ok(Document {
                                error: Some(error.to_string()),
                                ..Default::default()
                            }),
                        })
                        .collect()
                })();
                let documents = match result {
                    Ok(documents) => documents,
                    Err(error) => chunk
                        .iter()
                        .map(|_| Document {
                            error: Some(format!("{error:#}")),
                            ..Default::default()
                        })
                        .collect(),
                };
                (
                    environment,
                    chunk
                        .into_iter()
                        .zip(documents)
                        .map(|((id, identity, _), doc)| (id, identity, doc))
                        .collect(),
                )
            })
            .await?;
            env = Some(returned);
            if job.cancel.is_cancelled() {
                break;
            }
            append_documents(version, &titles, documents).await?;
            done += count;
            job.phase(Phase::Index, "索引中，结果持续更新…", done, total, &label);
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    Ok(())
}

async fn append_documents(
    version: &Arc<Version>,
    titles: &Arc<BTreeMap<String, String>>,
    documents: Vec<(String, String, Document)>,
) -> Result<()> {
    let version = version.clone();
    let titles = titles.clone();
    crate::runtime::blocking(move || {
        let mut state = version.search.0.lock().unwrap();
        let Some(SearchData::Building(builder)) = state.data.as_mut() else {
            anyhow::bail!("搜索索引会话已退出");
        };
        for (id, identity, document) in documents {
            builder.add_document(id.clone(), identity, titles[&id].clone(), document)?;
        }
        Ok(())
    })
    .await?
}

fn story_title(story: &crate::catalog::Story) -> String {
    format!(
        "{} {} {} {}",
        story.label,
        story.id,
        story.subtitle.as_deref().unwrap_or_default(),
        story
            .record
            .as_ref()
            .map(|r| format!("{} {}", r.operator.name, r.operator.appellation))
            .unwrap_or_default()
    )
}

fn search(
    version: &Version,
    index: &Index,
    query: &Query,
    cancel: &tokio_util::sync::CancellationToken,
    partial: bool,
) -> Result<Value> {
    let words = query
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let hits = index.lookup(words.clone(), query.scope, cancel)?;
    let entries: BTreeMap<_, _> = index
        .entries()
        .iter()
        .enumerate()
        .map(|(n, entry)| (entry.id.as_str(), (n, entry)))
        .collect();
    let mut candidates = Vec::new();
    let mut total = 0usize;
    let mut failures = Vec::new();
    let mut match_counts = BTreeMap::<&str, usize>::new();
    let selected = |id: &str| query.ids.as_ref().is_none_or(|ids| ids.contains(id));
    let mut indexed = 0;
    let title_only = index::Hits {
        title: true,
        lines: Vec::new(),
    };
    for story in &version.base.catalog.stories {
        checkpoint(cancel)?;
        let entry = entries.get(story.id.as_str());
        if let Some((_, e)) = entry.filter(|(_, e)| e.error.is_none()) {
            if selected(&e.id) {
                indexed += 1;
            }
        } else if entry.is_some() || !partial {
            failures.push(json!({"id":story.id,"label":story.label,
                "error":entry.and_then(|(_, e)| e.error.as_deref()).unwrap_or("文本索引未准备完成")}));
        }
        let (number, found) = if let Some((number, _)) = entry {
            (Some(*number), &hits[*number])
        } else if query.scope == Scope::All
            && words
                .iter()
                .all(|word| story_title(story).to_lowercase().contains(word))
        {
            (None, &title_only)
        } else {
            continue;
        };
        let count = found.lines.len() + usize::from(found.title);
        if count == 0 {
            continue;
        }
        match_counts.insert(&story.id, count);
        if selected(&story.id) {
            total += count;
            candidates.push((&story.id, number, found));
        }
    }
    candidates.sort_by_key(|(_, _, found)| !found.title);
    let story_total = candidates.len();
    let mut groups = Vec::new();
    for (id, number, found) in candidates.into_iter().skip(query.offset).take(20) {
        checkpoint(cancel)?;
        let (script, lines) = if let Some(number) = number {
            let entry = &index.entries()[number];
            let page: Vec<_> = found
                .lines
                .iter()
                .skip(query.line_offset)
                .take(query.line_limit.clamp(1, 32))
                .copied()
                .collect();
            (
                if entry.error.is_none() {
                    Some(entry.script.clone())
                } else {
                    None
                },
                index.lines(number, &page)?,
            )
        } else {
            (None, Vec::new())
        };
        groups.push(json!({"id":id,"titleMatch":found.title,"script":script,"lineCount":found.lines.len(),"lines":lines}));
    }
    Ok(
        json!({"groups":groups,"total":total,"storyTotal":story_total,"offset":query.offset,
        "indexed":indexed,"failures":failures,"matches":match_counts}),
    )
}
