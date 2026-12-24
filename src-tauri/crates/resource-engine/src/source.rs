use crate::cache::resource_path;
use crate::net::Client;
use crate::progress::{Observer, Progress, TransferState};
use crate::{
    cache::Cache,
    error::{checkpoint, Error},
};
use anyhow::{ensure, Context, Result};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    sync::{Mutex as AsyncMutex, Semaphore},
};
use tokio_util::sync::CancellationToken;

const NETWORK_URL: &str = "https://ak-conf.hypergryph.com/config/prod/official/network_config";
const RESOURCE_PLATFORM: &str = "Android";
pub(crate) const BUNDLE_CACHE: &str = "bundles";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    Android,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    #[default]
    Official,
    Prts,
}
impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Official => "官方",
            Self::Prts => "PRTS",
        }
    }
    fn is_official(&self) -> bool {
        *self == Self::Official
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    pub url: String,
    // PRTS addresses the extracted bundle, while the HTTP body is its ZIP archive.
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub md5: String,
    pub ab_size: u64,
    pub total_size: u64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Entry {
    pub fn content_identity(&self) -> Value {
        if let Some(md5) = self.full_md5() {
            serde_json::json!({"name":self.name,"md5":md5.to_ascii_lowercase(),"size":self.ab_size})
        } else {
            // Short publisher tags require the same complete metadata as the download receipt.
            serde_json::json!(self)
        }
    }
    pub fn full_md5(&self) -> Option<&str> {
        (self.md5.len() == 32 && self.md5.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(self.md5.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub platform: Platform,
    #[serde(default, skip_serializing_if = "Origin::is_official")]
    pub origin: Origin,
    pub version: String,
    pub client_version: String,
    pub base_url: String,
    pub entries: BTreeMap<String, Entry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub downloads: BTreeMap<String, Download>,
}

/// New manifests publish `name.<tag>.ab`; references keep a logical bundle
/// identity. The physical Entry.name is retained for download/cache verification.
pub fn logical_bundle_name(name: &str) -> String {
    if let Some(stem) = name.strip_suffix(".ab") {
        if let Some((base, tag)) = stem.rsplit_once('.') {
            if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_hexdigit()) {
                return format!("{base}.ab");
            }
        }
    }
    name.into()
}
impl Manifest {
    pub fn normalize_bundle_names(mut self) -> Result<Self> {
        let mut entries = BTreeMap::new();
        for entry in self.entries.into_values() {
            let key = logical_bundle_name(&entry.name);
            ensure!(
                entries.insert(key.clone(), entry).is_none(),
                "Ambiguous resource bundle: {key}"
            );
        }
        self.entries = entries;
        let mut downloads = BTreeMap::new();
        for (name, download) in self.downloads {
            let key = logical_bundle_name(&name);
            ensure!(
                downloads.insert(key.clone(), download).is_none(),
                "Ambiguous archive: {key}"
            );
        }
        self.downloads = downloads;
        Ok(self)
    }
}

#[cfg(test)]
#[path = "../tests/unit/bundle-cache.rs"]
mod bundle_names_test;

#[derive(Clone)]
pub struct Source {
    pub cache: Arc<Cache>,
    pub manifest: Arc<Manifest>,
    client: Client,
    cancelled: CancellationToken,
    slots: Arc<Semaphore>,
    observer: Option<Arc<dyn Observer>>,
}

pub(crate) fn path_lock(path: &Path) -> Result<Arc<AsyncMutex<()>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("Resource lock registry unavailable"))?;
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(path).and_then(Weak::upgrade) {
        return Ok(lock);
    }
    let lock = Arc::new(AsyncMutex::new(()));
    locks.insert(path.to_owned(), Arc::downgrade(&lock));
    Ok(lock)
}

pub fn https(url: &str) -> Result<crate::net::Url> {
    let parsed = crate::net::Url::parse(url)?;
    ensure!(
        parsed.scheme() == "https"
            && parsed.host_str().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none(),
        "Invalid official resource URL"
    );
    Ok(parsed)
}

#[cfg(not(target_os = "emscripten"))]
pub(crate) fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("ArkReader/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 6 && attempt.url().scheme() == "https" {
                attempt.follow()
            } else {
                attempt.error("Unsafe resource redirect")
            }
        }))
        .build()?)
}

#[cfg(target_os = "emscripten")]
pub(crate) fn client() -> Result<Client> {
    Ok(Client::new())
}

pub(crate) const DOWNLOAD_ATTEMPTS: usize = 3;

pub(crate) fn retryable_transfer_error(error: &anyhow::Error) -> bool {
    if error.downcast_ref::<Error>().is_some() {
        return false;
    }
    if error.downcast_ref::<std::io::Error>().is_some()
        || error.downcast_ref::<serde_json::Error>().is_some()
    {
        return false;
    }
    #[cfg(not(target_os = "emscripten"))]
    if let Some(http) = error.downcast_ref::<reqwest::Error>() {
        if let Some(status) = http.status() {
            return status.is_server_error()
                || status == reqwest::StatusCode::REQUEST_TIMEOUT
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS;
        }
        return true;
    }
    let text = format!("{error:#}");
    if let Some(rest) = text.split("资源请求失败：HTTP ").nth(1) {
        if let Some(code) = rest.get(..3).and_then(|s| s.parse::<u16>().ok()) {
            return code >= 500 || code == 408 || code == 429;
        }
    }
    true
}

pub(crate) async fn retry_delay(attempt: usize, cancel: &CancellationToken) -> Result<()> {
    let delay = Duration::from_millis(250 * (1u64 << attempt.min(3)));
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(Error::Cancelled.into()),
        _ = tokio::time::sleep(delay) => Ok(()),
    }
}

pub(crate) async fn json(
    client: &Client,
    url: crate::net::Url,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Value> {
    let mut last_error = None;
    for attempt in 0..DOWNLOAD_ATTEMPTS {
        let result: Result<Value> = tokio::select! {biased;
            _=cancel.cancelled()=>Err(Error::Cancelled.into()),
            result=async {client.get(url.clone()).timeout(timeout).send().await?.error_for_status()?.json().await.context("无法读取资源清单。") }=>result,
        };
        match result {
            Ok(value) => return Ok(value),
            Err(error) => {
                if attempt + 1 >= DOWNLOAD_ATTEMPTS || !retryable_transfer_error(&error) {
                    return Err(error);
                }
                last_error = Some(error);
                retry_delay(attempt, cancel).await?;
            }
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("无法读取资源清单。")))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceVersion {
    pub resource_version: String,
    pub client_version: String,
}

pub async fn official_version(
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<ResourceVersion> {
    Ok(discover_official(timeout, cancel).await?.0)
}

async fn discover_official(
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<(ResourceVersion, String)> {
    let client = client()?;
    let response = json(&client, https(NETWORK_URL)?, timeout, cancel).await?;
    let config: Value = serde_json::from_str(
        response["content"]
            .as_str()
            .context("Missing official network configuration")?,
    )?;
    let network = &config["configs"][config["funcVer"]
        .as_str()
        .context("Missing official network version")?]["network"];
    let version_url = network["hv"]
        .as_str()
        .context("Missing official version endpoint")?
        .replace("{}", RESOURCE_PLATFORM)
        .replace("{0}", RESOURCE_PLATFORM);
    let version = json(&client, https(&version_url)?, timeout, cancel).await?;
    let resource = version["resVersion"]
        .as_str()
        .context("Missing official resource version")?;
    ensure!(
        resource_path(resource)?.components().count() == 1,
        "Invalid official resource version"
    );
    let base = format!(
        "{}/{}/assets/{resource}/",
        network["hu"]
            .as_str()
            .context("Missing official resource endpoint")?
            .trim_end_matches('/'),
        RESOURCE_PLATFORM
    );
    Ok((
        ResourceVersion {
            resource_version: resource.into(),
            client_version: version["clientVersion"]
                .as_str()
                .context("Missing official client version")?
                .into(),
        },
        base,
    ))
}

pub async fn official(
    timeout: Duration,
    cancel: &CancellationToken,
    cached: Option<&Manifest>,
) -> Result<Manifest> {
    let (version, base) = discover_official(timeout, cancel).await?;
    // The version endpoint still runs on every start. Reuse the verified full
    // manifest only for that exact publisher resource and client version.
    if let Some(saved) = cached.filter(|saved| {
        saved.origin == Origin::Official
            && saved.version == version.resource_version
            && saved.client_version == version.client_version
            && !saved.entries.is_empty()
    }) {
        let mut manifest = saved.clone();
        manifest.base_url = base;
        return Ok(manifest);
    }
    let client = client()?;
    let raw = json(
        &client,
        https(&base)?.join("hot_update_list.json")?,
        timeout,
        cancel,
    )
    .await?;
    ensure!(
        raw["versionId"].as_str() == Some(version.resource_version.as_str()),
        "Official manifest and version disagree"
    );
    let mut entries = BTreeMap::new();
    for value in raw["abInfos"]
        .as_array()
        .context("Missing official file list")?
    {
        let entry: Entry = serde_json::from_value(value.clone())?;
        resource_path(&entry.name)?;
        ensure!(
            entries.insert(entry.name.clone(), entry).is_none(),
            "Duplicate official resource entry"
        );
    }
    ensure!(!entries.is_empty(), "Empty official resource list");
    Ok(Manifest {
        platform: Platform::Android,
        origin: Origin::Official,
        version: version.resource_version,
        client_version: version.client_version,
        base_url: base,
        entries,
        downloads: BTreeMap::new(),
    })
}

impl Source {
    pub fn new(cache: PathBuf, manifest: Manifest, cancelled: CancellationToken) -> Result<Self> {
        ensure!(
            resource_path(&manifest.version)?.components().count() == 1,
            "Invalid resource version"
        );
        if !manifest.base_url.is_empty() {
            https(&manifest.base_url)?;
        }
        let cache = Arc::new(Cache::new(cache)?);
        Ok(Self {
            cache,
            manifest: Arc::new(manifest),
            client: client()?,
            cancelled,
            slots: Arc::new(Semaphore::new(4)),
            observer: None,
        })
    }
    pub fn cancellation(&self) -> CancellationToken {
        self.cancelled.clone()
    }

    fn with_cancellation(&self, cancelled: CancellationToken) -> Self {
        Self {
            cancelled,
            ..self.clone()
        }
    }

    pub fn with_progress(&self, progress: Arc<Progress>) -> Self {
        Self {
            cancelled: progress.cancel.clone(),
            observer: Some(progress),
            ..self.clone()
        }
    }
    pub fn detached(&self, cancelled: CancellationToken) -> Self {
        Self {
            cancelled,
            observer: None,
            ..self.clone()
        }
    }
    pub fn allow_downloads(&self, manifest: Manifest) -> Result<Self> {
        ensure!(
            self.manifest.platform == manifest.platform
                && self.manifest.origin == manifest.origin
                && self.manifest.entries == manifest.entries
                && self.manifest.downloads == manifest.downloads,
            "Cannot reuse verification state for another resource manifest"
        );
        https(&manifest.base_url)?;
        Ok(Self {
            manifest: Arc::new(manifest),
            ..self.clone()
        })
    }
    pub fn transfer_key(&self, name: &str) -> String {
        format!("bundle:{}:{name}", self.manifest.version)
    }
    fn trace(
        &self,
        name: &str,
        state: TransferState,
        downloaded: Option<u64>,
        cached: Option<bool>,
    ) {
        if let (Some(observer), Some(entry)) = (&self.observer, self.manifest.entries.get(name)) {
            observer.transfer(
                &self.transfer_key(name),
                name,
                entry.total_size,
                state,
                downloaded,
                cached,
            );
        }
    }
    pub fn checkpoint(&self) -> Result<()> {
        Ok(checkpoint(&self.cancelled)?)
    }
    pub fn cached_path(&self, name: &str) -> Result<PathBuf> {
        self.cache.path(
            BUNDLE_CACHE,
            self.manifest
                .entries
                .get(name)
                .map_or(name, |entry| entry.name.as_str()),
        )
    }

    pub async fn bundle(&self, name: &str) -> Result<PathBuf> {
        self.trace(name, TransferState::Checking, None, None);
        let result = self.bundle_inner(name).await;
        self.trace(
            name,
            if result.is_ok() {
                TransferState::Ready
            } else {
                TransferState::Failed
            },
            None,
            None,
        );
        result
    }

    fn cached_bundle(&self, name: &str, entry: &Entry) -> Result<Option<PathBuf>> {
        if let Some(path) = self.cache.find(BUNDLE_CACHE, entry, &self.cancelled)? {
            return Ok(Some(path));
        }
        if entry.name == name || entry.full_md5().is_none() {
            return Ok(None);
        }
        let previous = Entry {
            name: name.into(),
            ..entry.clone()
        };
        let Some(old) = self.cache.find(BUNDLE_CACHE, &previous, &self.cancelled)? else {
            return Ok(None);
        };
        self.checkpoint()?;
        let target = self.cache.path(BUNDLE_CACHE, &entry.name)?;
        let parent = target.parent().context("Invalid bundle cache path")?;
        std::fs::create_dir_all(parent)?;
        let temporary = tempfile::Builder::new()
            .prefix(".reuse-")
            .tempfile_in(parent)?
            .into_temp_path();
        std::fs::remove_file(&temporary)?;
        if std::fs::hard_link(&old, &temporary).is_err() {
            std::fs::copy(&old, &temporary)?;
        }
        self.checkpoint()?;
        temporary.persist(&target).map_err(|error| error.error)?;
        Ok(Some(target))
    }

    async fn bundle_inner(&self, name: &str) -> Result<PathBuf> {
        self.checkpoint()?;
        let entry = self
            .manifest
            .entries
            .get(name)
            .ok_or_else(|| Error::ResourceNotFound(name.into()))?;
        let destination = self.cached_path(name)?;
        let lock = path_lock(&destination)?;
        let guard = tokio::select! {biased;_=self.cancelled.cancelled()=>return Err(Error::Cancelled.into()),guard=lock.lock_owned()=>guard};
        let source = self.clone();
        let entry_copy = entry.clone();
        let logical = name.to_owned();
        let (guard, cached) = crate::runtime::blocking(move || {
            let result = source.cached_bundle(&logical, &entry_copy);
            (guard, result)
        })
        .await?;
        if let Some(path) = cached? {
            self.trace(name, TransferState::Ready, Some(0), Some(true));
            return Ok(path);
        }
        self.checkpoint()?;
        if self.manifest.base_url.is_empty() {
            return Err(Error::NotCached(name.into()).into());
        }
        let _permit = tokio::select! {biased;_=self.cancelled.cancelled()=>return Err(Error::Cancelled.into()),permit=self.slots.acquire()=>permit?};
        let parent = destination
            .parent()
            .context("Invalid resource cache location")?;
        tokio::fs::create_dir_all(parent).await?;
        let staging = tempfile::Builder::new()
            .prefix(".fetch-")
            .tempdir_in(parent)?;
        let archive_path = staging.path().join("download.zip");
        let server_name = entry.name.replace('/', "_").replace('#', "__");
        let server_name = format!(
            "{}.dat",
            server_name
                .rsplit_once('.')
                .map_or(server_name.as_str(), |(stem, _)| stem)
        );
        let archived;
        let download = match self.manifest.downloads.get(name) {
            Some(row) => Some(row),
            None if self.manifest.origin == Origin::Prts => {
                archived =
                    crate::prts::archived(&self.manifest.version, entry, &self.cancelled).await?;
                Some(&archived)
            }
            None => None,
        };
        let url = match download {
            Some(row) => https(&row.url)?,
            None => https(&self.manifest.base_url)?.join(&server_name)?,
        };
        let archive_size = download
            .and_then(|row| row.archive_size)
            .unwrap_or(entry.total_size);
        let mut last_error = None;
        for attempt in 0..DOWNLOAD_ATTEMPTS {
            self.trace(name, TransferState::Downloading, Some(0), Some(false));
            let result: Result<()> = async {
                let response = tokio::select! {biased;_=self.cancelled.cancelled()=>return Err(Error::Cancelled.into()),response=self.client.get(url.clone()).send()=>response?.error_for_status()?};
                let mut stream = response.bytes_stream();
                let mut archive = tokio::fs::File::create(&archive_path).await?;
                let mut downloaded = 0u64;
                while let Some(chunk) = tokio::select! {biased;_=self.cancelled.cancelled()=>return Err(Error::Cancelled.into()),chunk=stream.next()=>chunk}
                {
                    let chunk = chunk?;
                    downloaded += chunk.len() as u64;
                    ensure!(
                        downloaded <= archive_size,
                        "Resource download exceeds archive size"
                    );
                    archive.write_all(&chunk).await?;
                    self.trace(
                        name,
                        TransferState::Downloading,
                        Some(downloaded),
                        Some(false),
                    );
                }
                ensure!(
                    downloaded == archive_size,
                    "Resource download is incomplete"
                );
                archive.sync_all().await?;
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {
                    last_error = None;
                    break;
                }
                Err(error) => {
                    let _ = tokio::fs::remove_file(&archive_path).await;
                    if attempt + 1 >= DOWNLOAD_ATTEMPTS || !retryable_transfer_error(&error) {
                        return Err(error);
                    }
                    last_error = Some(error);
                    retry_delay(attempt, &self.cancelled).await?;
                }
            }
        }
        if let Some(error) = last_error {
            return Err(error);
        }
        self.trace(name, TransferState::Verifying, None, None);
        let source = self.clone();
        let output = destination.clone();
        let entry_copy = entry.clone();
        let expected_sha256 = download.map(|row| row.sha256.clone());
        crate::runtime::blocking(move || {
            let _guard = guard;
            let result = source.cache.unpack(
                &archive_path,
                &output,
                &entry_copy,
                &source.cancelled,
                expected_sha256.as_deref(),
            );
            drop(staging);
            result
        })
        .await??;
        Ok(destination)
    }

    pub async fn prefetch(&self, names: &[String], concurrency: usize) -> Result<Vec<PathBuf>> {
        let batch = self.with_cancellation(self.cancelled.child_token());
        let source = &batch;
        let results: Vec<Result<(usize, PathBuf)>> =
            stream::iter(names.iter().cloned().enumerate())
                .map(|(i, name)| async move {
                    let result = source.bundle(&name).await.map(|path| (i, path));
                    if result.is_err() {
                        source.cancelled.cancel();
                    }
                    result
                })
                .buffer_unordered(concurrency.clamp(1, 8))
                .collect()
                .await;
        let mut error = None;
        let mut result = Vec::new();
        for item in results {
            match item {
                Ok(value) => result.push(value),
                Err(problem) => {
                    if error.is_none()
                        || problem
                            .downcast_ref::<Error>()
                            .is_none_or(|e| !matches!(e, Error::Cancelled))
                    {
                        error = Some(problem);
                    }
                }
            }
        }
        if let Some(error) = error {
            return Err(error);
        }
        result.sort_by_key(|(i, _)| *i);
        Ok(result.into_iter().map(|(_, path)| path).collect())
    }
}
