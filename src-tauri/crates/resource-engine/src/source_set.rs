//! A small recipe owns source identities, not a permanently mounted Unity collection.
use anyhow::{ensure, Result};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};
use tokio_util::sync::CancellationToken;
use unity_rs_core::studio::Studio;

#[derive(Clone)]
pub struct SourceSet {
    pub key: String,
    pub has_atlas: bool,
    pub metadata_bytes: usize,
    inputs: Arc<Vec<(String, PathBuf)>>,
    stamps: Arc<Vec<(u64, Option<SystemTime>)>>,
}
type Cache = VecDeque<(String, Arc<Studio>)>;
static MOUNTED: LazyLock<Mutex<Cache>> = LazyLock::new(|| Mutex::new(VecDeque::new()));
impl SourceSet {
    pub fn new(inputs: &[(String, PathBuf)], has_atlas: bool) -> Result<Self> {
        let stamps = inputs
            .iter()
            .map(|(_, p)| {
                let m = std::fs::metadata(p)?;
                Ok((m.len(), m.modified().ok()))
            })
            .collect::<Result<Vec<_>>>()?;
        let key = crate::artifacts::fingerprint(&(inputs, &stamps))?;
        Ok(Self {
            key,
            has_atlas,
            metadata_bytes: inputs
                .iter()
                .map(|(n, p)| n.len() + p.as_os_str().len() * 2 + 96)
                .sum(),
            inputs: Arc::new(inputs.to_vec()),
            stamps: Arc::new(stamps),
        })
    }
    pub fn load(&self) -> Result<Arc<Studio>> {
        for ((_, p), (size, time)) in self.inputs.iter().zip(self.stamps.iter()) {
            let m = std::fs::metadata(p)?;
            ensure!(
                m.len() == *size && m.modified().ok() == *time,
                "Original resource changed; reopen the scene"
            );
        }
        let mut cache = MOUNTED.lock().unwrap();
        if let Some(index) = cache.iter().position(|(key, _)| key == &self.key) {
            let entry = cache.remove(index).unwrap();
            let result = entry.1.clone();
            cache.push_front(entry);
            return Ok(result);
        }
        // Bound retained decoded sprite pages as well as collection metadata.
        let studio = Arc::new(crate::unity::open_many(
            &self
                .inputs
                .iter()
                .map(|(_, p)| p.clone())
                .collect::<Vec<_>>(),
            CancellationToken::new(),
        )?);
        cache.push_front((self.key.clone(), studio.clone()));
        while cache.len() > 2 {
            cache.pop_back();
        }
        Ok(studio)
    }
}
pub fn release_idle() {
    MOUNTED.lock().unwrap().clear();
}
