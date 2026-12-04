//! Character postings preserve substring search without a language-specific tokenizer.
//! Text blocks stay on disk; only the term directory and delta-coded postings stay hot.
use super::{Document, Scope};
use crate::error::checkpoint;
use anyhow::{ensure, Context, Result};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

const MAGIC: &[u8; 8] = b"ARKSIDX1";
const TITLE: u32 = 1 << 30;
const SPEAKER: u32 = 2 << 30;
const VALUE: u32 = TITLE - 1;
const HEADER: u64 = 32;
const BLOCK_LINES: usize = 32;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    pub id: String,
    pub identity: String,
    pub title: String,
    pub script: String,
    pub error: Option<String>,
    pub first: u32,
    pub count: u32,
    blocks: Vec<Block>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Block {
    offset: u64,
    size: u32,
}
#[derive(Serialize, Deserialize)]
struct Speaker {
    name: String,
    rows: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Metadata {
    revision: String,
    entries: Vec<Entry>,
    speakers: Vec<Speaker>,
}
#[derive(Clone, Copy)]
struct Term {
    key: u64,
    start: u32,
    len: u32,
    count: u32,
}
pub(super) struct Index {
    meta: Metadata,
    terms: Vec<Term>,
    postings: u64,
    path: PathBuf,
    file: Mutex<Option<File>>,
    documents: u64,
    live: Option<HashMap<u64, LivePosting>>,
    // One query only: pagination/range changes don't repeat matching or retain old queries.
    last: Mutex<Option<MatchCache>>,
}
struct MatchCache {
    words: Vec<String>,
    scope: Scope,
    hits: Arc<Vec<Hits>>,
}
// Close read handles after a query. On Web this also lets persistent Blob storage
// retire the newly written MEMFS buffer instead of retaining the whole index.
struct Reading<'a>(&'a Index);
impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.file.lock().unwrap().take();
    }
}
#[derive(Default)]
pub(super) struct Hits {
    pub title: bool,
    pub lines: Vec<u32>,
}

// Unicode scalar values need 21 bits. A leading 1 distinguishes pairs from singles.
fn grams(value: &str) -> Vec<u64> {
    let mut result = Vec::new();
    let mut previous = None;
    for ch in value.chars() {
        let ch = ch as u64;
        result.push(ch);
        if let Some(before) = previous {
            result.push((1u64 << 42) | (before << 21) | ch);
        }
        previous = Some(ch);
    }
    result.sort_unstable();
    result.dedup();
    result
}
fn query_grams(word: &str) -> Vec<u64> {
    let mut values = grams(word);
    if word.chars().count() > 1 {
        values.retain(|key| *key >= 1 << 42);
    }
    values
}
#[derive(Default, Clone)]
struct Posting {
    bytes: Vec<u8>,
    last: u32,
    count: u32,
}
#[derive(Default)]
struct LivePosting {
    body: Posting,
    title: Posting,
    speaker: Posting,
}
impl LivePosting {
    fn push(&mut self, id: u32) {
        if id >= SPEAKER {
            self.speaker.push(id);
        } else if id >= TITLE {
            self.title.push(id);
        } else {
            self.body.push(id);
        }
    }
    fn count(&self) -> u32 {
        self.body.count + self.title.count + self.speaker.count
    }
    fn merged(&self) -> Posting {
        let mut posting = self.body.clone();
        for id in decode(&self.title.bytes).chain(decode(&self.speaker.bytes)) {
            posting.push(id);
        }
        posting
    }
}
impl Posting {
    fn push(&mut self, id: u32) {
        let mut delta = id - self.last;
        while delta >= 128 {
            self.bytes.push((delta as u8 & 127) | 128);
            delta >>= 7;
        }
        self.bytes.push(delta as u8);
        self.last = id;
        self.count += 1;
    }
}
fn decode(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let mut bytes = bytes.iter();
    let mut previous = 0u32;
    std::iter::from_fn(move || {
        let mut delta = 0;
        for shift in (0..35).step_by(7) {
            let byte = *bytes.next()?;
            delta |= ((byte & 127) as u32) << shift;
            if byte < 128 {
                previous = previous.checked_add(delta)?;
                return Some(previous);
            }
        }
        None
    })
}
fn intersect(left: &mut Vec<u32>, right: impl Iterator<Item = u32>) {
    let mut at = 0;
    let mut kept = 0;
    for id in right {
        while at < left.len() && left[at] < id {
            at += 1;
        }
        if at == left.len() {
            break;
        }
        if left[at] == id {
            left[kept] = id;
            kept += 1;
            at += 1;
        }
    }
    left.truncate(kept);
}

impl Index {
    pub fn empty() -> Self {
        Self {
            meta: Metadata {
                revision: String::new(),
                entries: Vec::new(),
                speakers: Vec::new(),
            },
            terms: Vec::new(),
            postings: 0,
            documents: 0,
            path: PathBuf::new(),
            file: Mutex::new(None),
            last: Mutex::new(None),
            live: None,
        }
    }
    pub fn open(path: &Path) -> Result<Self> {
        let raw = File::open(path)?;
        let size = raw.metadata()?.len();
        let mut file = BufReader::new(raw);
        let mut magic = [0; 8];
        file.read_exact(&mut magic)?;
        ensure!(&magic == MAGIC, "搜索索引格式不匹配");
        let metadata_size = file.read_u64::<LittleEndian>()?;
        let terms_size = file.read_u64::<LittleEndian>()?;
        let postings_size = file.read_u64::<LittleEndian>()?;
        let documents = HEADER
            .checked_add(metadata_size)
            .and_then(|v| v.checked_add(terms_size))
            .and_then(|v| v.checked_add(postings_size))
            .context("搜索索引长度错误")?;
        ensure!(
            documents <= size && metadata_size <= 64 * 1024 * 1024 && terms_size % 20 == 0,
            "搜索索引不完整"
        );
        let mut raw = vec![0; metadata_size as usize];
        file.read_exact(&mut raw)?;
        let meta: Metadata = serde_json::from_slice(&unpack(&raw)?)?;
        let mut terms = Vec::with_capacity((terms_size / 20) as usize);
        for _ in 0..terms_size / 20 {
            let term = Term {
                key: file.read_u64::<LittleEndian>()?,
                start: file.read_u32::<LittleEndian>()?,
                len: file.read_u32::<LittleEndian>()?,
                count: file.read_u32::<LittleEndian>()?,
            };
            ensure!(
                term.start as u64 + term.len as u64 <= postings_size
                    && terms.last().is_none_or(|t: &Term| t.key < term.key),
                "搜索词条索引损坏"
            );
            terms.push(term);
        }
        let postings = HEADER + metadata_size + terms_size;
        let mut first = 0;
        for entry in &meta.entries {
            ensure!(
                entry.first == first
                    && entry.blocks.len() == (entry.count as usize).div_ceil(BLOCK_LINES)
                    && entry.blocks.iter().all(|block| block
                        .offset
                        .checked_add(block.size as u64)
                        .is_some_and(|end| end <= size - documents)),
                "剧情索引损坏"
            );
            first = first.checked_add(entry.count).context("剧情索引过大")?;
        }
        ensure!(
            first < TITLE
                && meta.entries.len() < TITLE as usize
                && meta.speakers.len() < TITLE as usize,
            "剧情索引过大"
        );
        Ok(Self {
            meta,
            terms,
            postings,
            path: path.to_owned(),
            file: Mutex::new(None),
            documents,
            live: None,
            last: Mutex::new(None),
        })
    }
    pub fn revision(&self) -> &str {
        &self.meta.revision
    }
    pub fn entries(&self) -> &[Entry] {
        &self.meta.entries
    }
    pub fn block(&self, number: usize) -> Result<Vec<u8>> {
        pack(&self.document(number)?)
    }
    fn read(&self, offset: u64, size: usize) -> Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        let mut file = self.file.lock().unwrap();
        if file.is_none() {
            *file = Some(File::open(&self.path)?);
        }
        let file = file.as_mut().unwrap();
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn line_block(&self, number: usize, part: usize) -> Result<Vec<super::Line>> {
        let block = self.meta.entries[number]
            .blocks
            .get(part)
            .context("搜索文本块缺失")?;
        let bytes = self.read(self.documents + block.offset, block.size as usize)?;
        Ok(serde_json::from_slice(&unpack(&bytes)?)?)
    }
    pub fn document(&self, number: usize) -> Result<Document> {
        let _reading = Reading(self);
        let entry = &self.meta.entries[number];
        let mut lines = Vec::with_capacity(entry.count as usize);
        for part in 0..entry.blocks.len() {
            lines.extend(self.line_block(number, part)?);
        }
        Ok(Document {
            script: entry.script.clone(),
            error: entry.error.clone(),
            lines,
        })
    }
    pub fn lines(&self, number: usize, rows: &[u32]) -> Result<Vec<super::Line>> {
        let _reading = Reading(self);
        let mut loaded = None;
        let mut lines = Vec::with_capacity(rows.len());
        for &row in rows {
            let part = row as usize / BLOCK_LINES;
            if loaded.as_ref().is_none_or(|(id, _)| *id != part) {
                loaded = Some((part, self.line_block(number, part)?));
            }
            lines.push(
                loaded
                    .as_ref()
                    .unwrap()
                    .1
                    .get(row as usize % BLOCK_LINES)
                    .context("搜索行号错误")?
                    .clone(),
            );
        }
        Ok(lines)
    }
    fn term(&self, key: u64) -> Option<Term> {
        if let Some(live) = &self.live {
            return live.get(&key).map(|p| Term {
                key,
                start: 0,
                len: 0,
                count: p.count(),
            });
        }
        self.terms
            .binary_search_by_key(&key, |t| t.key)
            .ok()
            .map(|i| self.terms[i])
    }
    fn ids(&self, term: &Term) -> Result<Vec<u8>> {
        if let Some(live) = &self.live {
            return Ok(live[&term.key].merged().bytes);
        }
        self.read(self.postings + term.start as u64, term.len as usize)
    }
    fn candidates(&self, word: &str, scope: Scope, cancel: &CancellationToken) -> Result<Vec<u32>> {
        let Some(mut terms) = query_grams(word)
            .into_iter()
            .map(|key| self.term(key))
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(Vec::new());
        };
        terms.sort_unstable_by_key(|t| t.count);
        let Some(first) = terms.first() else {
            return Ok(Vec::new());
        };
        let bytes = self.ids(first)?;
        let mut ids: Vec<_> = decode(&bytes)
            .filter(|id| match scope {
                Scope::All => true,
                Scope::Text => *id < TITLE,
                Scope::Speaker => *id >= SPEAKER,
            })
            .collect();
        for term in terms.iter().skip(1) {
            checkpoint(cancel)?;
            if ids.is_empty() {
                break;
            }
            intersect(&mut ids, decode(&self.ids(term)?));
        }
        Ok(ids)
    }
    pub fn lookup(
        &self,
        mut words: Vec<String>,
        scope: Scope,
        cancel: &CancellationToken,
    ) -> Result<Arc<Vec<Hits>>> {
        let _reading = Reading(self);
        checkpoint(cancel)?;
        words.sort_unstable();
        words.dedup();
        if let Some(saved) = self.last.lock().unwrap().as_ref() {
            if saved.words == words && saved.scope == scope {
                return Ok(saved.hits.clone());
            }
        }
        // Start with the rarest term, limiting all subsequent intersections.
        let mut ordered = words.clone();
        ordered.sort_by_key(|word| {
            query_grams(word)
                .iter()
                .map(|g| self.term(*g).map_or(0, |t| t.count))
                .min()
                .unwrap_or(0)
        });
        let mut matched: Option<Vec<u32>> = None;
        for word in &ordered {
            checkpoint(cancel)?;
            let ids = self.candidates(word, scope, cancel)?;
            let exact = word.chars().count() <= 2;
            let mut expanded = Vec::new();
            // At most 32 decompressed lines, even for a very common phrase.
            let mut loaded = None;
            for (n, id) in ids.into_iter().enumerate() {
                if n % 256 == 0 {
                    checkpoint(cancel)?;
                }
                if id >= SPEAKER {
                    let speaker = self
                        .meta
                        .speakers
                        .get((id & VALUE) as usize)
                        .context("发言人索引损坏")?;
                    if exact || speaker.name.contains(word) {
                        expanded.extend(decode(&speaker.rows));
                    }
                } else if id >= TITLE {
                    let entry = self
                        .meta
                        .entries
                        .get((id & VALUE) as usize)
                        .context("标题索引损坏")?;
                    if exact || entry.title.contains(word) {
                        expanded.push(id);
                    }
                } else {
                    if matched
                        .as_ref()
                        .is_some_and(|m| m.binary_search(&id).is_err())
                    {
                        continue;
                    }
                    if exact {
                        expanded.push(id);
                        continue;
                    }
                    let number = self
                        .meta
                        .entries
                        .partition_point(|e| e.first <= id)
                        .saturating_sub(1);
                    let row = (id - self.meta.entries[number].first) as usize;
                    let part = row / BLOCK_LINES;
                    if loaded
                        .as_ref()
                        .is_none_or(|(i, p, _)| *i != number || *p != part)
                    {
                        loaded = Some((number, part, self.line_block(number, part)?));
                    }
                    let line = loaded
                        .as_ref()
                        .unwrap()
                        .2
                        .get(row % BLOCK_LINES)
                        .context("正文索引损坏")?;
                    if line.text.to_lowercase().contains(word) {
                        expanded.push(id);
                    }
                }
            }
            expanded.sort_unstable();
            expanded.dedup();
            if let Some(matched) = &mut matched {
                intersect(matched, expanded.into_iter());
            } else {
                matched = Some(expanded);
            }
            if matched.as_ref().is_some_and(Vec::is_empty) {
                break;
            }
        }
        let mut hits: Vec<Hits> = self.meta.entries.iter().map(|_| Hits::default()).collect();
        for id in matched.unwrap_or_default() {
            if id >= TITLE {
                hits[(id & VALUE) as usize].title = true;
            } else {
                let number = self
                    .meta
                    .entries
                    .partition_point(|e| e.first <= id)
                    .saturating_sub(1);
                hits[number]
                    .lines
                    .push(id - self.meta.entries[number].first);
            }
        }
        checkpoint(cancel)?;
        let hits = Arc::new(hits);
        *self.last.lock().unwrap() = Some(MatchCache {
            words,
            scope,
            hits: hits.clone(),
        });
        Ok(hits)
    }
}

pub(super) fn pack(document: &Document) -> Result<Vec<u8>> {
    Ok(lz4_flex::compress_prepend_size(&serde_json::to_vec(
        document,
    )?))
}
fn unpack(bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        bytes.len() >= 4 && u32::from_le_bytes(bytes[..4].try_into()?) <= 64 * 1024 * 1024,
        "搜索文本块过大"
    );
    Ok(lz4_flex::decompress_size_prepended(bytes)?)
}
pub(super) struct Builder {
    index: Index,
    speakers: BTreeMap<String, (usize, u32)>,
    blocks: tempfile::NamedTempFile,
    rows: u32,
}
impl Builder {
    pub fn new(path: &Path, revision: String) -> Result<Self> {
        let blocks = tempfile::NamedTempFile::new_in(path.parent().context("索引目录缺失")?)?;
        let mut index = Index::empty();
        index.meta.revision = revision;
        index.path = blocks.path().to_owned();
        index.live = Some(HashMap::new());
        Ok(Self {
            index,
            speakers: BTreeMap::new(),
            blocks,
            rows: 0,
        })
    }
    pub fn index(&self) -> &Index {
        &self.index
    }
    fn insert(&mut self, text: &str, id: u32) {
        for key in grams(text) {
            self.index
                .live
                .as_mut()
                .unwrap()
                .entry(key)
                .or_default()
                .push(id);
        }
    }
    pub fn add(&mut self, id: String, identity: String, title: String, block: &[u8]) -> Result<()> {
        self.add_document(
            id,
            identity,
            title,
            serde_json::from_slice(&unpack(block)?)?,
        )
    }
    pub fn add_document(
        &mut self,
        id: String,
        identity: String,
        title: String,
        document: Document,
    ) -> Result<()> {
        let count = if document.error.is_some() {
            0
        } else {
            u32::try_from(document.lines.len())?
        };
        ensure!(
            self.rows.checked_add(count).is_some_and(|n| n < TITLE),
            "搜索索引过大"
        );
        ensure!(
            self.index.meta.entries.len() < TITLE as usize,
            "搜索索引过大"
        );
        let mut blocks = Vec::new();
        for chunk in document.lines[..count as usize].chunks(BLOCK_LINES) {
            let bytes = lz4_flex::compress_prepend_size(&serde_json::to_vec(chunk)?);
            let offset = self.blocks.as_file_mut().stream_position()?;
            self.blocks.write_all(&bytes)?;
            blocks.push(Block {
                offset,
                size: u32::try_from(bytes.len())?,
            });
        }
        for (n, line) in document.lines.iter().take(count as usize).enumerate() {
            let row = self.rows + n as u32;
            self.insert(&line.text.to_lowercase(), row);
            if !line.speaker.is_empty() {
                let name = line.speaker.to_lowercase();
                if !self.speakers.contains_key(&name) {
                    let number = self.index.meta.speakers.len();
                    ensure!(number < TITLE as usize, "发言人索引过大");
                    self.insert(&name, SPEAKER | number as u32);
                    self.index.meta.speakers.push(Speaker {
                        name: name.clone(),
                        rows: Vec::new(),
                    });
                    self.speakers.insert(name.clone(), (number, 0));
                }
                let (number, last) = self.speakers.get_mut(&name).unwrap();
                let mut posting = Posting {
                    bytes: Vec::new(),
                    last: *last,
                    count: 0,
                };
                posting.push(row);
                self.index.meta.speakers[*number]
                    .rows
                    .extend_from_slice(&posting.bytes);
                *last = row;
            }
        }
        self.insert(
            &title.to_lowercase(),
            TITLE | self.index.meta.entries.len() as u32,
        );
        self.index.meta.entries.push(Entry {
            id,
            identity,
            title: title.to_lowercase(),
            script: document.script,
            error: document.error,
            first: self.rows,
            count,
            blocks,
        });
        self.rows += count;
        *self.index.last.lock().unwrap() = None;
        Ok(())
    }
    pub fn finish(&mut self, path: &Path) -> Result<Index> {
        let metadata = lz4_flex::compress_prepend_size(&serde_json::to_vec(&self.index.meta)?);
        let mut terms: Vec<_> = self
            .index
            .live
            .as_ref()
            .unwrap()
            .iter()
            .map(|(key, p)| (*key, p.merged()))
            .collect();
        terms.sort_unstable_by_key(|t| t.0);
        let postings_size: usize = terms.iter().map(|(_, p)| p.bytes.len()).sum();
        ensure!(postings_size <= u32::MAX as usize, "搜索索引过大");
        let mut output = BufWriter::with_capacity(
            64 * 1024,
            tempfile::NamedTempFile::new_in(path.parent().unwrap())?,
        );
        output.write_all(MAGIC)?;
        output.write_u64::<LittleEndian>(metadata.len() as u64)?;
        output.write_u64::<LittleEndian>(terms.len() as u64 * 20)?;
        output.write_u64::<LittleEndian>(postings_size as u64)?;
        output.write_all(&metadata)?;
        let mut start = 0;
        for (key, posting) in &terms {
            output.write_u64::<LittleEndian>(*key)?;
            output.write_u32::<LittleEndian>(start)?;
            output.write_u32::<LittleEndian>(posting.bytes.len() as u32)?;
            output.write_u32::<LittleEndian>(posting.count)?;
            start += posting.bytes.len() as u32;
        }
        for (_, posting) in terms {
            output.write_all(&posting.bytes)?;
        }
        self.blocks.as_file_mut().rewind()?;
        std::io::copy(self.blocks.as_file_mut(), &mut output)?;
        let output = output.into_inner().map_err(|e| e.into_error())?;
        output.as_file().sync_all()?;
        output.persist(path).map_err(|e| e.error)?;
        self.blocks.as_file_mut().seek(SeekFrom::End(0))?;
        Index::open(path)
    }
}
