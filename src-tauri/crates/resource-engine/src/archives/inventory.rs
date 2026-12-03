use super::{read, write, Archive};
use crate::{
    catalog::Metadata,
    model::{ReviewGroup, ReviewStory, StoryEntry},
    progress::{Phase, Progress},
    tables,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp {
    time: String,
    id: u64,
}
#[derive(Serialize, Deserialize)]
struct Group {
    stamp: Stamp,
    group: ReviewGroup,
    rows: BTreeMap<String, Stamp>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    stamp: Stamp,
    entry: StoryEntry,
}
#[derive(Serialize, Deserialize)]
pub struct Inventory {
    schema: u8,
    visited: BTreeSet<u64>,
    groups: BTreeMap<String, Group>,
    entries: BTreeMap<String, Entry>,
    entry_variants: BTreeMap<String, Entry>,
}
impl Default for Inventory {
    fn default() -> Self {
        Self {
            schema: 1,
            visited: BTreeSet::new(),
            groups: BTreeMap::new(),
            entries: BTreeMap::new(),
            entry_variants: BTreeMap::new(),
        }
    }
}
fn same_review_slot(a: &ReviewStory, b: &ReviewStory) -> bool {
    let text = |s: &Option<String>| s.as_deref().unwrap_or("").trim().to_owned();
    !text(&a.story_name).is_empty()
        && text(&a.story_name) == text(&b.story_name)
        && text(&a.story_code) == text(&b.story_code)
        && text(&a.avg_tag) == text(&b.avg_tag)
        && a.story_sort == b.story_sort
        && a.story_dependence == b.story_dependence
        && a.required_stages == b.required_stages
        && a.unlock_type == b.unlock_type
}
fn row_key(row: &ReviewStory) -> Option<String> {
    row.story_id
        .as_ref()
        .or(row.story_txt.as_ref())
        .filter(|s| !s.is_empty())
        .cloned()
}
fn insert_row(rows: &mut Vec<ReviewStory>, row: &ReviewStory, original: &[ReviewStory]) {
    let key = row_key(row);
    let at = original
        .iter()
        .position(|r| row_key(r) == key)
        .unwrap_or(original.len());
    let following = original
        .iter()
        .skip(at + 1)
        .filter_map(row_key)
        .find_map(|key| rows.iter().position(|r| row_key(r).as_ref() == Some(&key)));
    if let Some(at) = following {
        rows.insert(at, row.clone());
    } else {
        rows.push(row.clone());
    }
}
impl Inventory {
    fn review(&mut self, stamp: &Stamp, groups: Vec<ReviewGroup>) {
        for group in groups {
            if let Some(saved) = self.groups.get_mut(&group.id) {
                if stamp > &saved.stamp {
                    let mut replacement = group.clone();
                    for row in &saved.group.stories {
                        if !replacement
                            .stories
                            .iter()
                            .any(|r| row_key(r) == row_key(row))
                        {
                            insert_row(&mut replacement.stories, row, &saved.group.stories);
                        }
                    }
                    saved.group = replacement;
                    saved.stamp = stamp.clone();
                }
                for row in &group.stories {
                    let Some(key) = row_key(row) else { continue };
                    if saved.rows.get(&key).is_some_and(|s| s >= stamp) {
                        continue;
                    }
                    if let Some(existing) = saved
                        .group
                        .stories
                        .iter_mut()
                        .find(|r| row_key(r).as_ref() == Some(&key))
                    {
                        *existing = row.clone();
                    } else {
                        insert_row(&mut saved.group.stories, row, &group.stories);
                    }
                    saved.rows.insert(key, stamp.clone());
                }
            } else {
                let rows = group
                    .stories
                    .iter()
                    .filter_map(row_key)
                    .map(|key| (key, stamp.clone()))
                    .collect();
                self.groups.insert(
                    group.id.clone(),
                    Group {
                        stamp: stamp.clone(),
                        group,
                        rows,
                    },
                );
            }
        }
    }
    pub fn counts(&self) -> serde_json::Value {
        serde_json::json!({"versions":self.visited.len(),"groups":self.groups.len(),"reviewRows":self.groups.values().map(|g|g.group.stories.len()).sum::<usize>(),"entryRows":self.entries.len()})
    }
    pub fn merge(&self, metadata: &mut Metadata) -> serde_json::Value {
        let mut ids = metadata
            .review
            .iter()
            .flat_map(|g| g.stories.iter().filter_map(row_key))
            .collect::<BTreeSet<_>>();
        let mut scripts = metadata
            .review
            .iter()
            .flat_map(|g| g.stories.iter().filter_map(|r| r.story_txt.clone()))
            .collect::<BTreeSet<_>>();
        let mut added = Vec::new();
        let mut unmapped = Vec::new();
        let mut corrected = Vec::new();
        for saved in self.groups.values() {
            for row in &saved.group.stories {
                let (Some(key), Some(script)) = (
                    row_key(row),
                    row.story_txt.as_ref().filter(|s| !s.is_empty()),
                ) else {
                    continue;
                };
                if ids.contains(&key) || scripts.contains(script) {
                    continue;
                }
                if !self.entries.contains_key(script) {
                    if let Some(successor) = metadata
                        .review
                        .iter()
                        .find(|g| g.id == saved.group.id)
                        .and_then(|g| {
                            g.stories.iter().find(|r| {
                                same_review_slot(row, r)
                                    && r.story_txt
                                        .as_ref()
                                        .is_some_and(|id| self.entries.contains_key(id))
                            })
                        })
                    {
                        corrected
                            .push(serde_json::json!({"old":script,"current":successor.story_txt}));
                        continue;
                    }
                }
                if saved.group.entry_type == 0 && !metadata.operators.contains_key(script) {
                    unmapped.push(script.clone());
                    continue;
                }
                let position = metadata
                    .review
                    .iter()
                    .position(|g| g.id == saved.group.id)
                    .unwrap_or_else(|| {
                        let mut group = saved.group.clone();
                        group.stories.clear();
                        metadata.review.push(group);
                        metadata.review.len() - 1
                    });
                insert_row(
                    &mut metadata.review[position].stories,
                    row,
                    &saved.group.stories,
                );
                ids.insert(key);
                scripts.insert(script.clone());
                added.push(script.clone());
            }
        }
        let mut entries = metadata
            .entries
            .iter()
            .filter(|e| crate::scope::classify(e).is_some())
            .map(|e| e.id.clone())
            .collect::<BTreeSet<_>>();
        let mut extra = Vec::new();
        let mut candidates: BTreeMap<&str, &Entry> = BTreeMap::new();
        for saved in self
            .entry_variants
            .values()
            .chain(self.entries.values())
            .filter(|r| crate::scope::classify(&r.entry).is_some())
        {
            if candidates
                .get(saved.entry.id.as_str())
                .is_none_or(|old| old.stamp < saved.stamp)
            {
                candidates.insert(&saved.entry.id, saved);
            }
        }
        for saved in candidates.values() {
            if crate::scope::classify(&saved.entry).is_some()
                && entries.insert(saved.entry.id.clone())
            {
                extra.push(saved.entry.id.clone());
                metadata.entries.push(saved.entry.clone());
            }
        }
        serde_json::json!({"reviewAdditions":added,"entryAdditions":extra,"unmappedOperatorRows":unmapped,"correctedReferences":corrected})
    }
}
impl Archive {
    pub async fn inventory(&self, job: &Arc<Progress>) -> Result<Inventory> {
        let path = self.data.join("archives/catalogue.json");
        let mut inventory = read::<Inventory>(&path)
            .filter(|r| r.schema == 1)
            .or_else(|| {
                super::seed::<Inventory>(include_bytes!(
                    "../../assets/historical-catalogue.json.gz"
                ))
            })
            .unwrap_or_default();
        if !self.online {
            return Ok(inventory);
        }
        let versions = self.versions(&job.cancel).await?;
        if versions.iter().all(|v| inventory.visited.contains(&v.id)) {
            return Ok(inventory);
        }
        let (review_files, entry_files) = tokio::try_join!(
            self.table_files("story_review_table", &job.cancel),
            self.table_files("story_table", &job.cancel)
        )?;
        for (n, version) in versions.iter().enumerate() {
            crate::error::checkpoint(&job.cancel)?;
            if inventory.visited.contains(&version.id) {
                continue;
            }
            job.phase(
                Phase::History,
                "核对历史剧情入口…",
                n,
                versions.len(),
                &version.res_version,
            );
            let (reviews, entries) = tokio::try_join!(
                self.metadata(
                    version,
                    "story_review_table",
                    &review_files,
                    &job.cancel,
                    tables::review
                ),
                self.metadata(
                    version,
                    "story_table",
                    &entry_files,
                    &job.cancel,
                    tables::story_entries
                )
            )?;
            let stamp = Stamp {
                time: version
                    .res_version
                    .get(..17)
                    .unwrap_or(&version.res_version)
                    .into(),
                id: version.id,
            };
            if let Some(reviews) = reviews {
                inventory.review(&stamp, reviews);
            }
            for entry in entries.into_iter().flatten() {
                let definition = crate::artifacts::fingerprint(&entry)?;
                if inventory
                    .entry_variants
                    .get(&definition)
                    .is_none_or(|e| e.stamp < stamp)
                {
                    inventory.entry_variants.insert(
                        definition,
                        Entry {
                            stamp: stamp.clone(),
                            entry: entry.clone(),
                        },
                    );
                }
                if inventory
                    .entries
                    .get(&entry.id)
                    .is_none_or(|e| e.stamp < stamp)
                {
                    inventory.entries.insert(
                        entry.id.clone(),
                        Entry {
                            stamp: stamp.clone(),
                            entry,
                        },
                    );
                }
            }
            inventory.visited.insert(version.id);
            write(&path, &inventory)?;
        }
        Ok(inventory)
    }
}
