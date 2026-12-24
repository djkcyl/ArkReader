use crate::{
    artifacts::{self, Artifacts},
    cache::write_json,
    catalog::{Catalog, Metadata},
    client_assets::ClientAssets,
    export::Exporter,
    index,
    jobs::Jobs,
    media::{ImageFile, MediaStore},
    model::Index,
    music::Music,
    planning,
    progress::{Kind, Phase, Progress},
    source::{self, Manifest, Origin, Source},
    stories::Stories,
    updates::{self, Update},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{RwLock, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Deserialize)]
pub struct Base {
    pub catalog: Catalog,
    pub metadata: Metadata,
    pub music: Music,
    pub profile: Value,
    pub filters: Value,
    pub blocker: Value,
    pub covers: BTreeMap<String, ImageFile>,
    #[serde(default)]
    pub cover_sources: BTreeMap<String, String>,
    pub bundles: BTreeSet<String>,
    pub files: BTreeSet<String>,
}
pub struct Version {
    pub content_key: String,
    pub index: Arc<Index>,
    pub source: Source,
    pub client: ClientAssets,
    pub base: Arc<Base>,
    pub archives: Option<Arc<crate::archives::Archive>>,
    pub archive_error: Option<String>,
    pub(crate) native_catalog: tokio::sync::OnceCell<Arc<crate::native_catalog::Catalog>>,
    pub(crate) chapter_music: tokio::sync::OnceCell<Arc<Vec<crate::chapter_music::Track>>>,
    pub(crate) download_bindings: OnceLock<crate::story_cache::Bindings>,
    pub(crate) search: crate::search::Cache,
}
#[derive(Serialize, Deserialize)]
struct StoredIndex<T = Index> {
    sha256: String,
    index: T,
}

pub struct Engine {
    gc_running: AtomicBool,
    gc_dirty: AtomicBool,
    pub data: PathBuf,
    pub runtime: PathBuf,
    pub jobs: Jobs,
    pub store: Arc<MediaStore>,
    pub artifacts: Arc<Artifacts>,
    pub decode: Arc<Semaphore>,
    pub video: crate::video::Decoder,
    pub(crate) movie_base: OnceLock<String>,
    session: Mutex<Option<crate::session::Session>>,
    cancel: CancellationToken,
    version: RwLock<Option<Arc<Version>>>,
    update: Mutex<Update>,
    update_check: Mutex<Option<CancellationToken>>,
    ready: AtomicBool,
    pub(crate) playing: AtomicBool,
    pub(crate) cache_store: Mutex<crate::story_cache::Store>,
}
impl Engine {
    pub fn new(data: PathBuf, render_root: PathBuf) -> Result<Arc<Self>> {
        Self::with_decoder(
            data,
            render_root,
            crate::video::Decoder {
                executable: PathBuf::from("ffmpeg"),
            },
        )
    }
    pub fn with_decoder(
        data: PathBuf,
        render_root: PathBuf,
        video: crate::video::Decoder,
    ) -> Result<Arc<Self>> {
        fs::create_dir_all(&data)?;
        fs::create_dir_all(&render_root)?;
        let data = data.canonicalize()?;
        let render_root = render_root.canonicalize()?;
        ensure!(
            !data.starts_with(&render_root) && !render_root.starts_with(&data),
            "Render cache must be separate from user data"
        );
        let session = crate::session::Session::new(&render_root)?;
        let runtime = session.path().to_owned();
        let cancel = CancellationToken::new();
        let store = Arc::new(MediaStore::new(&runtime.join("media"))?);
        #[cfg(not(feature = "interface-export"))]
        crate::ui::builtin::install(&store)?;
        let artifacts = Arc::new(Artifacts::default());
        artifacts.bind(&store);
        let jobs = Jobs::new(cancel.clone());
        jobs.bind(&store);
        let cache_store = Mutex::new(crate::story_cache::Store::load(&data));
        Ok(Arc::new(Self {
            gc_running: AtomicBool::new(false),
            gc_dirty: AtomicBool::new(false),
            data,
            runtime,
            jobs,
            store,
            artifacts,
            decode: Arc::new(Semaphore::new(2)),
            video,
            movie_base: OnceLock::new(),
            session: Mutex::new(Some(session)),
            cancel,
            version: RwLock::new(None),
            update: Mutex::new(Update::default()),
            update_check: Mutex::new(None),
            ready: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            cache_store,
        }))
    }
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    pub fn memory_work_pending(&self) -> bool {
        self.gc_running.load(Ordering::Acquire)
    }
    pub fn release_resources(self: &Arc<Self>, id: &str) {
        self.store.release(id);
        self.gc_dirty.store(true, Ordering::SeqCst);
        self.schedule_trim();
    }
    pub fn reset_view(self: &Arc<Self>) {
        for id in self
            .jobs
            .cancel_view()
            .into_iter()
            .chain(self.store.lease_ids())
        {
            self.store.release(&id);
        }
        self.gc_dirty.store(true, Ordering::SeqCst);
        self.schedule_trim();
    }
    fn schedule_trim(self: &Arc<Self>) {
        if self.gc_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.clone();
        tokio::spawn(async move {
            while engine.gc_dirty.swap(false, Ordering::SeqCst) {
                while !engine.jobs.while_idle(|| {
                    engine.store.trim();
                    engine.artifacts.trim();
                }) {
                    if engine.cancel.is_cancelled() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
            engine.gc_running.store(false, Ordering::SeqCst);
            if engine.gc_dirty.load(Ordering::SeqCst) {
                engine.schedule_trim();
            }
        });
    }
    pub fn source_origin(&self) -> Origin {
        fs::read(self.data.join("resource-source.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or(if cfg!(target_os = "emscripten") {
                Origin::Prts
            } else {
                Origin::Official
            })
    }
    pub fn setup_required(&self) -> bool {
        !self.data.join("initial-setup.json").is_file() && !self.data.join("index.json").is_file()
    }
    pub fn historical_resources(&self) -> bool {
        fs::read(self.data.join("historical-resources.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<bool>(&raw).ok())
            .unwrap_or(false)
    }
    pub fn configure_source(&self, origin: Origin, historical: Option<bool>) -> Result<()> {
        self.select_source(origin)?;
        if let Some(enabled) = historical {
            write_json(&self.data.join("historical-resources.json"), &enabled)?;
        }
        Ok(())
    }
    pub fn complete_setup(&self, origin: Origin, historical: Option<bool>) -> Result<()> {
        self.configure_source(origin, historical)?;
        write_json(&self.data.join("initial-setup.json"), &json!({"format":1}))
    }
    pub fn select_source(&self, origin: Origin) -> Result<()> {
        #[cfg(target_os = "emscripten")]
        ensure!(origin == Origin::Prts, "网页版使用 PRTS 资源来源。");
        ensure!(
            !self.jobs.busy() && !self.playing.load(Ordering::Acquire),
            "请先结束播放和资源任务，再切换来源。"
        );
        self.cancel_update_check();
        write_json(&self.data.join("resource-source.json"), &origin)?;
        self.ready.store(false, Ordering::Release);
        Ok(())
    }
    pub fn set_playing(&self, value: bool) {
        self.playing.store(value, Ordering::Release);
    }
    pub async fn current(&self) -> Result<Arc<Version>> {
        ensure!(self.is_ready(), "基础资源尚未准备完成。");
        self.version
            .read()
            .await
            .clone()
            .context("剧情资料尚未就绪。")
    }
    pub fn start(self: &Arc<Self>, automatic: bool) -> Result<Arc<Progress>> {
        ensure!(!self.is_ready(), "基础资源已准备完成。");
        let job = self.jobs.create(Kind::Import, automatic)?;
        if automatic && self.data.join("setup-paused").exists() {
            job.cancel();
            job.finish(Err(crate::error::Error::Cancelled.into()));
            return Ok(job);
        }
        let _ = fs::remove_file(self.data.join("setup-paused"));
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(
            job.clone(),
            async move { engine.initialize(progress).await },
        );
        Ok(job)
    }
    pub fn cancel_job(&self, id: &str) -> Result<Value> {
        let job = self.jobs.get(id).context("任务已结束，请重新尝试。");
        let job = job?;
        if job.kind == Kind::Import && job.running() {
            write_json(&self.data.join("setup-paused"), &true)?;
        }
        job.cancel();
        Ok(job.snapshot(false))
    }
    fn cached_index(&self) -> Option<StoredIndex> {
        let raw = fs::read(self.data.join("index.json")).ok()?;
        let record =
            serde_json::from_slice::<StoredIndex<&serde_json::value::RawValue>>(&raw).ok()?;
        if format!("{:x}", Sha256::digest(record.index.get().as_bytes())) != record.sha256 {
            return None;
        }
        let index: Index = serde_json::from_str(record.index.get()).ok()?;
        (index.format == 1).then_some(StoredIndex {
            sha256: record.sha256,
            index,
        })
    }

    fn cached_manifest(&self) -> Option<Manifest> {
        let raw = fs::read(self.data.join("resource-manifest.json")).ok()?;
        let (digest, manifest): (String, &serde_json::value::RawValue) =
            serde_json::from_slice(&raw).ok()?;
        if format!("{:x}", Sha256::digest(manifest.get().as_bytes())) != digest {
            return None;
        }
        serde_json::from_str(manifest.get()).ok()
    }

    async fn initialize(self: &Arc<Self>, job: Arc<Progress>) -> Result<Value> {
        self.cancel_update_check();
        self.ready.store(false, Ordering::Release);
        job.phase(Phase::Cache, "读取资源缓存…", 0, 1, "");
        let cached = self.cached_index();
        let cached_digest = cached.as_ref().map(|record| record.sha256.clone());
        let cached = cached.map(|record| Arc::new(record.index));
        let previous = self.cached_manifest();
        let origin = self.source_origin();
        // A complete, verified local library can open without waiting for the
        // source server. Missing/corrupt cached inputs still use the normal repair path.
        if let Some(index) = cached.as_ref().filter(|index| {
            job.automatic
                && index.generator == crate::RESOURCE_REVISION
                && index.source.origin == origin
                && previous.as_ref().is_none_or(|m| {
                    m.origin == origin
                        && m.version == index.source.version
                        && m.client_version == index.source.client_version
                        && m.entries == index.source.entries
                })
        }) {
            if let Ok(mut version) = self
                .build_version(index.source.clone(), Some(index), false, &job)
                .await
            {
                crate::error::checkpoint(&job.cancel)?;
                if version.archive_error.is_none() {
                    version.source = version
                        .source
                        .allow_downloads(version.index.source.clone())?;
                    version.client = version.client.allow_downloads();
                    if version.archives.is_some() {
                        version.archives = Some(crate::archives::Archive::new(
                            self.data.clone(),
                            self.runtime.join("history"),
                            true,
                        ));
                    }
                    self.store.pin(&version.base.files);
                    let mut update = Update {
                        state: "checking".into(),
                        current_version: Some(version.index.source.version.clone()),
                        client_version: Some(version.index.source.client_version.clone()),
                        message: "正在使用已校验的资料库，后台检查资源更新。".into(),
                        ..Default::default()
                    };
                    update.warning = updates::warning(
                        &version.index.source.version,
                        &version.index.source.client_version,
                        &update.baseline,
                    );
                    let version = Arc::new(version);
                    *self.version.write().await = Some(version.clone());
                    *self.update.lock().unwrap() = update;
                    self.ready.store(true, Ordering::Release);
                    job.phase(Phase::Ready, "目录已就绪", 1, 1, "");
                    self.check_updates_in_background(version);
                    return self.status().await;
                }
            }
            crate::error::checkpoint(&job.cancel)?;
        }
        job.phase(
            Phase::Connect,
            format!("检查{}资源版本…", origin.name()),
            0,
            0,
            "",
        );
        let official = match origin {
            Origin::Official => {
                source::official(Duration::from_secs(20), &job.cancel, previous.as_ref()).await
            }
            Origin::Prts => {
                crate::prts::latest(Duration::from_secs(30), &job.cancel, previous.as_ref()).await
            }
        };
        crate::error::checkpoint(&job.cancel)?;
        let checked_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
        let mut update = Update {
            checked_at,
            ..Default::default()
        };
        let (mut manifest, mut online) = match official {
            Ok(manifest) => {
                update.official_version = Some(manifest.version.clone());
                update.official_client_version = Some(manifest.client_version.clone());
                (manifest, true)
            }
            Err(error) => {
                let Some(previous) = previous else {
                    return Err(error.context(format!(
                        "无法连接{}资源服务器。请检查网络后重试。",
                        origin.name()
                    )));
                };
                update.state = "offline".into();
                update.message = "本次未能检查最新资源，正在使用已缓存的版本。".into();
                update.error = Some(format!("{error:#}"));
                (previous, false)
            }
        };
        // Check the naming scheme before replacing any cached package. New
        // publisher formats must not poison a still-valid offline library.
        manifest = manifest.normalize_bundle_names()?;
        let unsupported = !crate::base_resources::supports_bundle_names(&manifest);
        if unsupported {
            let reason = format!("资源版本 {} 的包名格式尚未适配。", manifest.version);
            let previous = cached
                .as_ref()
                .filter(|index| crate::base_resources::supports_bundle_names(&index.source))
                .with_context(|| {
                    format!("{reason} 当前没有可用的旧版索引，请更换资源来源或等待新版适配。")
                })?;
            update.state = "offline".into();
            update.error = Some(reason);
            update.message = "新资源格式尚未适配，继续使用已校验的缓存版本。".into();
            manifest = previous.source.clone();
            online = false;
        }
        if online {
            write_json(
                &self.data.join("resource-manifest.json"),
                &(artifacts::fingerprint(&manifest)?, &manifest),
            )?;
        }
        let version = self
            .build_version(manifest, cached.as_ref(), online, &job)
            .await?;
        crate::error::checkpoint(&job.cancel)?;
        update.current_version = Some(version.index.source.version.clone());
        update.client_version = Some(version.index.source.client_version.clone());
        update.warning = updates::warning(
            update
                .official_version
                .as_deref()
                .unwrap_or(&version.index.source.version),
            update
                .official_client_version
                .as_deref()
                .unwrap_or(&version.index.source.client_version),
            &update.baseline,
        );
        if unsupported {
            update.warning = update.message.clone();
        }
        if update.state == "not-checked" {
            update.state = if cached
                .as_ref()
                .is_some_and(|old| old.source.version == version.index.source.version)
            {
                "latest"
            } else {
                "updated"
            }
            .into();
            update.message = format!("已检查{}资源，当前为该来源最新版本。", origin.name());
        }
        let digest = artifacts::fingerprint(version.index.as_ref())?;
        if cached_digest.as_ref() != Some(&digest) {
            write_json(
                &self.data.join("index.json"),
                &StoredIndex {
                    sha256: digest,
                    index: version.index.as_ref(),
                },
            )?;
        }
        self.store.pin(&version.base.files);
        let version = Arc::new(version);
        *self.version.write().await = Some(version.clone());
        *self.update.lock().unwrap() = update;
        self.ready.store(true, Ordering::Release);
        job.phase(Phase::Ready, "准备完成", 1, 1, "");
        if online && version.archives.is_some() {
            self.refresh_historical_in_background(version);
        }
        self.status().await
    }

    fn cancel_update_check(&self) {
        if let Some(cancel) = self.update_check.lock().unwrap().take() {
            cancel.cancel();
        }
    }

    fn refresh_historical_in_background(self: &Arc<Self>, version: Arc<Version>) {
        let Some(archives) = version.archives.clone() else {
            return;
        };
        let cancel = self.cancel.child_token();
        *self.update_check.lock().unwrap() = Some(cancel.clone());
        tokio::spawn(async move {
            let _ = archives.refresh_background(&cancel).await;
        });
    }

    fn check_updates_in_background(self: &Arc<Self>, version: Arc<Version>) {
        let cancel = self.cancel.child_token();
        *self.update_check.lock().unwrap() = Some(cancel.clone());
        let engine = self.clone();
        tokio::spawn(async move {
            let source = &version.index.source;
            let result = match source.origin {
                Origin::Official => {
                    source::official(Duration::from_secs(20), &cancel, Some(source)).await
                }
                Origin::Prts => {
                    crate::prts::latest(Duration::from_secs(30), &cancel, Some(source)).await
                }
            }
            .and_then(Manifest::normalize_bundle_names);
            {
                let check = engine.update_check.lock().unwrap();
                if check.is_none() || cancel.is_cancelled() {
                    return;
                }
            }
            {
                let mut update = engine.update.lock().unwrap();
                update.checked_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0.0, |t| t.as_secs_f64());
                match result {
                    Ok(manifest) => {
                        update.official_version = Some(manifest.version.clone());
                        update.official_client_version = Some(manifest.client_version.clone());
                        let changed = manifest.version != source.version
                            || manifest.client_version != source.client_version
                            || manifest.entries != source.entries;
                        if !crate::base_resources::supports_bundle_names(&manifest) {
                            update.state = "unsupported".into();
                            update.warning =
                                "新资源的包名格式尚未适配，继续使用当前资料库。".into();
                        } else if changed {
                            let saved = artifacts::fingerprint(&manifest).and_then(|hash| {
                                write_json(
                                    &engine.data.join("resource-manifest.json"),
                                    &(hash, &manifest),
                                )
                            });
                            if let Err(error) = saved {
                                update.error = Some(error.to_string());
                            }
                            update.state = "available".into();
                            update.message =
                                "发现新资源，可在资源来源处重新加载；下次启动也会更新。".into();
                        } else {
                            update.state = "latest".into();
                            update.message = format!(
                                "已检查{}资源，当前为该来源最新版本。",
                                source.origin.name()
                            );
                        }
                    }
                    Err(error) => {
                        update.state = "offline".into();
                        update.error = Some(format!("{error:#}"));
                        update.message = "暂未取得最新版本，继续使用已校验的资料库。".into();
                    }
                }
            }
            if let Some(archives) = version.archives.clone() {
                let _ = archives.refresh_background(&cancel).await;
            }
        });
    }

    async fn build_version(
        &self,
        manifest: Manifest,
        cached: Option<&Arc<Index>>,
        online: bool,
        job: &Arc<Progress>,
    ) -> Result<Version> {
        let mut request = manifest.clone();
        if !online {
            request.base_url.clear();
        }
        let source = Source::new(self.data.join("cache"), request, job.cancel.clone())?
            .with_progress(job.clone());
        let same = cached.is_some_and(|index| {
            index.generator == crate::RESOURCE_REVISION
                && index.source.entries.len() == manifest.entries.len()
                && index.source.entries.iter().all(|(name, e)| {
                    manifest
                        .entries
                        .get(name)
                        .is_some_and(|current| current.content_identity() == e.content_identity())
                })
        });
        job.phase(Phase::Index, "读取剧情索引…", 0, 1, "");
        let index = if same && cached.unwrap().source == manifest {
            cached.unwrap().clone()
        } else {
            let mut index = if same {
                cached.unwrap().as_ref().clone()
            } else {
                index::build(&self.data, &source, |name| {
                    job.phase(Phase::Index, "读取剧情索引…", 0, 1, name)
                })
                .await?
            };
            index.source = manifest;
            Arc::new(index)
        };
        job.phase(Phase::BasePlan, "读取常用资源缓存…", 0, 1, "");
        let client = ClientAssets::open_mode(
            &self.data,
            &index.source.client_version,
            job.cancel.clone(),
            online,
        )
        .await?
        .with_progress(job.clone());
        let prepare_fonts = async {
            #[cfg(not(feature = "interface-export"))]
            crate::ui::fonts::prepare(
                &self.data,
                &Exporter {
                    source: source.clone(),
                    index: index.clone(),
                    client: client.clone(),
                    store: self.store.clone(),
                },
                job,
            )
            .await?;
            Ok::<_, anyhow::Error>(())
        };
        let prepare_base = async {
            let key = artifacts::fingerprint(&(
                crate::RESOURCE_REVISION,
                &index.source.platform,
                index
                    .source
                    .entries
                    .iter()
                    .map(|(name, e)| (name, e.content_identity()))
                    .collect::<BTreeMap<_, _>>(),
                &index.routing.sha256,
                &client.identity.manifest_sha256,
                &crate::ui::builtin::MANIFEST.sha256,
            ))?;
            let artifacts = self.artifacts.clone();
            let lookup = key.clone();
            let cancel = job.cancel.clone();
            let saved =
                crate::runtime::blocking(move || artifacts.restore("base", &lookup, &cancel))
                    .await??;
            job.extra("baseCacheHit", json!(saved.is_some()));
            let base: Base = if let Some(saved) = saved {
                job.phase(Phase::BaseVerify, "常用资源已就绪", 1, 1, "界面与目录");
                serde_json::from_value(saved)?
            } else {
                let base = self.prepare_base(&index, &source, &client, job).await?;
                let artifacts = self.artifacts.clone();
                let cancel = job.cancel.clone();
                let metadata = serde_json::to_value(&base)?;
                let key = key.clone();
                crate::runtime::blocking(move || artifacts.store("base", &key, metadata, &cancel))
                    .await??;
                base
            };
            Ok::<_, anyhow::Error>((key, base))
        };
        let ((), (key, mut base)) = tokio::try_join!(prepare_fonts, prepare_base)?;
        base.catalog.version = index.source.version.clone();
        for (file, profile) in [
            ("native-filter-profile.json", &mut base.filters),
            ("native-blocker-profile.json", &mut base.blocker),
        ] {
            if profile["version"] != index.source.version {
                profile["version"] = index.source.version.clone().into();
                self.store.named(file, &serde_json::to_vec(profile)?)?;
            }
        }
        let archives = self.historical_resources().then(|| {
            crate::archives::Archive::new(self.data.clone(), self.runtime.join("history"), online)
        });
        let mut archive_error = None;
        if let Some(archives) = &archives {
            let mut augmented: Base = serde_json::from_value(serde_json::to_value(&base)?)?;
            match archives
                .enrich_catalog(&index, &mut augmented, &self.store, job)
                .await
            {
                Ok(()) => base = augmented,
                Err(error) => {
                    crate::error::checkpoint(&job.cancel)?;
                    archive_error = Some(format!("{error:#}"));
                }
            }
            archives.release_scan().await;
        }
        Ok(Version {
            content_key: key,
            index,
            source: source.detached(self.cancel.clone()),
            client: client.detached(self.cancel.clone()),
            base: Arc::new(base),
            archives,
            archive_error,
            native_catalog: tokio::sync::OnceCell::new(),
            search: Default::default(),
            chapter_music: tokio::sync::OnceCell::new(),
            download_bindings: OnceLock::new(),
        })
    }

    pub async fn status(&self) -> Result<Value> {
        let version = self.version.read().await;
        let current = version.as_ref();
        let job = self
            .jobs
            .latest(None)
            .map(|job| job.snapshot(false))
            .unwrap_or_else(|| json!({"running":false,"message":"","error":null}));
        Ok(json!({
            "resourceSource":self.source_origin(),
            "setupRequired":self.setup_required(),
            "historicalResources":self.historical_resources(),
            "historicalResourceError":current.and_then(|v|v.archive_error.as_ref()),
            "historicalResourceNotice":current.and_then(|v|v.archives.as_ref()).and_then(|a|a.notice()),
            "version":current.map(|v|v.index.source.version.as_str()),
            "clientVersion":current.map(|v|v.index.source.client_version.as_str()),
            "stories":current.map_or(0,|v|v.index.stories.len()),
            "storyPlayerScripts":current.map_or(0,|v|v.base.catalog.stories.len()),
            "media":current.map_or(0,|v|v.index.media.len()),
            "job":job,
            "baseResources":{"ready":self.is_ready(),"bundleCount":current.map_or(0,|v|v.base.bundles.len()),"coverCount":current.map_or(0,|v|v.base.covers.len())},
            "setupPaused":self.data.join("setup-paused").exists(),
            "startupSkinReady":self.store.contains("native-judge-dialog-bg.png")
                && self.store.contains("native-setting-action.png") && crate::ui::fonts::ready(&self.store),
            "cursorReady":self.store.contains("native-cursor.json"),
            "interfaceExport":cfg!(feature = "interface-export"),
            "resourceUpdate":self.update.lock().unwrap().clone()
        }))
    }

    pub async fn story_script(&self, id: &str) -> Result<Value> {
        let version = self.current().await?;
        ensure!(
            version
                .base
                .catalog
                .stories
                .iter()
                .any(|story| story.id == id),
            "当前剧情目录中没有这段剧情。"
        );
        let stories = Stories {
            data: self.data.clone(),
            index: version.index.clone(),
            source: version.source.clone(),
            archives: version.archives.clone(),
            progress: None,
        };
        let variables = stories.variables(id).await?;
        Ok(
            json!({ "id": id, "script": stories.text(id, false).await?, "variables": variables.values, "audioCorrections": variables.audio_corrections }),
        )
    }

    pub async fn start_story(self: &Arc<Self>, id: String) -> Result<Arc<Progress>> {
        let version = self.current().await?;
        ensure!(
            version.base.catalog.stories.iter().any(|s| s.id == id),
            "当前剧情目录中没有这段剧情。"
        );
        let job = self.jobs.create(Kind::Prepare, false)?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            let pack = engine.prepare_story(version, &id, progress).await?;
            Ok(pack)
        });
        Ok(job)
    }

    pub async fn prepare_story(
        &self,
        version: Arc<Version>,
        id: &str,
        job: Arc<Progress>,
    ) -> Result<Value> {
        job.phase(Phase::Compatibility, "检查剧情指令与参数…", 0, 0, "");
        let source = version.source.with_progress(job.clone());
        let client = version.client.with_progress(job.clone());
        let stories = Stories {
            data: self.data.clone(),
            index: version.index.clone(),
            source: source.clone(),
            archives: version.archives.clone(),
            progress: Some(job.clone()),
        };
        let plan = planning::plan(&stories, id).await?;
        let brief = version.base.metadata.review.iter().find_map(|group| {
            let row = group.stories.iter().find(|row| row.story_txt.as_deref() == Some(id))?;
            let chapter = if group.entry_type == 0 {
                Some("干员密录".to_owned())
            } else {
                group.name.clone()
            };
            Some(json!({
                "chapterName": chapter,
                "title": format!("{} {}", row.story_code.as_deref().unwrap_or_default(), row.story_name.as_deref().unwrap_or_default()),
                "tag": format!("  {}", row.avg_tag.as_deref().unwrap_or_default()),
                "infoId": row.story_info
            }))
        });
        let summary_id = brief
            .as_ref()
            .and_then(|b| b["infoId"].as_str())
            .map(|id| id.strip_prefix("info/").unwrap_or(id))
            .unwrap_or(id);
        let summary = stories.text(summary_id, true).await?;
        let summary_binding = if version.index.summaries.contains_key(summary_id) {
            None
        } else {
            stories.archive_binding(summary_id, true).await?
        };
        let signature = artifacts::fingerprint(&(
            crate::RESOURCE_REVISION,
            &version.index.source.version,
            &version.client.identity,
            id,
            &plan.script,
            &summary,
            &plan.variables,
        ))?;
        let pack_path = self.runtime.join("packs").join(format!("{signature}.json"));
        if let Ok(raw) = tokio::fs::read(&pack_path).await {
            if let Ok(pack) = serde_json::from_slice::<Value>(&raw) {
                let mut names = Vec::new();
                artifacts::media_files(&pack["assets"], &mut names);
                if names
                    .iter()
                    .all(|n| self.store.contains(n.trim_start_matches("media/")))
                {
                    return Ok(pack);
                }
            }
        }
        ensure!(
            plan.missing.is_empty(),
            "部分剧情资源未能找到：{}",
            plan.missing
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("；")
        );
        job.phase(Phase::Resources, "读取剧情与依赖…", 0, 0, "");
        let wanted = plan.wanted.keys().cloned().collect::<BTreeSet<_>>();
        let dependencies = planning::dependencies(&version.index, &wanted);
        let mut originals_needed = wanted
            .iter()
            .chain(&dependencies)
            .cloned()
            .collect::<BTreeSet<_>>();
        if let Some(route) = version.index.stories.get(id) {
            originals_needed.insert(route.bundle.clone());
        }
        if let Some(route) = version.index.summaries.get(summary_id) {
            originals_needed.insert(route.bundle.clone());
        }
        originals_needed.extend(planning::dependencies(&version.index, &originals_needed));
        let names = originals_needed.into_iter().collect::<Vec<_>>();
        let historical = plan
            .historical
            .iter()
            .map(|movie| {
                Source::new(
                    self.data.join("cache/historical-movies"),
                    movie.manifest.clone(),
                    job.cancel.clone(),
                )
                .map(|source| source.with_progress(job.clone()))
            })
            .collect::<Result<Vec<_>>>()?;
        let recovered = plan.recovered_groups();
        let recovered_sources = recovered
            .iter()
            .map(|(key, (binding, _))| {
                Ok((
                    key.clone(),
                    binding
                        .source(
                            &self.data,
                            job.cancel.clone(),
                            !source.manifest.base_url.is_empty(),
                        )?
                        .with_progress(job.clone()),
                ))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        job.phase(
            Phase::Download,
            "下载所需剧情资源…",
            0,
            names.len() + historical.len(),
            "",
        );
        let transfers = names
            .iter()
            .map(|name| {
                (
                    source.transfer_key(name),
                    name.clone(),
                    source.manifest.entries[name].total_size,
                )
            })
            .chain(
                historical
                    .iter()
                    .zip(&plan.historical)
                    .map(|(source, movie)| {
                        (
                            source.transfer_key(&movie.bundle),
                            movie.bundle.clone(),
                            source.manifest.entries[&movie.bundle].total_size,
                        )
                    }),
            );
        job.plan(transfers.chain(recovered_sources.values().flat_map(|s| {
            s.manifest
                .entries
                .iter()
                .map(|(name, e)| (s.transfer_key(name), name.clone(), e.total_size))
        })));
        let mut originals = source.prefetch(&names, 4).await?;
        for binding in plan
            .script_binding
            .iter()
            .chain(plan.variable_binding.iter())
            .chain(summary_binding.iter())
        {
            let archived = binding
                .source(
                    &self.data,
                    job.cancel.clone(),
                    !source.manifest.base_url.is_empty(),
                )?
                .with_progress(job.clone());
            originals.extend(
                archived
                    .prefetch(
                        &archived
                            .manifest
                            .entries
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>(),
                        4,
                    )
                    .await?,
            );
        }
        for archived in recovered_sources.values() {
            originals.extend(
                archived
                    .prefetch(
                        &archived
                            .manifest
                            .entries
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>(),
                        4,
                    )
                    .await?,
            );
        }
        for (source, movie) in historical.iter().zip(&plan.historical) {
            originals.push(source.bundle(&movie.bundle).await?);
        }
        let exporter = Exporter {
            source,
            index: version.index.clone(),
            client,
            store: self.store.clone(),
        };
        let mut assets = BTreeMap::new();
        let total = plan.wanted.len() + plan.historical.len() + recovered.len();
        for (done, (bundle, keys)) in plan.wanted.iter().enumerate() {
            crate::error::checkpoint(&job.cancel)?;
            job.phase(Phase::Convert, "准备画面与声音…", done, total, bundle);
            let _permit = self.decode.acquire().await?;
            if bundle.starts_with("raw/video/") {
                let asset = self
                    .video
                    .export(&exporter.source, bundle, &self.store)
                    .await?;
                for key in keys {
                    assets.insert(key.clone(), asset.clone());
                }
            } else {
                assets.extend(exporter.bundle(bundle, keys, &plan.tile_sprites).await?);
            }
            job.phase(Phase::Convert, "准备画面与声音…", done + 1, total, bundle);
        }
        for (number, movie) in plan.historical.iter().enumerate() {
            job.phase(
                Phase::Convert,
                "准备剧情影片…",
                plan.wanted.len() + number,
                total,
                &movie.bundle,
            );
            let source = &historical[number];
            let mut asset = self
                .video
                .export(source, &movie.bundle, &self.store)
                .await?;
            if let crate::media::Asset::Video(ref mut video) = asset {
                video.source = Some(movie.provenance.clone());
            }
            assets.insert(movie.key.clone(), asset);
            job.phase(
                Phase::Convert,
                "准备剧情影片…",
                plan.wanted.len() + number + 1,
                total,
                &movie.bundle,
            );
        }
        for (n, (key, (binding, keys))) in recovered.iter().enumerate() {
            crate::error::checkpoint(&job.cancel)?;
            job.phase(
                Phase::Convert,
                "准备历史资源…",
                plan.wanted.len() + plan.historical.len() + n,
                total,
                &binding.resource,
            );
            let source = recovered_sources[key].clone();
            if binding.route.bundle.starts_with("raw/video/") {
                let mut asset = self
                    .video
                    .export(&source, &binding.route.bundle, &self.store)
                    .await?;
                if let crate::media::Asset::Video(ref mut video) = asset {
                    video.source = Some(binding.provenance());
                }
                for name in keys {
                    assets.insert(name.clone(), asset.clone());
                }
            } else {
                let exporter = Exporter {
                    source,
                    index: binding.index(&version.index),
                    client: exporter.client.clone(),
                    store: self.store.clone(),
                };
                assets.extend(
                    exporter
                        .bundle(&binding.route.bundle, keys, &plan.tile_sprites)
                        .await?,
                );
            }
        }
        let missing = plan
            .wanted
            .values()
            .flatten()
            .chain(plan.supplemental.iter().map(|a| &a.reference.key))
            .filter(|key| !assets.contains_key(*key))
            .cloned()
            .collect::<Vec<_>>();
        ensure!(
            missing.is_empty(),
            "部分剧情资源未能准备好：{}",
            missing
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("；")
        );
        job.phase(Phase::Verify, "检查播放资源…", 0, 1, "");
        let mut pack = json!({
            "id":id,
            "version":version.index.source.version,
            "clientVersion":version.index.source.client_version,
            "compatibility":plan.compatibility,
            "script":plan.script,
            "variables":plan.variables,
            "audioCorrections":plan.audio_corrections,
            "warnings":plan.warnings(),
            "scriptSource":plan.script_binding.as_ref().map(|b|b.provenance()),
            "assets":assets,
            "unresolvedSoundKeys":plan.unresolved_sound_keys,
            "unresolvedMusicKeys":plan.unresolved_music_keys,
            "missing":[],
            "errors":[],
            "summary":summary,
            "skipBrief":brief,
            "resourceBundles":{"direct":wanted,"dependencies":dependencies,"historicalMovies":plan.historical.iter().map(|movie|&movie.provenance).collect::<Vec<_>>(),"historicalAssets":plan.supplemental.iter().map(|a|a.binding.provenance()).collect::<Vec<_>>()}
        });
        let mut files = Vec::new();
        artifacts::media_files(&pack["assets"], &mut files);
        pack["mediaReceipts"] = json!({});
        write_json(&pack_path, &pack)?;
        let mut owned = names.into_iter().collect::<BTreeSet<_>>();
        if let Some(route) = version.index.stories.get(id) {
            owned.insert(route.bundle.clone());
        }
        if let Some(route) = version.index.summaries.get(summary_id) {
            owned.insert(route.bundle.clone());
        }
        for name in &owned {
            let path = version.source.cached_path(name)?;
            if path.is_file() {
                originals.push(path);
            }
        }
        originals.extend(exporter.client.accessed_files());
        self.record_download(&version, id, owned, originals)?;
        Ok(pack)
    }

    pub async fn start_music(self: &Arc<Self>, id: String) -> Result<Arc<Progress>> {
        let version = self.current().await?;
        ensure!(
            version.base.music.tracks.iter().any(|t| t.id == id),
            "这首音乐不在当前列表中，请重新选择。"
        );
        let job = self.jobs.create(Kind::HomeMusic, false)?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            engine.prepare_music(version, &id, progress).await
        });
        Ok(job)
    }

    pub async fn prepare_music(
        &self,
        version: Arc<Version>,
        id: &str,
        job: Arc<Progress>,
    ) -> Result<Value> {
        let track = version
            .base
            .music
            .tracks
            .iter()
            .find(|t| t.id == id)
            .context("Unknown home music track")?;
        let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut keys = BTreeMap::new();
        for (part, raw) in [
            ("intro", track.intro.as_deref()),
            ("loop", track.r#loop.as_deref()),
        ] {
            let Some(raw) = raw.filter(|s| !s.is_empty()) else {
                keys.insert(part, String::new());
                continue;
            };
            let key = raw.rsplit('/').next().unwrap_or_default().to_lowercase();
            let route = planning::routed(&version.index, "playmusic", raw, &key)
                .context("主页音乐资源未找到。")?;
            wanted
                .entry(route.bundle.clone())
                .or_default()
                .insert(key.clone());
            keys.insert(part, key);
        }
        let own = wanted.keys().cloned().collect::<BTreeSet<_>>();
        let deps = planning::dependencies(&version.index, &own);
        let names = own.into_iter().chain(deps).collect::<Vec<_>>();
        let inputs = names
            .iter()
            .map(|name| version.source.manifest.entries[name].content_identity())
            .collect::<Vec<_>>();
        let signature = artifacts::fingerprint(&(
            crate::RESOURCE_REVISION,
            version.index.source.platform,
            &version.client.identity.manifest_sha256,
            track,
            inputs,
        ))?;
        let artifacts = self.artifacts.clone();
        let cancel = job.cancel.clone();
        let key = signature.clone();
        if let Some(result) =
            crate::runtime::blocking(move || artifacts.restore("music", &key, &cancel)).await??
        {
            return Ok(result);
        }
        let source = version.source.with_progress(job.clone());
        let client = version.client.with_progress(job.clone());
        job.phase(
            Phase::Download,
            "下载主页音乐…",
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
            client,
            store: self.store.clone(),
        };
        let mut assets = BTreeMap::new();
        for (done, (bundle, keys)) in wanted.iter().enumerate() {
            job.phase(
                Phase::Convert,
                "准备主页音乐…",
                done,
                wanted.len(),
                &track.name,
            );
            let _permit = self.decode.acquire().await?;
            assets.extend(exporter.bundle(bundle, keys, &BTreeSet::new()).await?);
        }
        ensure!(
            keys.values().all(|key| key.is_empty()
                || matches!(assets.get(key), Some(crate::media::Asset::Audio { .. }))),
            "主页音乐未能完整读取。"
        );
        let result = json!({"id":id,"name":track.name,"version":version.index.source.version,"intro":keys["intro"],"loop":keys["loop"],"volume":track.volume,"assets":assets});
        let artifacts = self.artifacts.clone();
        let cancel = job.cancel.clone();
        let metadata = result.clone();
        crate::runtime::blocking(move || artifacts.store("music", &signature, metadata, &cancel))
            .await??;
        Ok(result)
    }

    pub async fn shutdown(&self) {
        self.cancel.cancel();
        self.jobs.cancel_all();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.jobs.busy() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        if !self.jobs.busy() {
            let session = self.session.lock().unwrap().take();
            if let Some(session) = session {
                let _ = crate::runtime::blocking(move || session.close()).await;
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
