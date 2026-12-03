use crate::{
    cache::{receipt_path, safe_path},
    engine::{Engine, Version},
    planning,
    progress::{Kind, Phase, Progress},
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
};

#[cfg(test)]
#[path = "../tests/unit/legacy-cleanup.rs"]
mod legacy_cleanup_tests;

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Unused,
    Stories,
    Legacy,
}
#[derive(Deserialize)]
pub struct Cleanup {
    scope: Scope,
    #[serde(default)]
    stories: BTreeSet<String>,
}
pub(crate) fn is_download(path: &str) -> bool {
    (path.starts_with("cache/bundles/")
        || path.starts_with("cache/historical-movies/bundles/")
        || (path.starts_with("cache/archives/") && path.contains("/bundles/")))
        && !path.ends_with(".verified.json")
}
pub(crate) fn protected_downloads(version: &Version) -> BTreeSet<String> {
    let index = &version.index;
    let mut names = version.base.bundles.clone();
    names.extend([
        index.routing.bundle.clone(),
        index.review.route.bundle.clone(),
        index.entries.route.bundle.clone(),
    ]);
    names.extend(
        index
            .routes
            .iter()
            .filter(|(key, _)| {
                key.starts_with("gamedata/excel/")
                    || key.starts_with("arts/ui/mixstory/")
                    || key.starts_with("arts/ui/storyreview/")
                    || key.starts_with("video/mixstory/")
            })
            .map(|(_, r)| r.bundle.clone()),
    );
    names.extend(index.summaries.values().map(|route| route.bundle.clone()));
    names.extend(
        crate::native_catalog::presentation::BUNDLES
            .iter()
            .map(|s| s.to_string()),
    );
    for track in &version.base.music.tracks {
        for raw in track.intro.iter().chain(&track.r#loop) {
            let key = raw.rsplit('/').next().unwrap_or_default().to_lowercase();
            if let Some(route) = planning::routed(index, "playmusic", raw, &key) {
                names.insert(route.bundle.clone());
            }
        }
    }
    names.extend(planning::dependencies(index, &names));
    names
        .into_iter()
        .map(|n| {
            format!(
                "cache/bundles/{}",
                version
                    .source
                    .manifest
                    .entries
                    .get(&n)
                    .map_or(n.as_str(), |entry| entry.name.as_str())
            )
        })
        .chain(version.archives.iter().flat_map(|a| a.protected_files()))
        .collect()
}
/// Inventory only owned regular files, never follow junctions/symlinks.
fn walk(root: &Path, folder: &Path, files: &mut Vec<(String, u64)>) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    let entries = match fs::read_dir(folder) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        // Ordinary inventory never opens the retired cache tree.
        if folder == root
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("derived-cache")
        {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let path = safe_path(root, &relative)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if metadata.is_dir() {
            walk(root, &path, files)?;
        } else if metadata.is_file() {
            files.push((relative, metadata.len()));
        }
    }
    Ok(())
}
pub(crate) fn file_size(root: &Path, name: &str) -> u64 {
    safe_path(root, name)
        .ok()
        .and_then(|p| fs::metadata(p).ok())
        .filter(|m| m.is_file())
        .map_or(0, |m| m.len())
}
pub(crate) fn download_size(root: &Path, name: &str) -> u64 {
    let bytes = file_size(root, name);
    if bytes == 0 {
        return 0;
    }
    bytes + file_size(root, &format!("{name}.verified.json"))
}

/// The same selection is used by the resource page and the cleanup job.
#[derive(Default)]
struct CleanupPlan {
    files: BTreeSet<PathBuf>,
    directories: BTreeSet<PathBuf>,
}
impl CleanupPlan {
    fn downloads(
        data: &Path,
        candidates: BTreeSet<String>,
        keep: &BTreeSet<String>,
    ) -> Result<(Self, u64)> {
        let mut plan = Self::default();
        let mut shared = 0;
        for name in candidates.into_iter().filter(|name| is_download(name)) {
            let path = safe_path(data, &name)?;
            if !path.is_file() {
                continue;
            }
            if keep.contains(&name) {
                shared += path.metadata()?.len();
                continue;
            }
            let receipt = receipt_path(&path);
            let relative = receipt
                .strip_prefix(data)?
                .to_string_lossy()
                .replace('\\', "/");
            let receipt = safe_path(data, &relative)?;
            if receipt.is_file() {
                plan.files.insert(receipt);
            }
            plan.files.insert(path);
        }
        Ok((plan, shared))
    }
    fn legacy(data: &Path) -> Result<Self> {
        let root = safe_path(data, "derived-cache")?;
        let mut plan = Self::default();
        if root.exists() {
            ensure!(root.is_dir(), "旧版缓存路径不是目录。");
            plan.add_directory(data, &root)?;
        }
        Ok(plan)
    }
    fn add_directory(&mut self, root: &Path, directory: &Path) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let relative = entry
                .path()
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let path = safe_path(root, &relative)?;
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                self.add_directory(root, &path)?;
            } else if kind.is_file() {
                self.files.insert(path);
            }
        }
        self.directories.insert(directory.to_owned());
        Ok(())
    }
    fn remove(&self, progress: &Progress) -> Result<usize> {
        let mut count = 0;
        for (done, path) in self.files.iter().enumerate() {
            crate::error::checkpoint(&progress.cancel)?;
            progress.phase(
                Phase::CacheVerify,
                "正在清理资源…",
                done,
                self.files.len(),
                "",
            );
            match fs::remove_file(path) {
                Ok(()) => count += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        // Only remove inventoried, empty directories. Never recursively follow
        // a replacement directory/link or delete files added during the job.
        let mut directories = self.directories.iter().collect::<Vec<_>>();
        directories.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
        for path in directories {
            crate::error::checkpoint(&progress.cancel)?;
            match fs::remove_dir(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(count)
    }
}

/// Count hard-linked files once, and only when no retained path references them.
fn reclaimable_bytes(
    files: &BTreeMap<PathBuf, u64>,
    receipts: &BTreeMap<PathBuf, (String, u64)>,
    targets: &BTreeSet<PathBuf>,
) -> u64 {
    let mut groups = BTreeMap::new();
    for (path, size) in files {
        let key = receipts
            .get(path)
            .filter(|(_, expected)| expected == size)
            .map_or_else(
                || format!("path:{}", path.display()),
                |(identity, _)| identity.clone(),
            );
        let removable = groups.entry((key, *size)).or_insert(true);
        *removable &= targets.contains(path);
    }
    groups
        .into_iter()
        .filter(|(_, removable)| *removable)
        .map(|((_, size), _)| size)
        .sum()
}

struct CacheInventory {
    files: BTreeMap<PathBuf, u64>,
    receipts: BTreeMap<PathBuf, (String, u64)>,
}

impl CacheInventory {
    fn insert(&mut self, path: PathBuf, size: u64) -> Result<()> {
        #[cfg(not(target_os = "emscripten"))]
        self.receipts
            .insert(path.clone(), (file_identity(&path)?, size));
        self.files.insert(path, size);
        Ok(())
    }
}
fn cache_inventory(data: &Path, runtime: &Path) -> Result<CacheInventory> {
    let mut inventory = CacheInventory {
        files: BTreeMap::new(),
        receipts: BTreeMap::new(),
    };
    for root in [data, runtime] {
        let mut rows = Vec::new();
        walk(root, root, &mut rows)?;
        for (name, size) in rows {
            inventory.insert(safe_path(root, &name)?, size)?;
        }
    }
    Ok(inventory)
}

#[cfg(all(unix, not(target_os = "emscripten")))]
fn file_identity(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::metadata(path)?;
    Ok(format!("file:{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_identity(path: &Path) -> Result<String> {
    use std::os::windows::io::AsRawHandle;
    // BY_HANDLE_FILE_INFORMATION uses only DWORDs and FILETIMEs (two DWORDs).
    #[repr(C)]
    #[derive(Default)]
    struct Information {
        attributes: u32,
        created: [u32; 2],
        accessed: [u32; 2],
        written: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut Information)
            -> i32;
    }
    let file = fs::File::open(path)?;
    let mut info = Information::default();
    // The file and the output buffer remain alive for the synchronous call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(format!(
        "file:{}:{}:{}",
        info.volume, info.index_high, info.index_low
    ))
}

impl Engine {
    pub async fn storage(&self, scan: bool) -> Result<Value> {
        let mut value = self.status().await?;
        let counts = if scan {
            let data = self.data.clone();
            let runtime = self.runtime.clone();
            let version = self.current().await?;
            let tracked = self.cache_store.lock().unwrap().paths(&BTreeSet::new());
            let protected = protected_downloads(&version);
            Some(crate::runtime::blocking(move || {
                let CacheInventory { files, receipts } = cache_inventory(&data, &runtime)?;
                let mut keep = tracked;
                keep.extend(protected);
                let candidates = files.keys().filter_map(|path| path.strip_prefix(&data).ok().map(|p| p.to_string_lossy().replace('\\', "/"))).filter(|name| is_download(name)).collect();
                let (unused_plan, _) = CleanupPlan::downloads(&data, candidates, &keep)?;
                let unused = reclaimable_bytes(&files, &receipts, &unused_plan.files);
                let mut original = 0u64;
                let mut originals = 0;
                let mut index = 0;
                let mut temporary = 0;
                let mut seen = BTreeSet::new();
                for (path, size) in &files {
                    if let Ok(relative) = path.strip_prefix(&data) {
                        let name = relative.to_string_lossy().replace('\\', "/");
                        if is_download(&name) || (name.starts_with("client/files/") && !name.ends_with(".json")) {
                            originals += 1;
                            let identity = receipts.get(path).map_or_else(|| format!("path:{}", path.display()), |(id, _)| id.clone());
                            if seen.insert((identity, *size)) { original += size; }
                        } else { index += size; }
                    } else if let Ok(relative) = path.strip_prefix(&runtime) {
                        if !relative.to_string_lossy().starts_with('.') { temporary += size; }
                    }
                }
                Ok::<_,anyhow::Error>(json!({"originalBytes":original,"originalFiles":originals,"temporaryBytes":temporary,"indexBytes":index,"unusedBytes":unused}))
            }).await??)
        } else {
            None
        };
        value.as_object_mut().unwrap().extend(json!({"dataPath":self.data,"runtimePath":self.runtime,"originalBytes":null,"originalFiles":null,"temporaryBytes":null,"indexBytes":null,"unusedBytes":null,"scanned":scan,"policy":"originals-indexes-transient"}).as_object().unwrap().clone());
        if let Some(counts) = counts {
            value
                .as_object_mut()
                .unwrap()
                .extend(counts.as_object().unwrap().clone());
        }
        Ok(value)
    }
    pub async fn start_cleanup(self: &Arc<Self>, request: Cleanup) -> Result<Arc<Progress>> {
        ensure!(
            !self.playing.load(Ordering::Acquire),
            "请先退出剧情播放，再管理下载与缓存。"
        );
        ensure!(request.stories.len() <= 5000, "选择的剧情过多。");
        ensure!(
            matches!(request.scope, Scope::Stories) || request.stories.is_empty(),
            "清理范围与剧情选择不匹配。"
        );
        let version = self.current().await?;
        let job = self.jobs.create(Kind::Storage, false)?;
        let engine = self.clone();
        let progress = job.clone();
        self.jobs.spawn(job.clone(), async move {
            engine.cleanup(version, request, progress).await
        });
        Ok(job)
    }
    async fn cleanup(
        &self,
        version: Arc<Version>,
        request: Cleanup,
        job: Arc<Progress>,
    ) -> Result<Value> {
        job.phase(Phase::CachePlan, "检查资源引用…", 0, 1, "");
        let (mut protected, selected) = {
            let store = self.cache_store.lock().unwrap();
            (
                store.paths(&request.stories),
                if matches!(request.scope, Scope::Stories) {
                    Some(store.selected_paths(&request.stories)?)
                } else {
                    None
                },
            )
        };
        protected.extend(protected_downloads(&version));
        let data = self.data.clone();
        let runtime = self.runtime.clone();
        let progress = job.clone();
        let (removed, count, shared) = crate::runtime::blocking(move || {
            let mut inventory = cache_inventory(&data, &runtime)?;
            let (plan, shared) = if matches!(request.scope, Scope::Legacy) {
                let plan = CleanupPlan::legacy(&data)?;
                for path in &plan.files {
                    inventory.insert(path.clone(), path.metadata()?.len())?;
                }
                (plan, 0)
            } else {
                let candidates = selected.unwrap_or_else(|| {
                    inventory
                        .files
                        .keys()
                        .filter_map(|path| {
                            path.strip_prefix(&data)
                                .ok()
                                .map(|p| p.to_string_lossy().replace('\\', "/"))
                        })
                        .filter(|name| is_download(name))
                        .collect()
                });
                CleanupPlan::downloads(&data, candidates, &protected)?
            };
            let bytes = reclaimable_bytes(&inventory.files, &inventory.receipts, &plan.files);
            crate::error::checkpoint(&progress.cancel)?;
            let count = plan.remove(&progress)?;
            Ok::<_, anyhow::Error>((bytes, count, shared))
        })
        .await??;
        if matches!(request.scope, Scope::Stories) {
            self.cache_store
                .lock()
                .unwrap()
                .forget(&self.data, &request.stories)?;
        }
        if matches!(request.scope, Scope::Stories | Scope::Unused) {
            self.store.clear_cached_indexes();
            self.artifacts.trim();
        }
        job.phase(Phase::Ready, "整理完成", 1, 1, "");
        Ok(
            json!({"removedBytes":removed,"removedFiles":count,"retainedSharedBytes":shared,"removedStories":request.stories.len()}),
        )
    }
}
