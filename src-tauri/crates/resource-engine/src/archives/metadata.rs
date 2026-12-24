//! Catalogue tables need no material/texture dependency graph. Search their
//! archived package identities directly and verify the original payload hash.
use super::{read, write, Archive, Lookup};
use crate::{
    model::Route,
    prts,
    unity::{ObjectId, Unity},
};
use anyhow::{ensure, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct TableFile {
    pub info: prts::BundleInfo,
    pub route: Route,
}
impl Archive {
    pub(super) async fn table_files(
        &self,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<u64, TableFile>> {
        let rows = prts::bundles(&format!("gamedata/excel/{name}"), None, cancel).await?;
        let mut found = BTreeMap::new();
        for row in rows {
            if !row.version_is_ready {
                continue;
            }
            let logical = crate::source::logical_bundle_name(&row.path);
            if logical != format!("gamedata/excel/{name}.ab") {
                continue;
            }
            found.insert(
                row.version_id,
                TableFile {
                    route: Route {
                        bundle: logical,
                        container: None,
                        name: Some(name.into()),
                    },
                    info: row,
                },
            );
        }
        Ok(found)
    }
    pub(super) async fn table_file(
        &self,
        version: &prts::Version,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<TableFile>> {
        if version.asset_mapping_status != "ready" {
            return Ok(None);
        }
        let rows = prts::request(
            &format!("/api/v1/manifest/{}/search", version.id),
            &[("q", format!("gamedata/excel/{name}"))],
            cancel,
        )
        .await?;
        let rows = rows
            .as_array()
            .context("Invalid historical table search")?
            .iter()
            .filter_map(|r| r["path"].as_str())
            .filter(|key| {
                key.strip_prefix("gamedata/excel/")
                    .is_some_and(|s| crate::index::table_name(s, name))
            })
            .collect::<Vec<_>>();
        ensure!(rows.len() <= 1, "Historical table binding is ambiguous");
        let Some(key) = rows.first() else {
            return Ok(None);
        };
        let detail = prts::request(
            &format!("/api/v1/manifest/{}/detail", version.id),
            &[("asset_name", key.to_string())],
            cancel,
        )
        .await?;
        ensure!(
            detail["assetName"].as_str() == Some(key),
            "Historical table identity mismatch"
        );
        let bundle = detail["bundlePath"]
            .as_str()
            .context("Historical table bundle missing")?;
        let info = prts::bundles(bundle, Some(version.id), cancel)
            .await?
            .into_iter()
            .find(|b| b.path == bundle && b.version_is_ready)
            .context("Historical table package missing")?;
        Ok(Some(TableFile {
            info,
            route: Route {
                bundle: bundle.into(),
                container: detail["assetPath"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                name: detail["shortName"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            },
        }))
    }
    pub(super) async fn table_bytes(
        &self,
        file: &TableFile,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        ensure!(
            file.info.file_size <= 64 * 1024 * 1024,
            "Historical table package too large"
        );
        let url = crate::source::https(&prts::storage(&file.info.file_hash, "")?)?;
        let client = crate::source::client()?;
        let mut bytes = Vec::new();
        let mut last_error = None;
        for attempt in 0..crate::source::DOWNLOAD_ATTEMPTS {
            bytes.clear();
            let result: Result<()> = async {
                let response = tokio::select! {biased;_=cancel.cancelled()=>return Err(crate::error::Error::Cancelled.into()),r=client.get(url.clone()).timeout(Duration::from_secs(30)).send()=>r?.error_for_status()?};
                let mut body = response.bytes_stream();
                while let Some(chunk) = tokio::select! {biased;_=cancel.cancelled()=>return Err(crate::error::Error::Cancelled.into()),v=body.next()=>v}
                {
                    let chunk = chunk?;
                    ensure!(
                        bytes.len() as u64 + chunk.len() as u64 <= file.info.file_size,
                        "Historical table download exceeds its declared size"
                    );
                    bytes.extend_from_slice(&chunk);
                }
                ensure!(
                    bytes.len() as u64 == file.info.file_size,
                    "Historical table download is incomplete"
                );
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {
                    last_error = None;
                    break;
                }
                Err(error) => {
                    if attempt + 1 >= crate::source::DOWNLOAD_ATTEMPTS
                        || !crate::source::retryable_transfer_error(&error)
                    {
                        return Err(error);
                    }
                    last_error = Some(error);
                    crate::source::retry_delay(attempt, cancel).await?;
                }
            }
        }
        if let Some(error) = last_error {
            return Err(error);
        }
        let info = file.info.clone();
        let route = file.route.clone();
        let runtime = self.runtime.clone();
        let cancel = cancel.clone();
        let name = name.to_owned();
        crate::runtime::blocking(move || {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
            ensure!(zip.len() <= 128, "Invalid historical metadata archive");
            let mut payload = None;
            for i in 0..zip.len() {
                let entry = zip.by_index(i)?;
                if !entry.is_dir() {
                    ensure!(
                        payload.replace(i).is_none(),
                        "Multiple historical metadata payloads"
                    );
                }
            }
            let mut entry = zip.by_index(payload.context("Empty historical metadata archive")?)?;
            ensure!(
                crate::source::logical_bundle_name(entry.name()?.as_ref())
                    == crate::source::logical_bundle_name(&info.path)
                    && entry.size() <= 128 * 1024 * 1024,
                "Unexpected historical metadata payload"
            );
            let mut raw = Vec::new();
            let expected_size = entry.size();
            (&mut entry)
                .take(128 * 1024 * 1024 + 1)
                .read_to_end(&mut raw)?;
            ensure!(
                raw.len() as u64 == expected_size,
                "Historical metadata length mismatch"
            );
            ensure!(
                format!("{:x}", Sha256::digest(&raw)) == info.file_hash,
                "Historical metadata checksum mismatch"
            );
            std::fs::create_dir_all(&runtime)?;
            let mut temporary = tempfile::NamedTempFile::new_in(runtime)?;
            temporary.write_all(&raw)?;
            temporary.flush()?;
            let env = Unity::open(&[temporary.path().to_owned()], cancel)?;
            let ids = env.routed_objects(&route).unwrap_or_default();
            let mut texts = ids
                .into_iter()
                .filter(|&id| env.object(id).is_ok_and(|o| o.class_id() == 49))
                .collect::<Vec<_>>();
            if texts.is_empty() {
                texts = env
                    .primary_objects()
                    .filter(|o| {
                        o.class_id() == 49
                            && o.name().is_some_and(|n| crate::index::table_name(n, &name))
                    })
                    .map(|o| ObjectId {
                        file: o.file_index(),
                        path: o.path_id(),
                    })
                    .collect();
            }
            ensure!(
                texts.len() == 1,
                "Historical metadata TextAsset is missing or ambiguous"
            );
            Ok(env.object(texts[0])?.read_text_bytes(64 * 1024 * 1024)?)
        })
        .await?
    }
    pub(super) async fn metadata<T: Serialize + for<'de> Deserialize<'de>>(
        &self,
        version: &prts::Version,
        name: &str,
        files: &BTreeMap<u64, TableFile>,
        cancel: &CancellationToken,
        parse: fn(&[u8]) -> Result<T>,
    ) -> Result<Option<T>> {
        let file = match files.get(&version.id) {
            Some(file) => Some(file.clone()),
            None => self.table_file(version, name, cancel).await?,
        };
        if let Some(file) = file {
            ensure!(
                file.info.version_id == version.id
                    && file.info.version_res == version.res_version
                    && file.info.version_client == version.client_version,
                "Historical metadata version mismatch"
            );
            let path = self
                .data
                .join("archives/tables")
                .join(name)
                .join(format!("{}.json", file.info.file_hash));
            if let Some(value) = read(&path) {
                return Ok(Some(value));
            }
            let raw = self.table_bytes(&file, name, cancel).await?;
            let value = parse(&raw)?;
            write(&path, &value)?;
            return Ok(Some(value));
        }
        let Some(binding) = self
            .find_at(version.id, &Lookup::Table(name.into()), cancel)
            .await?
        else {
            return Ok(None);
        };
        let raw = binding
            .text(&self.data, cancel.clone(), self.online)
            .await?;
        Ok(Some(parse(&raw)?))
    }
}
