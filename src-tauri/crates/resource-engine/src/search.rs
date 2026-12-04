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
pub struct Cache(Mutex<Option<(Instant, Arc<Index>)>>);
impl Cache {
    pub fn release_idle(&self) {
        let mut cache = self.0.lock().unwrap();
        if cache
            .as_ref()
            .is_some_and(|(time, _)| time.elapsed() >= Duration::from_secs(120))
        {
            *cache = None;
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
    pub async fn start_search(self: &Arc<Self>, query: Query) -> Result<Arc<Progress>> {
        ensure!(
            !query.query.trim().is_empty() && query.query.chars().count() <= 256,
            "请输入 1～256 个字符的搜索内容。"
        );
        let version = self.current().await?;
        let job = self.jobs.create(Kind::Search, false)?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            let cached = version
                .search
                .0
                .lock()
                .unwrap()
                .as_ref()
                .map(|(_, data)| data.clone());
            let corpus = match cached {
                Some(data) if !query.retry => data,
                _ => {
                    // A cancelled retry can still publish a partial checkpoint. Never
                    // leave old block offsets cached against the replacement file.
                    version.search.0.lock().unwrap().take();
                    Arc::new(build(&engine, &version, &progress).await?)
                }
            };
            checkpoint(&progress.cancel)?;
            let used = Instant::now();
            *version.search.0.lock().unwrap() = Some((used, corpus.clone()));
            let weak = Arc::downgrade(&version);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(120)).await;
                if let Some(version) = weak.upgrade() {
                    let mut cache = version.search.0.lock().unwrap();
                    if cache.as_ref().is_some_and(|(time, _)| *time == used) {
                        *cache = None;
                    }
                }
            });
            let cancel = progress.cancel.clone();
            crate::runtime::blocking(move || search(&version, &corpus, &query, &cancel)).await?
        });
        Ok(job)
    }
}

async fn build(engine: &Engine, version: &Version, job: &Arc<Progress>) -> Result<Index> {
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
    for (_, bundle) in bundles {
        if job.cancel.is_cancelled() {
            break;
        }
        job.phase(
            Phase::Index,
            "准备正文与发言人索引…",
            done,
            total,
            &bundle.rows[0].0,
        );
        let rows = bundle.rows;
        let loaded: Result<_> = async {
            let path = bundle.source.bundle(&rows[0].2.bundle).await?;
            let cancel = job.cancel.clone();
            let routes: Vec<_> = rows.iter().map(|r| r.2.clone()).collect();
            let mut env = crate::runtime::blocking(move || Unity::open(&[path], cancel)).await??;
            let mut results = Vec::new();
            // Yield between bounded batches, including on the single-threaded Web engine.
            for chunk in routes.chunks(16) {
                if job.cancel.is_cancelled() {
                    break;
                }
                job.phase(
                    Phase::Index,
                    "准备正文与发言人索引…",
                    done + results.len(),
                    total,
                    &chunk[0].bundle,
                );
                let chunk = chunk.to_vec();
                let variables = bundle.variables.clone();
                let cancel = job.cancel.clone();
                let (returned, result) = crate::runtime::blocking(move || {
                    let result = (|| -> Result<Vec<Document>> {
                        let texts: Vec<Result<String>> = chunk
                            .iter()
                            .map(|route| {
                                let ids: Vec<_> = env
                                    .routed_objects(route)?
                                    .into_iter()
                                    .filter(|&id| env.object(id).is_ok_and(|o| o.class_id() == 49))
                                    .collect();
                                ensure!(ids.len() == 1, "剧情文本对象缺失或不唯一");
                                Ok(String::from_utf8(
                                    env.object(ids[0])?.read_text_bytes(128 * 1024 * 1024)?,
                                )?)
                            })
                            .collect();
                        let valid: Vec<_> = texts
                            .iter()
                            .filter_map(|s| s.as_ref().ok().cloned())
                            .collect();
                        let mut parsed = Analyzer::search(&valid, &variables, &cancel)?.into_iter();
                        let mut documents = Vec::new();
                        for text in texts {
                            documents.push(match text {
                                Ok(_) => parsed.next().context("搜索解析结果不完整")?,
                                Err(e) => Document {
                                    error: Some(e.to_string()),
                                    ..Default::default()
                                },
                            });
                        }
                        Ok(documents)
                    })();
                    (env, result)
                })
                .await?;
                env = returned;
                match result {
                    Err(_) if job.cancel.is_cancelled() => break,
                    result => {
                        for document in result? {
                            results.push(Entry::new(String::new(), document)?);
                        }
                    }
                }
                // A real timer gives the worker's HTTP/cancellation callbacks a turn.
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            Ok(results)
        }
        .await;
        match loaded {
            Ok(documents) => {
                for ((id, identity, _), mut entry) in rows.into_iter().zip(documents) {
                    entry.identity = identity;
                    corpus.entries.insert(id, entry);
                    done += 1;
                }
            }
            Err(error) => {
                if job.cancel.is_cancelled() {
                    break;
                }
                for (id, identity, _) in rows {
                    corpus.entries.insert(
                        id,
                        Entry::new(
                            identity,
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
    }
    for story in &version.base.catalog.stories {
        if let Some(entry) = corpus.entries.get_mut(&story.id) {
            let title = story_title(story).to_lowercase();
            corpus.changed |= entry.title != title;
            entry.title = title;
        }
    }
    if !corpus.changed {
        checkpoint(&job.cancel)?;
        // Drop the temporary references before moving the loaded index into the cache.
        corpus.entries.clear();
        return Arc::try_unwrap(corpus.saved.unwrap())
            .map_err(|_| anyhow::anyhow!("搜索索引仍在使用"));
    }
    let mut builder = index::Builder::new(&path, corpus.revision)?;
    let count = corpus.entries.len();
    let mut written = 0;
    let mut pending = corpus.entries.into_iter();
    loop {
        let batch: Vec<_> = pending.by_ref().take(16).collect();
        if batch.is_empty() {
            break;
        }
        job.phase(Phase::Index, "建立倒排索引…", written, count, &batch[0].0);
        let cancel = job.cancel.clone();
        let (returned, added) = crate::runtime::blocking(move || {
            let mut added = 0;
            for (id, entry) in batch {
                builder.add(id, entry.identity, entry.title, &entry.document.bytes()?)?;
                added += 1;
                if cancel.is_cancelled() {
                    break;
                }
            }
            Ok::<_, anyhow::Error>((builder, added))
        })
        .await??;
        builder = returned;
        written += added;
        // Bounded batches keep cancellation responsive without scheduling two
        // Worker turns per story (thousands of timer delays on a full catalogue).
        #[cfg(target_os = "emscripten")]
        tokio::time::sleep(Duration::from_millis(1)).await;
        if job.cancel.is_cancelled() {
            // Keep an existing index intact; on a first build, save only completed
            // entries instead of making cancellation finish the whole corpus.
            if corpus.saved.is_some() {
                checkpoint(&job.cancel)?;
            }
            break;
        }
    }
    job.phase(Phase::Index, "保存倒排索引…", written, count, "");
    drop(corpus.saved);
    let index = crate::runtime::blocking(move || builder.finish(&path)).await??;
    checkpoint(&job.cancel)?;
    Ok(index)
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
) -> Result<Value> {
    let hits = index.lookup(
        query
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect(),
        query.scope,
        cancel,
    )?;
    let entries: BTreeMap<_, _> = index
        .entries()
        .iter()
        .enumerate()
        .map(|(n, e)| (e.id.as_str(), (n, e)))
        .collect();
    let mut candidates = Vec::new();
    let mut total = 0usize;
    let mut failures = Vec::new();
    let mut match_counts = BTreeMap::<&str, usize>::new();
    let selected = |id: &str| query.ids.as_ref().is_none_or(|ids| ids.contains(id));
    let mut indexed = 0;
    // This walks only the small catalogue, never the corpus text. Facets stay global.
    for story in &version.base.catalog.stories {
        checkpoint(cancel)?;
        let entry = entries.get(story.id.as_str());
        if let Some((_, e)) = entry.filter(|(_, e)| e.error.is_none()) {
            if selected(&e.id) {
                indexed += 1;
            }
        } else {
            failures.push(json!({"id":story.id,"label":story.label,
                "error":entry.and_then(|(_,e)|e.error.as_deref()).unwrap_or("文本索引未准备完成")}));
        }
        let Some((number, entry)) = entry else {
            continue;
        };
        let found = &hits[*number];
        let count = found.lines.len() + usize::from(found.title);
        if count == 0 {
            continue;
        }
        match_counts.insert(&entry.id, count);
        if selected(&story.id) {
            total += count;
            candidates.push((*number, found));
        }
    }
    candidates.sort_by_key(|(_, found)| !found.title);
    let story_total = candidates.len();
    let mut groups = Vec::new();
    for (number, found) in candidates.into_iter().skip(query.offset).take(20) {
        checkpoint(cancel)?;
        let entry = &index.entries()[number];
        let page: Vec<_> = found
            .lines
            .iter()
            .skip(query.line_offset)
            .take(query.line_limit.clamp(1, 32))
            .copied()
            .collect();
        let lines = index.lines(number, &page)?;
        groups.push(json!({"id":entry.id,"titleMatch":found.title,"script":if entry.error.is_none(){Some(&entry.script)}else{None},"lineCount":found.lines.len(),"lines":lines}));
    }
    Ok(
        json!({"groups":groups,"total":total,"storyTotal":story_total,"offset":query.offset,"indexed":indexed,"failures":failures,"matches":match_counts}),
    )
}
