use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
};
use tokio_util::sync::CancellationToken;

pub fn fingerprint(value: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}
pub fn media_files(value: &Value, files: &mut Vec<String>) {
    match value {
        Value::String(value) if value.starts_with("/media/") => {
            files.push(value.trim_start_matches('/').into())
        }
        Value::Object(map) => {
            for value in map.values() {
                media_files(value, files);
            }
        }
        Value::Array(values) => {
            for value in values {
                media_files(value, files);
            }
        }
        _ => {}
    }
}

type PreparedIndex = ((String, String), usize, Value);
#[derive(Default)]
pub struct Artifacts {
    indexes: Mutex<VecDeque<PreparedIndex>>,
    media: Mutex<Weak<crate::media::MediaStore>>,
}

impl Artifacts {
    pub async fn restore_shared(
        self: &Arc<Self>,
        namespace: &str,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<Value>> {
        let this = self.clone();
        let namespace = namespace.to_owned();
        let key = key.to_owned();
        let cancel = cancel.clone();
        crate::runtime::blocking(move || this.restore(&namespace, &key, &cancel)).await?
    }
    pub async fn store_shared(
        self: &Arc<Self>,
        namespace: &str,
        key: &str,
        value: Value,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let this = self.clone();
        let namespace = namespace.to_owned();
        let key = key.to_owned();
        let cancel = cancel.clone();
        crate::runtime::blocking(move || this.store(&namespace, &key, value, &cancel)).await?
    }
    pub fn bind(&self, media: &Arc<crate::media::MediaStore>) {
        *self.media.lock().unwrap() = Arc::downgrade(media);
    }
    pub fn trim(&self) {
        let media = self.media.lock().unwrap().upgrade();
        if let Some(media) = media {
            self.indexes
                .lock()
                .unwrap()
                .retain(|(_, _, value)| media.available(value));
        }
    }
    pub fn restore(
        &self,
        namespace: &str,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<Value>> {
        crate::error::checkpoint(cancel)?;
        let mut indexes = self.indexes.lock().unwrap();
        let Some(at) = indexes
            .iter()
            .position(|(k, _, _)| k == &(namespace.into(), key.into()))
        else {
            return Ok(None);
        };
        let entry = indexes.remove(at).unwrap();
        if self
            .media
            .lock()
            .unwrap()
            .upgrade()
            .is_some_and(|media| !media.available(&entry.2))
        {
            return Ok(None);
        }
        let value = entry.2.clone();
        indexes.push_back(entry);
        Ok(Some(value))
    }
    pub fn store(
        &self,
        namespace: &str,
        key: &str,
        metadata: Value,
        cancel: &CancellationToken,
    ) -> Result<()> {
        crate::error::checkpoint(cancel)?;
        let bytes = serde_json::to_vec(&metadata)?.len();
        let mut indexes = self.indexes.lock().unwrap();
        indexes.retain(|((ns, k), _, _)| ns != namespace || k != key);
        indexes.push_back(((namespace.into(), key.into()), bytes, metadata));
        while indexes.len() > 1
            && indexes.iter().map(|(_, bytes, _)| bytes).sum::<usize>() > 64 * 1024 * 1024
        {
            indexes.pop_front();
        }
        Ok(())
    }
    pub(crate) fn prune(&self, namespace: &str, keep: usize) -> Result<()> {
        let mut indexes = self.indexes.lock().unwrap();
        let mut count = indexes
            .iter()
            .filter(|((ns, _), _, _)| ns == namespace)
            .count();
        indexes.retain(|((ns, _), _, _)| {
            if ns == namespace && count > keep {
                count -= 1;
                false
            } else {
                true
            }
        });
        Ok(())
    }
}
