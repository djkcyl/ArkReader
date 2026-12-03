use crate::{
    error::checkpoint,
    source::{self, Download, Entry, Manifest, Origin, Platform},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};
use tokio_util::sync::CancellationToken;

pub const BASE: &str = "https://torappu.prts.wiki";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BundleInfo {
    pub path: String,
    pub file_hash: String,
    pub file_size: u64,
    pub version_id: u64,
    pub version_res: String,
    pub version_client: String,
    pub version_is_ready: bool,
}

pub(crate) async fn request(
    path: &str,
    query: &[(&str, String)],
    cancel: &CancellationToken,
) -> Result<serde_json::Value> {
    let mut url = source::https(&format!("{BASE}{path}"))?;
    for (key, value) in query {
        url.query_pairs_mut().append_pair(key, value);
    }
    source::json(&source::client()?, url, Duration::from_secs(30), cancel).await
}

pub(crate) async fn bundles(
    path: &str,
    version: Option<u64>,
    cancel: &CancellationToken,
) -> Result<Vec<BundleInfo>> {
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    let mut seen = std::collections::BTreeSet::new();
    loop {
        checkpoint(cancel)?;
        let mut query = vec![("path", path.to_owned()), ("limit", "200".into())];
        if let Some(version) = version {
            query.push(("version", version.to_string()));
        }
        if let Some(cursor) = &cursor {
            query.push(("cursor", cursor.clone()));
        }
        let page = request("/api/v1/bundle", &query, cancel).await?;
        rows.extend(serde_json::from_value::<Vec<BundleInfo>>(
            page["bundles"].clone(),
        )?);
        ensure!(rows.len() <= 100000, "Archive bundle listing exceeds limit");
        let Some(next) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
            break;
        };
        ensure!(seen.insert(next.to_owned()), "Archive pagination stalled");
        cursor = Some(next.to_owned());
    }
    Ok(rows)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Version {
    pub id: u64,
    pub client_version: String,
    pub res_version: String,
    pub is_ready: bool,
    #[serde(default)]
    pub asset_mapping_status: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    client_version: String,
    res_version: String,
    hot_update_list: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HotUpdate {
    version_id: String,
    ab_infos: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    file_hash: String,
    file_size: u64,
}
pub fn storage(hash: &str, prefix: &str) -> Result<String> {
    ensure!(
        hash.len() == 64 && hash.bytes().all(|v| v.is_ascii_hexdigit()),
        "Invalid PRTS file checksum"
    );
    Ok(format!(
        "{BASE}/storage/{prefix}{}/{}/{}",
        &hash[..2],
        &hash[2..4],
        &hash[4..]
    ))
}
pub(crate) async fn versions(
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Vec<Version>> {
    let client = source::client()?;
    Ok(serde_json::from_value(
        source::json(
            &client,
            source::https(&format!("{BASE}/api/v1/version"))?,
            timeout,
            cancel,
        )
        .await?,
    )?)
}
async fn latest_ready(timeout: Duration, cancel: &CancellationToken) -> Result<Version> {
    versions(timeout, cancel)
        .await?
        .into_iter()
        .filter(|v| v.is_ready)
        .max_by(|a, b| a.res_version.cmp(&b.res_version).then(a.id.cmp(&b.id)))
        .context("PRTS 暂无可用资源版本。")
}
pub async fn latest_version(
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<source::ResourceVersion> {
    let version = latest_ready(timeout, cancel).await?;
    Ok(source::ResourceVersion {
        resource_version: version.res_version,
        client_version: version.client_version,
    })
}
pub async fn latest(
    timeout: Duration,
    cancel: &CancellationToken,
    cached: Option<&Manifest>,
) -> Result<Manifest> {
    let latest = latest_ready(timeout, cancel).await?;
    if let Some(saved) = cached.filter(|saved| {
        saved.origin == Origin::Prts
            && saved.version == latest.res_version
            && saved.client_version == latest.client_version
            && !saved.entries.is_empty()
            && saved.downloads.len() == saved.entries.len()
            && saved
                .downloads
                .values()
                .all(|row| row.archive_size.is_some())
    }) {
        return Ok(saved.clone());
    }
    snapshot(&latest, timeout, cancel).await
}

pub(crate) async fn snapshot(
    latest: &Version,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Manifest> {
    let client = source::client()?;
    let (details, files) = tokio::try_join!(
        source::json(
            &client,
            source::https(&format!("{BASE}/api/v1/version/{}", latest.id))?,
            timeout,
            cancel
        ),
        source::json(
            &client,
            source::https(&format!("{BASE}/api/v1/version/{}/files", latest.id))?,
            timeout,
            cancel
        )
    )?;
    let details: Details = serde_json::from_value(details)?;
    let files: Vec<File> = serde_json::from_value(files)?;
    let hot: HotUpdate = serde_json::from_str(&details.hot_update_list)?;
    ensure!(
        details.res_version == latest.res_version
            && details.client_version == latest.client_version
            && hot.version_id == latest.res_version,
        "PRTS 版本与资源清单不一致。"
    );
    let mut archives = BTreeMap::new();
    for file in files {
        ensure!(
            archives.insert(file.path.clone(), file).is_none(),
            "Duplicate PRTS archive"
        );
    }
    let mut entries = BTreeMap::new();
    let mut downloads = BTreeMap::new();
    for entry in hot.ab_infos {
        checkpoint(cancel)?;
        crate::cache::resource_path(&entry.name)?;
        let file = archives
            .remove(&entry.name)
            .with_context(|| format!("PRTS 尚未收录资源：{}", entry.name))?;
        // Archives are deduplicated by the extracted bundle. Renaming an AB
        // changes the publisher ZIP headers without changing the bundle hash.
        ensure!(file.file_size > 0, "Empty PRTS archive");
        let download = Download {
            url: storage(&file.file_hash, "")?,
            sha256: file.file_hash,
            archive_size: Some(file.file_size),
        };
        downloads.insert(entry.name.clone(), download);
        ensure!(
            entries.insert(entry.name.clone(), entry).is_none(),
            "Duplicate publisher resource"
        );
    }
    ensure!(!entries.is_empty(), "Empty PRTS resource manifest");
    Ok(Manifest {
        platform: Platform::Android,
        origin: Origin::Prts,
        version: latest.res_version.clone(),
        client_version: latest.client_version.clone(),
        base_url: format!("{BASE}/storage/"),
        entries,
        downloads,
    })
}
pub async fn archived(
    version: &str,
    entry: &Entry,
    cancel: &CancellationToken,
) -> Result<Download> {
    let timeout = Duration::from_secs(30);
    let version = versions(timeout, cancel)
        .await?
        .into_iter()
        .find(|v| v.res_version == version && v.is_ready)
        .context("PRTS 尚未收录此历史资源版本。")?;
    let mut url = source::https(&format!("{BASE}/api/v1/bundle"))?;
    url.query_pairs_mut()
        .append_pair("version", &version.id.to_string())
        .append_pair("path", &entry.name)
        .append_pair("limit", "200");
    let value = source::json(&source::client()?, url, timeout, cancel).await?;
    let rows: Vec<File> = serde_json::from_value(value["bundles"].clone())?;
    let row = rows
        .into_iter()
        .find(|r| r.path == entry.name && r.file_size > 0)
        .context("PRTS 尚未收录此历史影片。")?;
    Ok(Download {
        url: storage(&row.file_hash, "")?,
        sha256: row.file_hash,
        archive_size: Some(row.file_size),
    })
}
