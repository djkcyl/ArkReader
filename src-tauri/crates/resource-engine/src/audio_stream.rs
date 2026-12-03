//! FMOD Vorbis packet index. Seeking decodes one overlap packet, not the song prefix.
//! Codec setup data is from unity-rs-core/fsbex; see licenses/FSB-Vorbis-MIT.md.
use anyhow::{ensure, Context, Result};
use lewton::{
    audio::{get_decoded_sample_count, read_audio_packet, PreviousWindowRight},
    header::{read_header_ident, read_header_setup, IdentHeader, SetupHeader},
};
use std::{
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
};
use unity_rs_core::{
    audio::Fsb5VorbisStream,
    source::{Region, Source},
};

static SETUPS: &[u8] = include_bytes!("../assets/codec/fsb-vorbis-headers.bin");
fn setup_packet(crc: u32) -> Result<&'static [u8]> {
    ensure!(
        SETUPS.get(..8) == Some(b"FSBVORB1"),
        "Invalid Vorbis codec dictionary"
    );
    let word = |at: usize| -> Result<u32> {
        Ok(u32::from_le_bytes(
            SETUPS
                .get(at..at + 4)
                .context("Invalid Vorbis dictionary offset")?
                .try_into()?,
        ))
    };
    let count = word(8)? as usize;
    let mut lo = 0;
    let mut hi = count;
    while lo < hi {
        let mid = (lo + hi) / 2;
        let at = 12 + mid * 12;
        let key = word(at)?;
        if key < crc {
            lo = mid + 1;
        } else if key > crc {
            hi = mid;
        } else {
            let start = word(at + 4)? as usize;
            let size = word(at + 8)? as usize;
            return SETUPS
                .get(
                    start
                        ..start
                            .checked_add(size)
                            .context("Vorbis dictionary overflow")?,
                )
                .context("Invalid Vorbis setup packet");
        }
    }
    anyhow::bail!("Unknown Vorbis setup {crc:08x}")
}
struct Packet {
    offset: u64,
    bytes: u16,
    start: u64,
    frames: u64,
}
struct VorbisWave {
    payload: Region,
    info: IdentHeader,
    setup: SetupHeader,
    packets: Vec<Packet>,
    stream: Fsb5VorbisStream,
    order: &'static [usize],
    header: [u8; 44],
}
fn channels(n: u16) -> Result<&'static [usize]> {
    Ok(match n {
        1 => &[0],
        2 => &[0, 1],
        3 => &[0, 2, 1],
        4 => &[0, 1, 2, 3],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => anyhow::bail!("Unsupported Vorbis speaker layout"),
    })
}
fn checked<T>(decode: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(decode)).map_err(|_| anyhow::anyhow!("Invalid Vorbis packet"))?
}

pub fn vorbis_wave(payload: Region, stream: Fsb5VorbisStream) -> Result<Region> {
    let mut id = [0u8; 30];
    id[0] = 1;
    id[1..7].copy_from_slice(b"vorbis");
    id[11] = u8::try_from(stream.channels)?;
    id[12..16].copy_from_slice(&stream.sample_rate.to_le_bytes());
    id[28] = 0xb8;
    id[29] = 1;
    let (info, setup) = checked(|| {
        Ok((
            read_header_ident(&id)?,
            read_header_setup(setup_packet(stream.setup_crc)?, id[11], (8, 11))?,
        ))
    })?;
    let mut packets = Vec::new();
    let mut at = stream.data_offset;
    let end = at
        .checked_add(stream.data_length)
        .context("Vorbis source overflow")?;
    ensure!(end <= payload.len(), "Vorbis source outside bundle");
    let mut frames = 0u64;
    while frames < stream.frame_count {
        ensure!(at + 2 <= end, "Vorbis stream ended early");
        let mut length = [0; 2];
        payload.read_exact_at(at, &mut length)?;
        let bytes = u16::from_le_bytes(length);
        at += 2;
        ensure!(
            bytes > 0 && bytes < u16::MAX && at + u64::from(bytes) <= end,
            "Invalid Vorbis packet size"
        );
        let mut first = [0; 8];
        let n = usize::from(bytes).min(first.len());
        payload.read_exact_at(at, &mut first[..n])?;
        let count = checked(|| Ok(get_decoded_sample_count(&info, &setup, &first[..n])?))? as u64;
        let count = if packets.is_empty() {
            0
        } else {
            count.min(stream.frame_count - frames)
        };
        packets.push(Packet {
            offset: at,
            bytes,
            start: frames,
            frames: count,
        });
        frames += count;
        at += u64::from(bytes);
        ensure!(
            packets.len() as u64 <= stream.frame_count.div_ceil(128) + 2,
            "Vorbis packet index exceeds sample bound"
        );
    }
    let data = u32::try_from(stream.frame_count * u64::from(stream.channels) * 2)?;
    let mut header = [0u8; 44];
    header[..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(
        &data
            .checked_add(36)
            .context("Vorbis track exceeds WAVE limit")?
            .to_le_bytes(),
    );
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&stream.channels.to_le_bytes());
    header[24..28].copy_from_slice(&stream.sample_rate.to_le_bytes());
    header[28..32]
        .copy_from_slice(&(stream.sample_rate * u32::from(stream.channels) * 2).to_le_bytes());
    header[32..34].copy_from_slice(&(stream.channels * 2).to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data.to_le_bytes());
    let source = VorbisWave {
        payload,
        info,
        setup,
        packets,
        stream,
        order: channels(stream.channels)?,
        header,
    };
    let size = source.len();
    Ok(Region::new(Arc::new(source), 0, size)?)
}
impl VorbisWave {
    fn packet(&self, index: usize, window: &mut PreviousWindowRight) -> Result<Vec<Vec<i16>>> {
        let packet = &self.packets[index];
        let bytes = self
            .payload
            .subregion(packet.offset, u64::from(packet.bytes))?
            .read_to_vec(65535)?;
        checked(|| Ok(read_audio_packet(&self.info, &self.setup, &bytes, window)?))
    }
}
impl Source for VorbisWave {
    fn len(&self) -> u64 {
        44 + self.stream.frame_count * u64::from(self.stream.channels) * 2
    }
    fn read_exact_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        (|| -> Result<()> {
            ensure!(
                offset
                    .checked_add(out.len() as u64)
                    .is_some_and(|end| end <= self.len()),
                "PCM range outside track"
            );
            let mut done = 0;
            let mut at = offset;
            if at < 44 {
                let size = (44 - at).min(out.len() as u64) as usize;
                out[..size].copy_from_slice(&self.header[at as usize..at as usize + size]);
                done += size;
                at += size as u64;
            }
            if done == out.len() {
                return Ok(());
            }
            let stride = u64::from(self.stream.channels) * 2;
            let frame = (at - 44) / stride;
            let mut index = self
                .packets
                .partition_point(|p| p.start + p.frames <= frame);
            ensure!(
                index > 0 && index < self.packets.len(),
                "PCM seek has no overlap packet"
            );
            let mut window = PreviousWindowRight::new();
            self.packet(index - 1, &mut window)?;
            while done < out.len() {
                let packet = &self.packets[index];
                let pcm = self.packet(index, &mut window)?;
                ensure!(
                    pcm.len() == self.order.len()
                        && pcm.iter().all(|c| c.len() as u64 >= packet.frames),
                    "Vorbis decoder output differs from packet index"
                );
                let start = 44 + packet.start * stride;
                let skip = at.saturating_sub(start) as usize;
                let bytes = packet.frames as usize * self.order.len() * 2;
                let count = (out.len() - done).min(bytes - skip);
                for i in 0..count {
                    let at = skip + i;
                    let frame = at / (self.order.len() * 2);
                    let channel = self.order[(at / 2) % self.order.len()];
                    out[done + i] = pcm[channel][frame].to_le_bytes()[at % 2];
                }
                done += count;
                at += count as u64;
                index += 1;
            }
            Ok(())
        })()
        .map_err(io::Error::other)
    }
}
