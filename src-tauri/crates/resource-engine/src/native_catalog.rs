//! Publisher-authored storylines, release ordering, and mixed-story UI bindings.
use crate::{flat::Flat, model::ReviewGroup};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod gallery;
pub mod presentation;
mod resources;
pub use resources::Request;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub id: String,
    pub kind: i32,
    pub order: i32,
    pub set: Option<String>,
    pub split_icon: Option<String>,
    pub split_subtitle: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub kind: i32,
    pub order: i32,
    pub name: String,
    pub icon: String,
    pub abbr: Option<String>,
    pub background: String,
    pub video: bool,
    pub locations: Vec<Location>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorySet {
    pub id: String,
    pub group: String,
    pub name: String,
    pub kind: i32,
    pub year: i32,
    pub order: i32,
    pub kv: String,
    pub title: String,
    pub deco: Option<String>,
    pub background: Option<String>,
    pub scene: Option<String>,
    pub description: String,
    pub music: Option<String>,
    pub video: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Collaboration {
    pub name: String,
    pub groups: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewEntry {
    pub summary: Option<String>,
    pub image: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub kind: i32,
    pub image: Option<String>,
    pub color: Option<String>,
    pub custom: Option<String>,
    pub stories: BTreeMap<String, ReviewEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub lines: Vec<Line>,
    pub sets: BTreeMap<String, StorySet>,
    pub collaborations: Vec<Collaboration>,
    pub galleries: BTreeMap<String, Vec<gallery::Display>>,
    pub reviews: BTreeMap<String, Review>,
}

impl crate::engine::Engine {
    pub async fn native_catalog(
        &self,
        version: &std::sync::Arc<crate::engine::Version>,
    ) -> Result<std::sync::Arc<Catalog>> {
        version
            .native_catalog
            .get_or_try_init(|| async {
                let key = crate::artifacts::fingerprint(&(
                    version.index.resource_identity(&[
                        version.index.table_route("stage_table")?,
                        version.index.table_route("activity_table")?,
                    ])?,
                    &version.base.metadata.review,
                ))?;
                let path = self.data.join("native-catalog-index.json");
                let saved: Option<Catalog> = crate::cache::read_metadata(&path, &key);
                let tables = if saved.is_none() {
                    Some(tokio::try_join!(
                        Self::table(&version.index, &version.source, "stage_table"),
                        Self::table(&version.index, &version.source, "activity_table"),
                    )?)
                } else {
                    None
                };
                let base = version.base.clone();
                let index = version.index.clone();
                let archives = version.archives.clone();
                crate::runtime::blocking(move || {
                    let mut catalog = if let Some(saved) = saved {
                        saved
                    } else {
                        let (stage, activity) = tables.unwrap();
                        let catalog = parse(&stage, &activity, &base.metadata.review)?;
                        let _ = crate::cache::write_metadata(&path, &key, &catalog);
                        catalog
                    };
                    for review in catalog.reviews.values_mut() {
                        for image in std::iter::once(&mut review.image)
                            .chain(review.stories.values_mut().map(|s| &mut s.image))
                        {
                            let Some(key) = image.as_ref() else {
                                continue;
                            };
                            if index.routes.contains_key(key) {
                                continue;
                            }
                            // Sprite hubs bind their logical sprite names to assets in
                            // activity subdirectories; use that routing identity.
                            let (folder, name) =
                                key.rsplit_once('/').context("Invalid review sprite key")?;
                            let prefix = format!("{folder}/");
                            let matches = index
                                .routes
                                .range(prefix.clone()..)
                                .take_while(|(route, _)| route.starts_with(&prefix))
                                .map(|(route, _)| route)
                                .filter(|route| route.rsplit('/').next() == Some(name))
                                .collect::<Vec<_>>();
                            ensure!(matches.len() <= 1, "Review sprite name is ambiguous: {key}");
                            let recovered = archives
                                .as_ref()
                                .map(|a| {
                                    a.cached(&crate::archives::Lookup::Suffix {
                                        prefix: "arts/ui/storyreview/".into(),
                                        suffix: format!("/{name}"),
                                    })
                                })
                                .transpose()?
                                .flatten()
                                .is_some();
                            *image = matches
                                .first()
                                .map(|key| (*key).clone())
                                .or_else(|| recovered.then(|| key.clone()));
                        }
                    }
                    Ok::<_, anyhow::Error>(std::sync::Arc::new(catalog))
                })
                .await?
            })
            .await
            .cloned()
    }
}

fn optional_table(f: &Flat<'_>, table: usize, slot: usize) -> Result<Option<usize>> {
    f.field(table, slot)?.map(|at| f.pointer(at)).transpose()
}

fn art(folder: &str, name: &str) -> String {
    format!("arts/ui/mixstory/{folder}/{}", name.to_lowercase())
}

pub fn parse(stage: &[u8], activity: &[u8], review: &[ReviewGroup]) -> Result<Catalog> {
    let f = Flat::new(stage)?;
    let root = f.root()?;
    let af = Flat::new(activity)?;
    let mut activity_zones = BTreeMap::new();
    for row in af.vector(af.root()?, 8)? {
        activity_zones.insert(af.string(row, 4)?, af.string(row, 6)?);
    }
    let mut stage_activities = BTreeMap::new();
    for (id, row) in f.pairs(root, 4)? {
        if let Some(activity) = activity_zones.get(&f.string(row, 18)?) {
            stage_activities.insert(id, activity.clone());
        }
    }
    let groups: BTreeMap<_, _> = review.iter().map(|g| (g.id.as_str(), g)).collect();
    let mut activity_groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for group in review {
        for stage in group.stories.iter().flat_map(|s| &s.required_stages) {
            if let Some(activity) = stage_activities.get(stage) {
                activity_groups
                    .entry(activity.clone())
                    .or_default()
                    .insert(group.id.clone());
            }
        }
    }
    let mut sets = BTreeMap::new();
    for (id, row) in f.pairs(root, 46)? {
        let kind = f.scalar(row, 6)?;
        ensure!(
            (0..=2).contains(&kind),
            "Unsupported official story set type"
        );
        let mainline = optional_table(&f, row, 28)?;
        let detail = optional_table(&f, row, 28 + usize::try_from(kind)? * 2)?;
        let activity_id = f.string(row, 26)?;
        let zone = mainline
            .map(|t| f.string(t, 4))
            .transpose()?
            .unwrap_or_default();
        let group_id = if groups.contains_key(zone.as_str()) {
            zone
        } else if groups.contains_key(activity_id.as_str()) {
            activity_id
        } else {
            let bound = activity_groups
                .get(&activity_id)
                .context("Story set has no review group")?;
            ensure!(
                bound.len() == 1,
                "Story set resolves to several review groups"
            );
            bound.first().unwrap().clone()
        };
        let group = groups[group_id.as_str()];
        let (description, background) = if let Some(t) = detail {
            let (text_slot, image_slot) = if kind == 0 { (10, 12) } else { (4, 6) };
            let background = f.optional_string(t, image_slot)?.filter(|s| !s.is_empty());
            (
                f.string(t, text_slot)?,
                background.map(|s| art("retrobkgs", &s)),
            )
        } else {
            (String::new(), None)
        };
        let deco = mainline
            .map(|t| f.optional_string(t, 8))
            .transpose()?
            .flatten()
            .map(|s| art("decos", &s));
        sets.insert(
            id.clone(),
            StorySet {
                id,
                group: group_id,
                name: group.name.clone().unwrap_or_default(),
                kind,
                year: f.scalar(row, 8)?,
                order: f.scalar(row, 10)?,
                kv: art("kvs", &f.string(row, 12)?),
                title: art("titles", &f.string(row, 14)?),
                deco,
                background,
                scene: f
                    .optional_string(row, 18)?
                    .filter(|s| !s.is_empty())
                    .map(|s| art("backgrounds", &s)),
                description,
                music: f.optional_string(row, 20)?,
                video: f.boolean(row, 16)?,
            },
        );
    }
    let mut lines = Vec::new();
    for (id, row) in f.pairs(root, 44)? {
        let mut locations = Vec::new();
        for (id, t) in f.pairs(row, 22)? {
            let split = optional_table(&f, t, 18)?;
            let set = f.optional_string(t, 16)?;
            ensure!(
                set.as_ref().is_none_or(|id| sets.contains_key(id)),
                "Storyline references an absent set"
            );
            locations.push(Location {
                id,
                kind: f.scalar(t, 6)?,
                order: f.scalar(t, 8)?,
                set,
                split_icon: split.map(|v| f.string(v, 4)).transpose()?,
                split_subtitle: split.map(|v| f.string(v, 6)).transpose()?,
            });
        }
        locations.sort_by_key(|l| l.order);
        lines.push(Line {
            id,
            kind: f.scalar(row, 6)?,
            order: f.scalar(row, 8)?,
            name: f.string(row, 10)?,
            abbr: f.optional_string(row, 12)?.map(|v| art("abbrs", &v)),
            icon: art("logos", &f.string(row, 14)?),
            background: art("backgrounds", &f.string(row, 16)?),
            video: f.boolean(row, 18)?,
            locations,
        });
    }
    lines.sort_by_key(|l| l.order);
    // The publisher's SPECIAL activity type is also used by ordinary events.
    // These verified collaboration labels are editorial metadata, not a fallback
    // classification for every chapter absent from the official storylines.
    let collaborations = [
        ("彩虹六号：围攻", &["act17d0", "act32side"][..]),
        ("怪物猎人", &["act24side", "act50side"][..]),
        ("罗小黑战记", &["act13mini"][..]),
        ("迷宫饭", &["act36side"][..]),
        ("BanG Dream! Ave Mujica", &["act45side"][..]),
        ("女神异闻录３ Reload", &["act54side"][..]),
    ]
    .into_iter()
    .filter_map(|(name, ids)| {
        let ids = ids
            .iter()
            .filter(|id| groups.contains_key(**id))
            .map(|id| (*id).to_owned())
            .collect::<Vec<_>>();
        (!ids.is_empty()).then(|| Collaboration {
            name: name.into(),
            groups: ids,
        })
    })
    .collect();
    let galleries = gallery::parse(&f, root)?;
    let reviews = review
        .iter()
        .filter(|group| matches!(group.entry_type, 1..=3))
        .map(|group| {
            let mini = group.entry_type == 2;
            let image = if mini {
                &group.story_pic_id
            } else {
                &group.story_entry_pic_id
            };
            let image = image.as_deref().filter(|s| !s.is_empty()).map(|s| {
                format!(
                    "arts/ui/storyreview/hubs/{}/{s}",
                    if mini { "minidetail" } else { "activity" }
                )
                .to_lowercase()
            });
            let custom = (mini && matches!(group.custom_type, 1 | 3)).then(|| {
                format!(
                    "arts/ui/storyreview/prefabs/mini/[uc]{}/custom_item_info",
                    group.id
                )
            });
            let stories = group
                .stories
                .iter()
                .filter_map(|story| {
                    let id = story.story_txt.as_ref().filter(|s| !s.is_empty())?;
                    Some((
                        id.clone(),
                        ReviewEntry {
                            summary: story
                                .story_info
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .map(|s| s.strip_prefix("info/").unwrap_or(s).to_owned()),
                            image: if mini {
                                story
                                    .story_pic
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .map(|s| {
                                        format!("arts/ui/storyreview/hubs/minichar/{s}")
                                            .to_lowercase()
                                    })
                            } else {
                                None
                            },
                        },
                    ))
                })
                .collect();
            (
                group.id.clone(),
                Review {
                    kind: group.entry_type,
                    image,
                    color: group.story_main_color.clone(),
                    custom,
                    stories,
                },
            )
        })
        .collect();
    Ok(Catalog {
        lines,
        sets,
        collaborations,
        galleries,
        reviews,
    })
}
