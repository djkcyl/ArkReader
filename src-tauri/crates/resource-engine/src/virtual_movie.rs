//! Seekable views of original Sofdec tracks; no demuxed or remuxed files.
use anyhow::{ensure, Context, Result};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;
use unity_rs_core::source::{Region, Source};

fn read<const N: usize>(source: &Region, offset: u64) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    source.read_exact_at(offset, &mut bytes)?;
    Ok(bytes)
}
fn join(parts: Vec<Region>) -> Result<Region> {
    Ok(Region::concatenate(parts, 16 * 1024 * 1024 * 1024)?)
}
pub fn tracks(source: &Region, cancel: &CancellationToken) -> Result<(Region, Option<Region>)> {
    let (mut offset, mut video, mut audio) = (0, Vec::new(), Vec::new());
    let mut expected_audio = false;
    while offset < source.len() {
        crate::error::checkpoint(cancel)?;
        if source.len() - offset < 32 {
            ensure!(
                source
                    .subregion(offset, source.len() - offset)?
                    .read_to_vec(32)?
                    .iter()
                    .all(|&b| b == 0),
                "Incomplete movie tail"
            );
            break;
        }
        let header = read::<32>(source, offset)?;
        ensure!(
            offset != 0 || &header[..4] == b"CRID",
            "Invalid movie header"
        );
        expected_audio |= &header[..4] == b"@SFA";
        if header.iter().all(|&b| b == 0) {
            offset += 32;
            continue;
        }
        let size = u32::from_be_bytes(header[4..8].try_into()?) as u64;
        let skip = header[9] as u64;
        let padding = u16::from_be_bytes(header[10..12].try_into()?) as u64;
        let end = offset
            .checked_add(8)
            .and_then(|n| n.checked_add(size))
            .context("Movie chunk overflow")?;
        ensure!(
            end <= source.len() && skip >= 24 && size >= skip + padding,
            "Invalid movie chunk bounds"
        );
        if header[15] == 0 && (&header[..4] == b"@SFV" || &header[..4] == b"@SFA") {
            ensure!(header[12] == 0, "Multiple movie tracks are unsupported");
            let part = source.subregion(offset + 8 + skip, size - skip - padding)?;
            if &header[..4] == b"@SFV" {
                video.push(part)
            } else {
                audio.push(part)
            }
        }
        offset = end;
    }
    ensure!(!video.is_empty(), "Movie video track missing");
    ensure!(
        !expected_audio || !audio.is_empty(),
        "Movie audio track missing"
    );
    Ok((
        join(video)?,
        if audio.is_empty() {
            None
        } else {
            Some(join(audio)?)
        },
    ))
}
fn vint(size: u64) -> Result<Vec<u8>> {
    let width = (1..=8)
        .find(|n| size < (1u64 << (7 * n)) - 1)
        .context("EBML element too large")?;
    let value = size | (1u64 << (7 * width));
    Ok(value.to_be_bytes()[8 - width..].to_vec())
}
fn id(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    bytes[bytes.iter().position(|&b| b != 0).unwrap_or(3)..].to_vec()
}
fn prefix(tag: u32, len: u64) -> Result<Vec<u8>> {
    let mut out = id(tag);
    out.extend(vint(len)?);
    Ok(out)
}
fn element(tag: u32, data: impl AsRef<[u8]>) -> Result<Vec<u8>> {
    let data = data.as_ref();
    let mut out = prefix(tag, data.len() as u64)?;
    out.extend(data);
    Ok(out)
}
fn integer(tag: u32, value: u64) -> Result<Vec<u8>> {
    element(tag, value.to_be_bytes())
}
fn master(tag: u32, parts: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    element(tag, parts.concat())
}
fn flags(frame: &Region) -> Result<(bool, bool)> {
    let bits = read::<1>(frame, 0)?;
    let mut at = 0;
    let mut bit = || {
        let v = (bits[at / 8] >> (7 - at % 8)) & 1;
        at += 1;
        v
    };
    ensure!(bit() == 1 && bit() == 0, "Invalid VP9 frame marker");
    let profile = bit() + 2 * bit();
    if profile == 3 {
        ensure!(bit() == 0, "Invalid VP9 profile")
    }
    if bit() == 1 {
        return Ok((false, true));
    }
    let key = bit() == 0;
    let show = bit() == 1;
    Ok((key, show))
}
struct Frame {
    data: Region,
    time: u64,
    key: bool,
    show: bool,
}
pub fn webm(ivf: &Region, cancel: &CancellationToken) -> Result<Region> {
    let header = read::<32>(ivf, 0)?;
    ensure!(
        &header[..4] == b"DKIF" && &header[8..12] == b"VP90",
        "Unsupported movie video codec"
    );
    let start = u16::from_le_bytes(header[6..8].try_into()?) as u64;
    let width = u16::from_le_bytes(header[12..14].try_into()?) as u64;
    let height = u16::from_le_bytes(header[14..16].try_into()?) as u64;
    let rate = u32::from_le_bytes(header[16..20].try_into()?) as u64;
    let scale = u32::from_le_bytes(header[20..24].try_into()?) as u64;
    ensure!(
        width > 0 && height > 0 && rate > 0 && scale > 0 && start >= 32,
        "Invalid IVF metadata"
    );
    let (mut at, mut frames) = (start, Vec::<Frame>::new());
    while at < ivf.len() {
        crate::error::checkpoint(cancel)?;
        let h = read::<12>(ivf, at)?;
        let size = u32::from_le_bytes(h[..4].try_into()?) as u64;
        let tick = u64::from_le_bytes(h[4..].try_into()?);
        ensure!(size >= 1, "Empty VP9 frame");
        let data = ivf.subregion(at + 12, size)?;
        let (key, show) = flags(&data)?;
        let time = u64::try_from(u128::from(tick) * u128::from(scale) * 1000 / u128::from(rate))?;
        ensure!(
            frames.last().is_none_or(|f| f.time <= time),
            "Movie timestamps run backwards"
        );
        frames.push(Frame {
            data,
            time,
            key,
            show,
        });
        at = at.checked_add(12 + size).context("IVF offset overflow")?;
        ensure!(frames.len() <= 2_000_000, "Too many movie frames");
    }
    ensure!(
        frames.first().is_some_and(|f| f.key),
        "Movie must start with a keyframe"
    );
    let ebml = master(
        0x1a45dfa3,
        vec![
            integer(0x4286, 1)?,
            integer(0x42f7, 1)?,
            integer(0x42f2, 4)?,
            integer(0x42f3, 8)?,
            element(0x4282, b"webm")?,
            integer(0x4287, 4)?,
            integer(0x4285, 2)?,
        ],
    )?;
    let duration = frames.last().unwrap().time as f64 + 1000. * scale as f64 / rate as f64;
    let info = master(
        0x1549a966,
        vec![
            integer(0x2ad7b1, 1_000_000)?,
            element(0x4489, duration.to_be_bytes())?,
            element(0x4d80, b"ArkReader")?,
            element(0x5741, b"ArkReader")?,
        ],
    )?;
    let tracks = master(
        0x1654ae6b,
        vec![master(
            0xae,
            vec![
                integer(0xd7, 1)?,
                integer(0x73c5, 1)?,
                integer(0x83, 1)?,
                integer(0x9c, 0)?,
                element(0x86, b"V_VP9")?,
                integer(0x23e383, 1_000_000_000 * scale / rate)?,
                master(0xe0, vec![integer(0xb0, width)?, integer(0xba, height)?])?,
            ],
        )?],
    )?;
    let mut clusters = Vec::new();
    let mut cues = Vec::new();
    let mut index = 0;
    while index < frames.len() {
        let first = &frames[index];
        let mut end = index + 1;
        while end < frames.len() && !frames[end].key && frames[end].time - first.time <= 30_000 {
            end += 1;
        }
        let mut parts = vec![Region::from_bytes(integer(0xe7, first.time)?)];
        for frame in &frames[index..end] {
            let mut h = prefix(0xa3, 4 + frame.data.len())?;
            h.push(0x81);
            h.extend(((frame.time - first.time) as i16).to_be_bytes());
            h.push(if frame.key { 0x80 } else { 0 } | if frame.show { 0 } else { 8 });
            parts.push(Region::from_bytes(h));
            parts.push(frame.data.clone());
        }
        let body = join(parts)?;
        let cluster = join(vec![
            Region::from_bytes(prefix(0x1f43b675, body.len())?),
            body,
        ])?;
        if first.key {
            cues.push((first.time, clusters.len()));
        }
        clusters.push(cluster);
        index = end;
    }
    let make_cues = |offset: u64| -> Result<Vec<u8>> {
        let mut positions = Vec::new();
        let mut at = offset;
        for cluster in &clusters {
            positions.push(at);
            at += cluster.len();
        }
        master(
            0x1c53bb6b,
            cues.iter()
                .map(|(time, index)| {
                    master(
                        0xbb,
                        vec![
                            integer(0xb3, *time)?,
                            master(
                                0xb7,
                                vec![integer(0xf7, 1)?, integer(0xf1, positions[*index])?],
                            )?,
                        ],
                    )
                })
                .collect::<Result<Vec<_>>>()?,
        )
    };
    let seek = |position| {
        master(
            0x114d9b74,
            vec![master(
                0x4dbb,
                vec![element(0x53ab, id(0x1c53bb6b))?, integer(0x53ac, position)?],
            )?],
        )
    };
    let seek_size = seek(0)?.len();
    let cue_pos = (seek_size + info.len() + tracks.len()) as u64;
    let cue_size = make_cues(0)?.len() as u64;
    let cues = make_cues(cue_pos + cue_size)?;
    // GStreamer follows SeekHead entries immediately in pull mode. Publish
    // track metadata first so it can attach cue entries to their video track.
    let mut body = vec![
        Region::from_bytes(info),
        Region::from_bytes(tracks),
        Region::from_bytes(seek(cue_pos)?),
        Region::from_bytes(cues),
    ];
    body.extend(clusters);
    let segment = join(body)?;
    join(vec![
        Region::from_bytes(ebml),
        Region::from_bytes(prefix(0x18538067, segment.len())?),
        segment,
    ])
}

struct Adx {
    input: Region,
    offset: u64,
    channels: usize,
    frames: u64,
    coeff: [i64; 2],
    checkpoints: Vec<Vec<[i32; 2]>>,
    header: Vec<u8>,
}
struct AudioPages {
    input: Region,
    pages: Mutex<VecDeque<(u64, Vec<u8>)>>,
}
impl Source for AudioPages {
    fn len(&self) -> u64 {
        self.input.len()
    }
    fn read_exact_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        (|| -> Result<()> {
            ensure!(
                offset
                    .checked_add(out.len() as u64)
                    .is_some_and(|end| end <= self.len()),
                "Audio input range outside source"
            );
            let mut pages = self.pages.lock().unwrap();
            let mut done = 0;
            while done < out.len() {
                let at = offset + done as u64;
                let start = at / 65536 * 65536;
                let index = pages.iter().position(|(key, _)| *key == start);
                let entry = if let Some(i) = index {
                    pages.remove(i).unwrap()
                } else {
                    let mut bytes = vec![0; (self.len() - start).min(65536) as usize];
                    self.input.read_exact_at(start, &mut bytes)?;
                    (start, bytes)
                };
                let within = (at - start) as usize;
                let count = (out.len() - done).min(entry.1.len() - within);
                out[done..done + count].copy_from_slice(&entry.1[within..within + count]);
                done += count;
                pages.push_front(entry);
                while pages.len() > 2 {
                    pages.pop_back();
                }
            }
            Ok(())
        })()
        .map_err(io::Error::other)
    }
}
impl Adx {
    fn block(&self, index: u64, state: &mut [[i32; 2]], out: &mut [i16]) -> Result<()> {
        let mut storage = [0u8; 18 * 8];
        let bytes = &mut storage[..18 * self.channels];
        self.input
            .read_exact_at(self.offset + index * bytes.len() as u64, bytes)?;
        for channel in 0..self.channels {
            let block = &bytes[channel * 18..(channel + 1) * 18];
            let scale = u16::from_be_bytes(block[..2].try_into()?) as i64;
            ensure!(scale < 0x8000, "Premature ADX end marker");
            for i in 0..32 {
                let nibble = (block[2 + i / 2] >> if i % 2 == 0 { 4 } else { 0 }) & 15;
                let residual = if nibble >= 8 {
                    i64::from(nibble) - 16
                } else {
                    i64::from(nibble)
                };
                let prior = state[channel];
                let value = (residual * scale
                    + ((self.coeff[0] * i64::from(prior[0]) + self.coeff[1] * i64::from(prior[1]))
                        >> 12))
                    .clamp(-32768, 32767) as i16;
                state[channel] = [i32::from(value), prior[0]];
                out[i * self.channels + channel] = value;
            }
        }
        Ok(())
    }
}
impl Source for Adx {
    fn len(&self) -> u64 {
        44 + self.frames * self.channels as u64 * 2
    }
    fn read_exact_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        (|| -> Result<()> {
            ensure!(
                offset
                    .checked_add(out.len() as u64)
                    .is_some_and(|n| n <= self.len()),
                "Audio range outside source"
            );
            let mut written = 0;
            let mut at = offset;
            if at < 44 {
                let count = (44 - at).min(out.len() as u64) as usize;
                out[..count].copy_from_slice(&self.header[at as usize..at as usize + count]);
                written += count;
                at += count as u64;
            }
            if written == out.len() {
                return Ok(());
            }
            let block_bytes = self.channels as u64 * 64;
            let first = (at - 44) / block_bytes;
            let checkpoint = first / 256;
            let mut state = self.checkpoints[checkpoint as usize].clone();
            let mut samples = [0i16; 32 * 8];
            let mut block = checkpoint * 256;
            while written < out.len() {
                self.block(block, &mut state, &mut samples)?;
                if block >= first {
                    let mut storage = [0u8; 32 * 8 * 2];
                    let bytes = &mut storage[..32 * self.channels * 2];
                    for (sample, out) in samples[..32 * self.channels]
                        .iter()
                        .zip(bytes.as_chunks_mut::<2>().0)
                    {
                        out.copy_from_slice(&sample.to_le_bytes());
                    }
                    let skip = if block == first {
                        ((at - 44) % block_bytes) as usize
                    } else {
                        0
                    };
                    let count = (out.len() - written).min(bytes.len() - skip);
                    out[written..written + count].copy_from_slice(&bytes[skip..skip + count]);
                    written += count;
                }
                block += 1;
            }
            Ok(())
        })()
        .map_err(io::Error::other)
    }
}
pub fn wav(input: Region, cancel: &CancellationToken) -> Result<Region> {
    let length = input.len();
    let input = Region::new(
        Arc::new(AudioPages {
            input,
            pages: Mutex::new(VecDeque::new()),
        }),
        0,
        length,
    )?;
    let h = read::<24>(&input, 0)?;
    ensure!(
        &h[..2] == b"\x80\x00" && h[4..7] == [3, 18, 4] && h[7] > 0 && h[7] <= 8,
        "Unsupported ADX format"
    );
    let offset = u16::from_be_bytes(h[2..4].try_into()?) as u64 + 4;
    ensure!(
        offset >= 24 && offset <= input.len(),
        "Invalid ADX header size"
    );
    ensure!(
        read::<6>(&input, offset - 6)? == *b"(c)CRI",
        "Invalid ADX signature"
    );
    let channels = h[7] as usize;
    let rate = u32::from_be_bytes(h[8..12].try_into()?);
    let frames = u32::from_be_bytes(h[12..16].try_into()?) as u64;
    ensure!(
        rate > 0
            && rate <= 384000
            && frames > 0
            && offset + frames.div_ceil(32) * 18 * channels as u64 <= input.len(),
        "Invalid ADX sample range"
    );
    let cutoff = u16::from_be_bytes(h[16..18].try_into()?) as f64;
    let a = std::f64::consts::SQRT_2 - (2. * std::f64::consts::PI * cutoff / f64::from(rate)).cos();
    let b = std::f64::consts::SQRT_2 - 1.;
    let c = (a - ((a + b) * (a - b)).sqrt()) / b;
    let coeff = [
        ((c * 8192.) as f32).round_ties_even() as i64,
        ((-(c * c) * 4096.) as f32).round_ties_even() as i64,
    ];
    let size = u32::try_from(frames * channels as u64 * 2)?;
    let mut header = Vec::new();
    header.extend(b"RIFF");
    header.extend(
        size.checked_add(36)
            .context("PCM track exceeds WAVE size limit")?
            .to_le_bytes(),
    );
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(1u16.to_le_bytes());
    header.extend((channels as u16).to_le_bytes());
    header.extend(rate.to_le_bytes());
    header.extend((rate * channels as u32 * 2).to_le_bytes());
    header.extend((channels as u16 * 2).to_le_bytes());
    header.extend(16u16.to_le_bytes());
    header.extend(b"data");
    header.extend(size.to_le_bytes());
    let mut source = Adx {
        input,
        offset,
        channels,
        frames,
        coeff,
        checkpoints: Vec::new(),
        header,
    };
    let mut state = vec![[0, 0]; channels];
    let mut samples = vec![0; 32 * channels];
    for i in 0..frames.div_ceil(32) {
        if i % 256 == 0 {
            crate::error::checkpoint(cancel)?;
            source.checkpoints.push(state.clone());
        }
        source.block(i, &mut state, &mut samples)?;
    }
    let size = source.len();
    Ok(Region::new(Arc::new(source), 0, size)?)
}
