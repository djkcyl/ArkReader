//! Optional, version-bound recovery from the public PRTS package archive.
use crate::{
    artifacts, cache,
    model::Route,
    prts, resource_manifest,
    source::{Manifest, Source},
    unity::Unity,
};
use anyhow::{ensure, Context, Result};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, OnceCell};
use tokio_util::sync::CancellationToken;
mod catalog;
mod inventory;
mod metadata;
pub use inventory::Inventory;
pub(crate) mod text;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Lookup {
    Asset(String),
    Assets(Vec<String>),
    Bundle(String),
    Table(String),
    Suffix { prefix: String, suffix: String },
}
impl Lookup {
    pub fn label(&self) -> &str {
        match self {
            Self::Asset(s) | Self::Bundle(s) | Self::Table(s) => s,
            Self::Assets(names) => names.first().map_or("资源", String::as_str),
            Self::Suffix { suffix, .. } => suffix,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub version_id: u64,
    pub resource: String,
    pub route: Route,
    pub manifest: Manifest,
    pub dependencies: BTreeMap<String, Vec<String>>,
    pub routing_sha256: String,
}
impl Binding {
    pub async fn open(
        &self,
        data: &Path,
        job: &Arc<crate::progress::Progress>,
        online: bool,
    ) -> Result<(Unity, Vec<PathBuf>)> {
        let source = self
            .source(data, job.cancel.clone(), online)?
            .with_progress(job.clone());
        let names = std::iter::once(self.route.bundle.clone())
            .chain(
                self.manifest
                    .entries
                    .keys()
                    .filter(|n| *n != &self.route.bundle)
                    .cloned(),
            )
            .collect::<Vec<_>>();
        let paths = source.prefetch(&names, 4).await?;
        let originals = paths.clone();
        let inputs = names.into_iter().zip(paths).collect::<Vec<_>>();
        let cancel = job.cancel.clone();
        Ok((
            crate::runtime::blocking(move || Unity::open_named(&inputs, cancel)).await??,
            originals,
        ))
    }
    pub fn index(&self, current: &crate::model::Index) -> Arc<crate::model::Index> {
        Arc::new(crate::model::Index {
            format: current.format,
            generator: current.generator.clone(),
            source: self.manifest.clone(),
            routing: current.routing.clone(),
            routes: BTreeMap::new(),
            dependencies: self.dependencies.clone(),
            stories: BTreeMap::new(),
            summaries: BTreeMap::new(),
            media: BTreeMap::new(),
            variables: BTreeMap::new(),
            review: current.review.clone(),
            entries: current.entries.clone(),
        })
    }
    pub fn source(&self, data: &Path, cancel: CancellationToken, online: bool) -> Result<Source> {
        let mut manifest = self.manifest.clone();
        if !online {
            manifest.base_url.clear();
        }
        Source::new(
            data.join("cache/archives")
                .join(self.version_id.to_string()),
            manifest,
            cancel,
        )
    }
    pub fn provenance(&self) -> serde_json::Value {
        serde_json::json!({"kind":"prts-history","resource":self.resource,"version":self.manifest.version,
            "clientVersion":self.manifest.client_version,"archiveId":self.version_id,"bundle":self.route.bundle,
            "routingSha256":self.routing_sha256})
    }
    pub async fn text(
        &self,
        data: &Path,
        cancel: CancellationToken,
        online: bool,
    ) -> Result<Vec<u8>> {
        let mut route = self.route.clone();
        if route.name.is_none() && route.container.as_deref().is_none_or(|s| s.is_empty()) {
            route.name = self.resource.rsplit('/').next().map(str::to_owned);
        }
        crate::index::read_route(&self.source(data, cancel, online)?, &route).await
    }
}

struct Snapshot {
    version_id: u64,
    manifest: Manifest,
    routing: resource_manifest::Manifest,
    routing_sha256: String,
}
impl Snapshot {
    fn bind(&self, query: &Lookup) -> Result<Option<Binding>> {
        // Movies are raw publisher files and are not necessarily listed among
        // Unity bundles in the routing index.
        if let Lookup::Bundle(name) = query {
            if name.starts_with("raw/video/") {
                if let (Some(entry), Some(download)) = (
                    self.manifest.entries.get(name),
                    self.manifest.downloads.get(name),
                ) {
                    let mut manifest = self.manifest.clone();
                    manifest.entries = BTreeMap::from([(name.clone(), entry.clone())]);
                    manifest.downloads = BTreeMap::from([(name.clone(), download.clone())]);
                    return Ok(Some(Binding {
                        version_id: self.version_id,
                        resource: name.clone(),
                        route: Route {
                            bundle: name.clone(),
                            container: None,
                            name: None,
                        },
                        manifest,
                        dependencies: BTreeMap::new(),
                        routing_sha256: self.routing_sha256.clone(),
                    }));
                }
                return Ok(None);
            }
        }
        let found = match query {
            Lookup::Bundle(name) => self
                .routing
                .bundles
                .iter()
                .position(|b| &b.name == name)
                .map(|i| (name.clone(), i, None, None)),
            Lookup::Asset(name) => self
                .routing
                .assets
                .iter()
                .find(|a| a.asset_name.eq_ignore_ascii_case(name))
                .map(|a| {
                    (
                        a.asset_name.clone(),
                        a.bundle_index,
                        a.path.clone(),
                        a.name.clone(),
                    )
                }),
            Lookup::Assets(names) => names
                .iter()
                .find_map(|name| {
                    self.routing
                        .assets
                        .iter()
                        .find(|a| a.asset_name.eq_ignore_ascii_case(name))
                })
                .map(|a| {
                    (
                        a.asset_name.clone(),
                        a.bundle_index,
                        a.path.clone(),
                        a.name.clone(),
                    )
                }),
            Lookup::Table(name) => {
                let rows = self
                    .routing
                    .assets
                    .iter()
                    .filter(|a| {
                        a.asset_name
                            .strip_prefix("gamedata/excel/")
                            .is_some_and(|s| crate::index::table_name(s, name))
                    })
                    .collect::<Vec<_>>();
                ensure!(rows.len() <= 1, "Historical table is ambiguous: {name}");
                rows.first().map(|a| {
                    (
                        a.asset_name.clone(),
                        a.bundle_index,
                        a.path.clone(),
                        a.name.clone(),
                    )
                })
            }
            Lookup::Suffix { prefix, suffix } => {
                let rows = self
                    .routing
                    .assets
                    .iter()
                    .filter(|a| a.asset_name.starts_with(prefix) && a.asset_name.ends_with(suffix))
                    .collect::<Vec<_>>();
                ensure!(
                    rows.len() <= 1,
                    "Ambiguous historical resource: {}",
                    query.label()
                );
                rows.first().map(|a| {
                    (
                        a.asset_name.clone(),
                        a.bundle_index,
                        a.path.clone(),
                        a.name.clone(),
                    )
                })
            }
        };
        let Some((resource, root, container, name)) = found else {
            return Ok(None);
        };
        let mut pending = vec![root];
        let mut selected = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if selected.insert(i) {
                pending.extend(&self.routing.bundles[i].all_dependencies);
            }
        }
        let mut manifest = self.manifest.clone();
        manifest.entries.clear();
        manifest.downloads.clear();
        let mut dependencies = BTreeMap::new();
        for i in selected {
            let bundle = &self.routing.bundles[i];
            let entry = self
                .manifest
                .entries
                .get(&bundle.name)
                .context("Historical dependency is absent from publisher manifest")?;
            let Some(download) = self.manifest.downloads.get(&bundle.name) else {
                return Ok(None);
            };
            manifest.entries.insert(bundle.name.clone(), entry.clone());
            manifest
                .downloads
                .insert(bundle.name.clone(), download.clone());
            dependencies.insert(
                bundle.name.clone(),
                bundle
                    .all_dependencies
                    .iter()
                    .map(|&i| self.routing.bundles[i].name.clone())
                    .collect(),
            );
        }
        Ok(Some(Binding {
            version_id: self.version_id,
            resource,
            route: Route {
                bundle: self.routing.bundles[root].name.clone(),
                container,
                name,
            },
            manifest,
            dependencies,
            routing_sha256: self.routing_sha256.clone(),
        }))
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedBinding {
    versions: BTreeSet<u64>,
    binding: Option<Binding>,
    complete: bool,
}

#[derive(Serialize, Deserialize)]
struct EmbeddedBindings {
    bindings: BTreeMap<String, CachedBinding>,
    exact: BTreeMap<String, Option<Binding>>,
}
static EMBEDDED: std::sync::LazyLock<EmbeddedBindings> = std::sync::LazyLock::new(|| {
    seed(include_bytes!("../assets/historical-bindings.json.gz"))
        .expect("Verified historical resource metadata")
});

fn newer(version: &prts::Version, binding: &Binding) -> bool {
    (
        version
            .res_version
            .get(..17)
            .unwrap_or(&version.res_version),
        version.id,
    ) > (
        binding
            .manifest
            .version
            .get(..17)
            .unwrap_or(&binding.manifest.version),
        binding.version_id,
    )
}
#[derive(Serialize, Deserialize)]
struct Receipt<T> {
    sha256: String,
    value: T,
}
fn read<T: serde::de::DeserializeOwned + Serialize>(path: &Path) -> Option<T> {
    decode(&fs::read(path).ok()?)
}
fn decode<T: serde::de::DeserializeOwned + Serialize>(bytes: &[u8]) -> Option<T> {
    let r: Receipt<T> = serde_json::from_slice(bytes).ok()?;
    (artifacts::fingerprint(&r.value).ok()? == r.sha256).then_some(r.value)
}
fn seed<T: serde::de::DeserializeOwned + Serialize>(bytes: &[u8]) -> Option<T> {
    use std::io::Read;
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(32 * 1024 * 1024)
        .read_to_end(&mut raw)
        .ok()?;
    decode(&raw)
}
fn write<T: Serialize>(path: &Path, value: T) -> Result<()> {
    cache::write_json(
        path,
        &Receipt {
            sha256: artifacts::fingerprint(&value)?,
            value,
        },
    )
}

pub struct Archive {
    data: PathBuf,
    runtime: PathBuf,
    online: bool,
    versions: OnceCell<Vec<prts::Version>>,
    search: Mutex<()>,
    snapshots: Mutex<BTreeMap<u64, Arc<Snapshot>>>,
    protected: std::sync::Mutex<BTreeSet<String>>,
    notice: std::sync::Mutex<Option<String>>,
}
impl Archive {
    pub fn new(data: PathBuf, runtime: PathBuf, online: bool) -> Arc<Self> {
        Arc::new(Self {
            data,
            runtime,
            online,
            versions: OnceCell::new(),
            search: Mutex::new(()),
            snapshots: Mutex::new(BTreeMap::new()),
            protected: std::sync::Mutex::new(BTreeSet::new()),
            notice: std::sync::Mutex::new(None),
        })
    }
    async fn versions(&self, cancel: &CancellationToken) -> Result<&Vec<prts::Version>> {
        self.versions
            .get_or_try_init(|| async {
                let file = self.data.join("archives/versions.json");
                let mut versions = if self.online {
                    match prts::versions(Duration::from_secs(20), cancel).await {
                        Ok(v) => {
                            write(&file, v.clone())?;
                            v
                        }
                        Err(error) => {
                            crate::error::checkpoint(cancel)?;
                            let saved = read(&file).ok_or(error)?;
                            *self.notice.lock().unwrap() =
                                Some("暂时无法检查历史归档更新，正在使用已缓存的归档信息。".into());
                            saved
                        }
                    }
                } else {
                    read(&file).context("尚未缓存历史归档目录，请联网后开启历史补齐。")?
                };
                versions.retain(|v| v.is_ready);
                versions.sort_by(|a, b| {
                    b.res_version
                        .get(..17)
                        .unwrap_or(&b.res_version)
                        .cmp(a.res_version.get(..17).unwrap_or(&a.res_version))
                        .then(b.id.cmp(&a.id))
                });
                ensure!(!versions.is_empty(), "PRTS 尚无可用历史归档");
                Ok(versions)
            })
            .await
    }
    async fn snapshot(
        &self,
        version: &prts::Version,
        cancel: &CancellationToken,
    ) -> Result<Arc<Snapshot>> {
        {
            let snapshots = self.snapshots.lock().await;
            if let Some(saved) = snapshots.get(&version.id) {
                return Ok(saved.clone());
            }
        }
        ensure!(self.online, "历史索引尚未缓存，请联网后重试。");
        let manifest = prts::snapshot(version, Duration::from_secs(30), cancel)
            .await?
            .normalize_bundle_names()?;
        fs::create_dir_all(&self.runtime)?;
        // These are publisher metadata packages, not decoded media. Unneeded
        // scan inputs disappear as soon as their routing/dependencies are read.
        let temporary = tempfile::Builder::new()
            .prefix("archive-index-")
            .tempdir_in(&self.runtime)?;
        let source = Source::new(
            temporary.path().to_owned(),
            manifest.clone(),
            cancel.clone(),
        )?;
        let modern = manifest
            .entries
            .keys()
            .filter(|s| s.ends_with(".idx"))
            .cloned()
            .collect::<Vec<_>>();
        let (mut routing, identity) = if modern.len() == 1 {
            let path = source.bundle(&modern[0]).await?;
            let raw = fs::read(path)?;
            let identity = artifacts::fingerprint(&raw)?;
            (
                crate::runtime::blocking(move || resource_manifest::parse(&raw)).await??,
                identity,
            )
        } else {
            ensure!(modern.is_empty(), "Historical routing index is ambiguous");
            let paths = source
                .prefetch(&["torappu_index.ab".into(), "torappu.ab".into()], 2)
                .await?;
            let identity = artifacts::fingerprint(&(
                manifest.entries.get("torappu_index.ab"),
                manifest.entries.get("torappu.ab"),
            ))?;
            let cancellation = cancel.clone();
            let routing = crate::runtime::blocking(move || {
                let index = Unity::open(&[paths[0].clone()], cancellation.clone())?;
                let dependencies = Unity::open(&[paths[1].clone()], cancellation)?;
                resource_manifest::legacy(&index, &dependencies)
            })
            .await??;
            (routing, identity)
        };
        for bundle in &mut routing.bundles {
            bundle.name = crate::source::logical_bundle_name(&bundle.name);
        }
        let snapshot = Arc::new(Snapshot {
            version_id: version.id,
            manifest,
            routing,
            routing_sha256: identity,
        });
        let mut snapshots = self.snapshots.lock().await;
        if snapshots.len() >= 4 {
            snapshots.clear();
        }
        snapshots.insert(version.id, snapshot.clone());
        Ok(snapshot)
    }
    fn record_path(&self, query: &Lookup) -> Result<PathBuf> {
        Ok(self
            .data
            .join("archives/bindings")
            .join(format!("{}.json", artifacts::fingerprint(query)?)))
    }
    pub fn cached(&self, query: &Lookup) -> Result<Option<Binding>> {
        Ok(self.cached_record(query)?.and_then(|r| r.binding))
    }
    fn cached_record(&self, query: &Lookup) -> Result<Option<CachedBinding>> {
        let path = self.record_path(query)?;
        Ok(read(&path).or_else(|| EMBEDDED.bindings.get(path.file_stem()?.to_str()?).cloned()))
    }
    pub fn revision(&self) -> String {
        self.versions
            .get()
            .map(|rows| {
                artifacts::fingerprint(
                    &rows
                        .iter()
                        .map(|v| (v.id, &v.res_version, &v.client_version))
                        .collect::<Vec<_>>(),
                )
                .expect("Serializable archive versions")
            })
            .unwrap_or_default()
    }
    pub fn protected_files(&self) -> BTreeSet<String> {
        self.protected.lock().unwrap().clone()
    }
    pub fn notice(&self) -> Option<String> {
        self.notice.lock().unwrap().clone()
    }
    pub async fn release_scan(&self) {
        self.snapshots.lock().await.clear();
    }
    pub fn protect(&self, paths: &[PathBuf]) -> Result<()> {
        let mut protected = self.protected.lock().unwrap();
        for path in paths {
            protected.insert(
                path.strip_prefix(&self.data)?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
        Ok(())
    }
    async fn may_contain(
        &self,
        version: &prts::Version,
        queries: &[Lookup],
        cancel: &CancellationToken,
    ) -> Result<bool> {
        if version.asset_mapping_status != "ready" {
            return Ok(true);
        }
        if queries.len() > 8 {
            return Ok(true);
        }
        // Asset-name search cannot establish the absence of a bundle (notably
        // raw movie packages and generated character objects).
        if queries.iter().any(|q| matches!(q, Lookup::Bundle(_))) {
            return Ok(true);
        }
        if queries.iter().any(|q| matches!(q, Lookup::Assets(_))) {
            return Ok(true);
        }
        let fragments = queries
            .iter()
            .map(|q| match q {
                Lookup::Asset(name) if name.starts_with("gamedata/story/activities/") => {
                    name.split('/').nth(3).unwrap_or(name).to_owned()
                }
                Lookup::Asset(name) => name.clone(),
                Lookup::Assets(_) => unreachable!(),
                Lookup::Table(name) => format!("gamedata/excel/{name}"),
                Lookup::Bundle(name) => name.trim_end_matches(".ab").to_owned(),
                Lookup::Suffix { suffix, .. } => suffix.trim_start_matches('/').to_owned(),
            })
            .collect::<BTreeSet<_>>();
        let client = crate::source::client()?;
        let mut requests = stream::iter(fragments.into_iter().map(|fragment| {
            let client = client.clone();
            let cancel = cancel.clone();
            let id = version.id;
            async move {
                let mut url =
                    crate::source::https(&format!("{}/api/v1/manifest/{id}/search", prts::BASE))?;
                url.query_pairs_mut().append_pair("q", &fragment);
                let value =
                    crate::source::json(&client, url, Duration::from_secs(15), &cancel).await?;
                Ok::<_, anyhow::Error>(
                    !value
                        .as_array()
                        .context("Invalid archive search response")?
                        .is_empty(),
                )
            }
        }))
        .buffer_unordered(4);
        while let Some(value) = requests.next().await {
            crate::error::checkpoint(cancel)?;
            // A failed/incomplete search is never treated as proof of absence.
            if value.unwrap_or(true) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub async fn find_many(
        &self,
        queries: &BTreeSet<Lookup>,
        cancel: &CancellationToken,
        progress: impl Fn(usize, usize, &str),
    ) -> Result<BTreeMap<Lookup, Binding>> {
        let result = self
            .find_many_inner(queries, None, false, cancel, progress)
            .await;
        self.release_scan().await;
        result
    }
    pub(crate) async fn find_many_cached_or_online(
        &self,
        queries: &BTreeSet<Lookup>,
        exclude_res_version: Option<&str>,
        keep_snapshots: bool,
        cancel: &CancellationToken,
        progress: impl Fn(usize, usize, &str),
    ) -> Result<BTreeMap<Lookup, Binding>> {
        let result = self
            .find_many_inner(queries, exclude_res_version, true, cancel, progress)
            .await;
        if !keep_snapshots {
            self.release_scan().await;
        }
        result
    }
    async fn find_many_inner(
        &self,
        queries: &BTreeSet<Lookup>,
        exclude_res_version: Option<&str>,
        prefer_cached: bool,
        cancel: &CancellationToken,
        progress: impl Fn(usize, usize, &str),
    ) -> Result<BTreeMap<Lookup, Binding>> {
        let _search = self.search.lock().await;
        let mut result = BTreeMap::new();
        let mut pending = BTreeMap::new();
        for query in queries {
            let saved = self.cached_record(query)?;
            // A verified historical binding already pins a playable archive version.
            // Avoid re-downloading 36 MB routing manifests on every future hotfix.
            if let Some(saved) = saved.as_ref().filter(|r| {
                !self.online || (r.complete && r.binding.is_some()) || (prefer_cached && r.complete)
            }) {
                if let Some(binding) = &saved.binding {
                    result.insert(query.clone(), binding.clone());
                }
                continue;
            }
            if !self.online {
                continue;
            }
            pending.insert(query.clone(), saved);
        }
        if pending.is_empty() {
            return Ok(result);
        }
        let versions = self.versions(cancel).await?;
        let version_ids = versions.iter().map(|v| v.id).collect::<BTreeSet<_>>();
        pending.retain(|query, saved| {
            if let Some(r) = saved
                .as_ref()
                .filter(|r| r.complete && r.versions == version_ids)
            {
                if let Some(binding) = &r.binding {
                    result.insert(query.clone(), binding.clone());
                }
                return false;
            }
            true
        });
        if pending.is_empty() {
            return Ok(result);
        }
        // Raw package history can exclude versions without opening their full
        // Unity indexes. Successful candidates are still bound and verified
        // against that version's publisher manifest and dependency graph.
        let mut bundle_versions = BTreeMap::new();
        let requests = pending
            .keys()
            .filter_map(|q| match q {
                Lookup::Bundle(name) => Some((q.clone(), name.clone())),
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut requests = stream::iter(requests.into_iter().map(|(query, name)| async move {
            let rows = prts::bundles(name.trim_end_matches(".ab"), None, cancel).await;
            (query, name, rows)
        }))
        .buffer_unordered(4);
        while let Some((query, name, rows)) = requests.next().await {
            crate::error::checkpoint(cancel)?;
            if let Ok(rows) = rows {
                bundle_versions.insert(
                    query,
                    rows.into_iter()
                        .filter(|row| {
                            row.version_is_ready
                                && crate::source::logical_bundle_name(&row.path) == name
                        })
                        .map(|row| row.version_id)
                        .collect::<BTreeSet<_>>(),
                );
            }
        }
        for (n, version) in versions.iter().enumerate() {
            crate::error::checkpoint(cancel)?;
            if pending.is_empty() {
                break;
            }
            if exclude_res_version.is_some_and(|v| v == version.res_version) {
                for saved in pending.values_mut() {
                    let mut checked = saved
                        .as_ref()
                        .map(|r| r.versions.clone())
                        .unwrap_or_default();
                    checked.insert(version.id);
                    *saved = Some(CachedBinding {
                        versions: checked,
                        binding: saved.as_ref().and_then(|r| r.binding.clone()),
                        complete: false,
                    });
                }
                continue;
            }
            let eligible = pending
                .iter()
                .filter(|(q, _)| {
                    bundle_versions
                        .get(*q)
                        .is_none_or(|ids| ids.contains(&version.id))
                })
                .filter(|(_, saved)| {
                    saved.as_ref().is_none_or(|r| {
                        !r.versions.contains(&version.id)
                            && r.binding
                                .as_ref()
                                .is_none_or(|binding| newer(version, binding))
                    })
                })
                .map(|(q, _)| q.clone())
                .collect::<Vec<_>>();
            if eligible.is_empty() {
                continue;
            }
            progress(n, versions.len(), &version.res_version);
            let snapshot = if self.may_contain(version, &eligible, cancel).await? {
                Some(self.snapshot(version, cancel).await?)
            } else {
                None
            };
            for query in eligible {
                if let Some(binding) = snapshot
                    .as_ref()
                    .map(|s| s.bind(&query))
                    .transpose()?
                    .flatten()
                {
                    write(
                        &self.record_path(&query)?,
                        CachedBinding {
                            versions: version_ids.clone(),
                            binding: Some(binding.clone()),
                            complete: true,
                        },
                    )?;
                    result.insert(query.clone(), binding);
                    pending.remove(&query);
                } else {
                    let previous = pending.get(&query).and_then(|r| r.as_ref());
                    let mut checked = previous.map(|r| r.versions.clone()).unwrap_or_default();
                    checked.insert(version.id);
                    let saved = CachedBinding {
                        versions: checked,
                        binding: previous.and_then(|r| r.binding.clone()),
                        complete: false,
                    };
                    pending.insert(query, Some(saved));
                }
            }
        }
        for (query, saved) in pending {
            let binding = saved.and_then(|r| r.binding);
            if let Some(binding) = &binding {
                result.insert(query.clone(), binding.clone());
            }
            write(
                &self.record_path(&query)?,
                CachedBinding {
                    versions: version_ids.clone(),
                    binding,
                    complete: true,
                },
            )?;
        }
        Ok(result)
    }
    pub async fn find_at(
        &self,
        version_id: u64,
        query: &Lookup,
        cancel: &CancellationToken,
    ) -> Result<Option<Binding>> {
        let path = self.data.join("archives/exact").join(format!(
            "{}.json",
            artifacts::fingerprint(&(version_id, query))?
        ));
        if let Some(saved) = read::<Option<Binding>>(&path)
            .or_else(|| EMBEDDED.exact.get(path.file_stem()?.to_str()?).cloned())
        {
            return Ok(saved);
        }
        let versions = self.versions(cancel).await?;
        let version = versions
            .iter()
            .find(|v| v.id == version_id)
            .context("历史资源版本尚未归档完成")?;
        let binding = self.snapshot(version, cancel).await?.bind(query)?;
        write(&path, binding.clone())?;
        self.release_scan().await;
        Ok(binding)
    }
}
