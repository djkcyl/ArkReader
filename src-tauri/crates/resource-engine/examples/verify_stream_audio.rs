//! Compare indexed random reads with the existing decoder, using application-cached originals.
use anyhow::{ensure, Context, Result};
use arkreader_resource_engine::{audio_stream, unity::Unity};
use std::{path::PathBuf, time::Instant};
use tokio_util::sync::CancellationToken;
use unity_rs_core::audio::{write_direct_wav, DirectWavKind};

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let root = PathBuf::from(
        args.first()
            .context("Pass the application library and bundle names")?,
    )
    .join("cache/bundles");
    let mut results = Vec::new();
    for argument in &args[1..] {
        let (name, filter) = argument
            .split_once('#')
            .map_or((argument.as_str(), None), |(name, filter)| {
                (name, Some(filter))
            });
        let env = Unity::open(&[root.join(name)], CancellationToken::new())?;
        for object in env
            .primary_objects()
            .filter(|o| o.class_id() == 83 && filter.is_none_or(|name| o.name() == Some(name)))
        {
            let clip = object.read_audio_clip(Default::default())?;
            let Some(kind @ DirectWavKind::Fsb5Vorbis(stream)) = clip.direct_wav else {
                continue;
            };
            let begin = Instant::now();
            let wave = audio_stream::vorbis_wave(clip.payload.clone(), stream)?;
            let index_ms = begin.elapsed().as_secs_f64() * 1000.;
            let mut reference = Vec::new();
            write_direct_wav(&clip.payload, kind, 256 * 1024 * 1024, &mut reference)?;
            ensure!(wave.len() == reference.len() as u64, "Length mismatch");
            let begin = Instant::now();
            let mut checked = 0;
            let mut offset = 0;
            while offset < wave.len() {
                let len = (wave.len() - offset).min(65539) as usize;
                let mut bytes = vec![0; len];
                wave.read_exact_at(offset, &mut bytes)?;
                ensure!(
                    bytes == reference[offset as usize..offset as usize + len],
                    "Sequential PCM differs: {} at {}",
                    clip.name,
                    offset
                );
                offset += len as u64;
                checked += 1;
            }
            let full_ms = begin.elapsed().as_secs_f64() * 1000.;
            let begin = Instant::now();
            for offset in [
                0,
                1,
                40,
                43,
                44,
                45,
                (wave.len() / 3) | 1,
                wave.len() / 2 - 7,
                wave.len() - 41,
            ] {
                let len = (wave.len() - offset).min(32771) as usize;
                let mut bytes = vec![0; len];
                wave.read_exact_at(offset, &mut bytes)?;
                ensure!(
                    bytes == reference[offset as usize..offset as usize + len],
                    "Seek PCM differs: {} at {}",
                    clip.name,
                    offset
                );
                checked += 1;
            }
            results.push(serde_json::json!({"bundle":name,"name":clip.name,"frames":stream.frame_count,"channels":stream.channels,"bytes":wave.len(),"indexMs":index_ms,"fullDecodeMs":full_ms,"nineSeeksMs":begin.elapsed().as_secs_f64()*1000.,"matchingRanges":checked}));
        }
    }
    ensure!(!results.is_empty(), "No Vorbis clips were checked");
    println!("{}", serde_json::to_string_pretty(&results)?);
    Ok(())
}
