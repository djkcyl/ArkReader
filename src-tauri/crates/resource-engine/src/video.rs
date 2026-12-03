//! Original MP4 ranges and seekable, source-backed Sofdec views.
use crate::{
    media::{Asset, MediaStore, MovieTrack, Resource, VideoAsset},
    source::Source,
    virtual_movie,
};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use unity_rs_core::source::Region;
#[derive(Clone)]
pub struct Decoder {
    pub executable: PathBuf,
}
fn hash(region: &Region, cancel: &CancellationToken) -> Result<String> {
    let mut digest = Sha256::new();
    let mut bytes = vec![0; 256 * 1024];
    let mut offset = 0;
    while offset < region.len() {
        crate::error::checkpoint(cancel)?;
        let count = (region.len() - offset).min(bytes.len() as u64) as usize;
        region.read_exact_at(offset, &mut bytes[..count])?;
        digest.update(&bytes[..count]);
        offset += count as u64;
    }
    Ok(format!("{:x}", digest.finalize()))
}
fn publish(
    region: Region,
    extension: &str,
    store: &MediaStore,
    cancel: &CancellationToken,
) -> Result<MovieTrack> {
    let sha256 = hash(&region, cancel)?;
    let size = region.len();
    let url = store.register(format!("{sha256}.{extension}"), Resource::Region(region))?;
    Ok(MovieTrack { url, sha256, size })
}
impl Decoder {
    pub async fn export(&self, source: &Source, bundle: &str, store: &MediaStore) -> Result<Asset> {
        let entry = source
            .manifest
            .entries
            .get(bundle)
            .context("Movie manifest entry missing")?
            .clone();
        let bundle = bundle.to_owned();
        let store = store.clone();
        let original = source.bundle(&bundle).await?;
        let input = Region::from_file(original)?;
        let cancel = source.cancellation();
        crate::runtime::blocking(move || {
            let (movie, audio, codecs) = if bundle.ends_with(".mp4") {
                let mut header = [0; 12];
                input.read_exact_at(0, &mut header)?;
                ensure!(&header[4..8] == b"ftyp", "Invalid original MP4 header");
                (publish(input, "mp4", &store, &cancel)?, None, "h264,aac")
            } else {
                let (picture, sound) = virtual_movie::tracks(&input, &cancel)?;
                let movie = publish(
                    virtual_movie::webm(&picture, &cancel)?,
                    "webm",
                    &store,
                    &cancel,
                )?;
                let audio = sound
                    .map(|s| publish(virtual_movie::wav(s, &cancel)?, "wav", &store, &cancel))
                    .transpose()?;
                (movie, audio, "vp9")
            };
            Ok(Asset::Video(VideoAsset {
                url: movie.url,
                sha256: movie.sha256,
                size: movie.size,
                codecs: codecs.into(),
                audio,
                bundle,
                md5: entry.md5.clone(),
                source: None,
            }))
        })
        .await?
    }
}
