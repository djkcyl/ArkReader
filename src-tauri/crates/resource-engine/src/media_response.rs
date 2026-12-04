//! Serve source-backed assets without staging media files.
use crate::{engine::Engine, media::Resource};
use anyhow::{Context, Result};
use axum::{
    body::{Body, Bytes},
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use image::ImageEncoder;
use std::io::{self, Write};

fn size(resource: &Resource, raw: bool) -> Result<Option<u64>> {
    Ok(match resource {
        Resource::Image(p) => raw.then_some(8 + u64::from(p.width()) * u64::from(p.height()) * 4),
        Resource::Audio(a) => {
            let a = a.load()?;
            Some(unity_rs_core::audio::direct_wav_output_size(
                &a.payload,
                a.direct_wav.context("Unsupported audio")?,
            )?)
        }
        Resource::Region(r) => Some(r.len()),
        Resource::Bytes(b) => Some(b.len() as u64),
    })
}
fn produce(resource: &Resource, raw: bool, webp: bool, out: &mut impl Write) -> Result<()> {
    match resource {
        Resource::Image(p) => {
            let pixels = p.decode()?;
            if raw {
                out.write_all(&pixels.width().to_le_bytes())?;
                out.write_all(&pixels.height().to_le_bytes())?;
                out.write_all(pixels.as_raw())?;
            } else if webp {
                image::codecs::webp::WebPEncoder::new_lossless(out).write_image(
                    pixels.as_raw(),
                    pixels.width(),
                    pixels.height(),
                    image::ExtendedColorType::Rgba8,
                )?;
            } else {
                image::codecs::png::PngEncoder::new_with_quality(
                    out,
                    image::codecs::png::CompressionType::Fast,
                    image::codecs::png::FilterType::Adaptive,
                )
                .write_image(
                    pixels.as_raw(),
                    pixels.width(),
                    pixels.height(),
                    image::ExtendedColorType::Rgba8,
                )?;
            }
        }
        Resource::Audio(a) => {
            let a = a.load()?;
            unity_rs_core::audio::write_direct_wav(
                &a.payload,
                a.direct_wav.context("Unsupported audio")?,
                512 * 1024 * 1024,
                out,
            )?;
        }
        Resource::Region(r) => {
            r.copy_range(0, r.len(), out)?;
        }
        Resource::Bytes(b) => out.write_all(b)?,
    }
    Ok(())
}
pub async fn serve(engine: &Engine, name: &str, headers: &HeaderMap) -> Result<Response> {
    if let Some(name) = name.strip_prefix("texture-info/") {
        let resource = engine
            .store
            .resource(name)
            .context("Texture handle expired")?;
        let value = if let Resource::Image(plan) = resource {
            if let Some(t) = plan.compressed {
                let t = t.load()?;
                let mut offset = 0;
                let mut levels = Vec::new();
                for level in 0..t.mip_count {
                    let region = t.mip_region(level)?;
                    let (w, h) = t.mip_dimensions(level)?;
                    levels.push(serde_json::json!({"width":w,"height":h,"offset":offset,"length":region.len()}));
                    offset += region.len();
                }
                serde_json::json!({"format":t.format.0,"width":t.width,"height":t.height,"levels":levels})
            } else {
                serde_json::Value::Null
            }
        } else {
            serde_json::Value::Null
        };
        return Ok(Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(serde_json::to_vec(&value)?))?);
    }
    if let Some(name) = name.strip_prefix("audio-info/") {
        let mut resource = engine
            .store
            .resource(name)
            .context("Audio resource handle expired")?;
        if let Resource::Audio(audio) = &resource {
            if let Some(wave) = audio.cached_wave() {
                resource = Resource::Region(wave);
            }
        }
        let length = size(&resource, false)?.context("Audio size unavailable")?;
        struct Header(Vec<u8>);
        impl Write for Header {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                let left = 4096usize.saturating_sub(self.0.len());
                self.0.extend_from_slice(&b[..left.min(b.len())]);
                if b.len() > left {
                    Err(io::Error::other("Header complete"))
                } else {
                    Ok(b.len())
                }
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut out = Header(Vec::new());
        let result = produce(&resource, false, false, &mut out);
        if out.0.len() < 44 {
            result?;
        }
        let bytes = &out.0;
        anyhow::ensure!(
            bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WAVE"),
            "Audio is not PCM WAVE"
        );
        let (mut at, mut format, mut channels, mut rate, mut bits) =
            (12usize, 0u16, 0u16, 0u32, 0u16);
        while at + 8 <= bytes.len() {
            let tag = &bytes[at..at + 4];
            let count = u32::from_le_bytes(bytes[at + 4..at + 8].try_into()?) as usize;
            if tag == b"fmt " && count >= 16 && at + 24 <= bytes.len() {
                format = u16::from_le_bytes(bytes[at + 8..at + 10].try_into()?);
                channels = u16::from_le_bytes(bytes[at + 10..at + 12].try_into()?);
                rate = u32::from_le_bytes(bytes[at + 12..at + 16].try_into()?);
                bits = u16::from_le_bytes(bytes[at + 22..at + 24].try_into()?);
            }
            if tag == b"data" {
                anyhow::ensure!(
                    matches!(format, 1 | 3)
                        && channels > 0
                        && rate > 0
                        && matches!(bits, 8 | 16 | 24 | 32),
                    "Unsupported PCM output"
                );
                let align = u64::from(channels) * u64::from(bits / 8);
                let offset = (at + 8) as u64;
                let frames = (count as u64).min(length.saturating_sub(offset)) / align;
                let info = serde_json::json!({"format":format,"channels":channels,"sampleRate":rate,"bits":bits,"dataOffset":offset,"frames":frames,"byteLength":length,"duration":frames as f64/f64::from(rate)});
                return Ok(Response::builder()
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::CACHE_CONTROL, "no-store")
                    .body(Body::from(serde_json::to_vec(&info)?))?);
            }
            at = at
                .checked_add(8 + count + (count % 2))
                .context("Invalid PCM chunk size")?;
        }
        anyhow::bail!("Audio PCM header unavailable")
    }
    let compressed = name.starts_with("compressed/");
    let name = name.strip_prefix("compressed/").unwrap_or(name);
    let (name, raw) = name
        .strip_prefix("pixels/")
        .map_or((name, false), |s| (s, true));
    crate::cache::resource_path(name)?;
    let mut resource = engine
        .store
        .resource(name)
        .context("Resource handle is no longer available")?;
    if compressed {
        let Resource::Image(plan) = resource else {
            anyhow::bail!("Resource is not a texture")
        };
        let t = plan
            .compressed
            .context("Texture requires CPU decoding")?
            .load()?;
        let parts = (0..t.mip_count)
            .map(|level| t.mip_region(level))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        resource = Resource::Region(unity_rs_core::source::Region::concatenate(
            parts,
            512 * 1024 * 1024,
        )?);
    }
    let mut indexed_audio = false;
    if let Resource::Audio(audio) = &resource {
        let wave = if headers.contains_key(header::RANGE) {
            audio.seekable_wave()?
        } else {
            audio.cached_wave()
        };
        if let Some(wave) = wave {
            resource = Resource::Region(wave);
            indexed_audio = true;
        }
    }
    let raw = raw && matches!(resource, Resource::Image(_));
    let size = size(&resource, raw)?;
    let mut start = 0;
    let mut length = size;
    let mut partial = false;
    if let (Some(size), Some(range)) = (
        size,
        headers.get(header::RANGE).and_then(|s| s.to_str().ok()),
    ) {
        let parsed = (|| {
            let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
            if first.is_empty() {
                let count = last.parse::<u64>().ok()?.min(size);
                (count > 0).then_some((size - count, size - 1))
            } else {
                let first = first.parse::<u64>().ok()?;
                let end = if last.is_empty() {
                    size.checked_sub(1)?
                } else {
                    last.parse::<u64>().ok()?.min(size.checked_sub(1)?)
                };
                (first <= end).then_some((first, end))
            }
        })();
        let Some((first, end)) = parsed else {
            return Ok(Response::builder()
                .status(416)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty())?);
        };
        start = first;
        length = Some(end - first + 1);
        partial = true;
    }
    let ext = name.rsplit('.').next().unwrap_or("");
    let mime = if raw {
        "application/x-ark-rgba"
    } else if compressed {
        "application/octet-stream"
    } else {
        match ext {
            "png" => "image/png",
            "webp" => "image/webp",
            "wav" => "audio/wav",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "json" => "application/json",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            _ => "application/octet-stream",
        }
    };
    // Backpressure on an already encoded file/audio range is I/O, not decoding.
    // Holding these permits for the lifetime of such streams can starve both
    // image decoders (e.g. during music crossfades or video prebuffering).
    let permit = if matches!(resource, Resource::Image(_) | Resource::Audio(_)) {
        Some(engine.decode.clone().acquire_owned().await?)
    } else {
        None
    };
    #[cfg(not(target_os = "emscripten"))]
    let body = {
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, io::Error>>(2);
        let webp = ext == "webp";
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if tx.is_closed() {
                return;
            }
            struct Output {
                tx: tokio::sync::mpsc::Sender<Result<Bytes, io::Error>>,
                skip: u64,
                left: Option<u64>,
            }
            impl Write for Output {
                fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                    if self.left == Some(0) {
                        return Err(io::Error::other("Range complete"));
                    }
                    if self.tx.is_closed() {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "Resource request closed",
                        ));
                    }
                    let skip = self.skip.min(bytes.len() as u64) as usize;
                    self.skip -= skip as u64;
                    let bytes_out = &bytes[skip..];
                    let count = self
                        .left
                        .map_or(bytes_out.len(), |n| n.min(bytes_out.len() as u64) as usize);
                    for chunk in bytes_out[..count].chunks(65536) {
                        self.tx
                            .blocking_send(Ok(Bytes::copy_from_slice(chunk)))
                            .map_err(|_| {
                                io::Error::new(io::ErrorKind::BrokenPipe, "Resource request closed")
                            })?;
                    }
                    if let Some(left) = &mut self.left {
                        *left -= count as u64;
                    }
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> io::Result<()> {
                    Ok(())
                }
            }
            let mut output = Output {
                tx: tx.clone(),
                skip: start,
                left: length,
            };
            let result = match &resource {
                Resource::Region(r) => r
                    .copy_range(
                        start,
                        length.unwrap_or(r.len()),
                        &mut Output {
                            tx: tx.clone(),
                            skip: 0,
                            left: None,
                        },
                    )
                    .map(|_| ())
                    .map_err(anyhow::Error::from),
                _ => produce(&resource, raw, webp, &mut output),
            };
            if let Err(error) = result {
                if output.left != Some(0) {
                    let _ = tx.blocking_send(Err(io::Error::other(error)));
                }
            }
        });
        Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|v| (v, rx))
        }))
    };
    #[cfg(target_os = "emscripten")]
    let body = {
        // Wasm executes synchronous codecs in its dedicated worker. Region
        // reads remain range-bound; decoded output is transferred, never saved.
        if let Resource::Region(r) = resource {
            drop(permit);
            let end = start + length.unwrap_or(r.len());
            Body::from_stream(futures_util::stream::unfold(
                (r, start, end),
                |(r, at, end)| async move {
                    if at >= end {
                        return None;
                    }
                    tokio::task::yield_now().await;
                    let size = (end - at).min(65536) as usize;
                    let mut bytes = vec![0; size];
                    let result = r
                        .read_exact_at(at, &mut bytes)
                        .map(|_| Bytes::from(bytes))
                        .map_err(io::Error::other);
                    Some((result, (r, at + size as u64, end)))
                },
            ))
        } else {
            struct Slice {
                skip: u64,
                left: Option<u64>,
                bytes: Vec<u8>,
            }
            impl Write for Slice {
                fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                    if self.left == Some(0) {
                        return Err(io::Error::other("Range complete"));
                    }
                    let skip = self.skip.min(b.len() as u64) as usize;
                    self.skip -= skip as u64;
                    let count = self
                        .left
                        .map_or(b.len() - skip, |n| n.min((b.len() - skip) as u64) as usize);
                    self.bytes.extend_from_slice(&b[skip..skip + count]);
                    if let Some(n) = &mut self.left {
                        *n -= count as u64;
                    }
                    Ok(b.len())
                }
                fn flush(&mut self) -> io::Result<()> {
                    Ok(())
                }
            }
            let mut out = Slice {
                skip: start,
                left: length,
                bytes: Vec::new(),
            };
            let result = produce(&resource, raw, ext == "webp", &mut out);
            if out.left != Some(0) {
                result?;
            }
            drop(permit);
            Body::from(out.bytes)
        }
    };
    let mut builder = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store");
    if let Some(length) = length {
        builder = builder.header(header::CONTENT_LENGTH, length);
    }
    if indexed_audio {
        builder = builder.header("x-ark-audio-seek", "indexed-vorbis");
    }
    if let Some(size) = size {
        builder = builder.header(header::ACCEPT_RANGES, "bytes");
        if partial {
            builder = builder.header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{}/{size}", start + length.unwrap() - 1),
            );
        }
    }
    Ok(builder.body(body)?)
}
