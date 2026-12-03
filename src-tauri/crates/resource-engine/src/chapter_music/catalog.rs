use super::{Audio, Automatic, ClockEntry, CountEntry, ProgressEntry, Track, Variant};
use crate::{
    archives::Lookup, catalog::Category, engine::Version, flat::Flat, native_catalog, planning,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

struct AudioTable<'a> {
    flat: Flat<'a>,
    aliases: BTreeMap<String, String>,
    banks: BTreeMap<String, usize>,
    musics: BTreeMap<String, (String, String)>,
    version: &'a Version,
}
impl<'a> AudioTable<'a> {
    fn new(raw: &'a [u8], version: &'a Version) -> Result<Self> {
        let f = Flat::new(raw)?;
        let root = f.root()?;
        let aliases = f
            .vector(root, 22)?
            .into_iter()
            .map(|r| Ok((f.string(r, 4)?, f.string(r, 6)?)))
            .collect::<Result<_>>()?;
        let banks = f
            .vector(root, 4)?
            .into_iter()
            .map(|r| Ok((f.string(r, 16)?, r)))
            .collect::<Result<_>>()?;
        let musics = f
            .vector(root, 14)?
            .into_iter()
            .map(|r| Ok((f.string(r, 4)?, (f.string(r, 6)?, f.string(r, 8)?))))
            .collect::<Result<_>>()?;
        Ok(Self {
            flat: f,
            aliases,
            banks,
            musics,
            version,
        })
    }
    fn contains(&self, signal: &str) -> bool {
        self.banks.contains_key(signal) || self.aliases.contains_key(signal)
    }
    fn audio(&self, signal: &str) -> Audio {
        let mut audio = Audio::empty("章节音乐配置不可用");
        if let Err(error) = self.resolve(signal, &mut audio) {
            audio.state = "unavailable".into();
            audio.reason = error.to_string();
        }
        audio
    }
    fn resolve(&self, signal: &str, audio: &mut Audio) -> Result<()> {
        let mut signal = signal.to_owned();
        let mut seen = BTreeSet::new();
        while let Some(next) = self.aliases.get(&signal) {
            ensure!(seen.insert(signal.clone()), "章节音乐存在循环引用");
            signal = next.clone();
        }
        let bank = *self.banks.get(&signal).context("章节音乐的音频配置缺失")?;
        audio.signal = signal;
        audio.intro = self.flat.string(bank, 4)?;
        audio.r#loop = self.flat.string(bank, 6)?;
        audio.volume = self.flat.float(bank, 8)?;
        audio.crossfade = self.flat.float(bank, 10)?;
        audio.delay = self.flat.float(bank, 12)?;
        ensure!(
            (0.0..=1.0).contains(&audio.volume)
                && audio.crossfade.is_finite()
                && audio.crossfade >= 0.0
                && audio.delay.is_finite()
                && audio.delay >= 0.0,
            "章节音乐参数无效"
        );
        if audio.intro.is_empty() && audio.r#loop.is_empty() {
            audio.state = "silent".into();
            audio.reason = "本章目录使用静音配置".into();
            return Ok(());
        }
        audio.state = "current".into();
        audio.reason.clear();
        for raw in [&audio.intro, &audio.r#loop]
            .into_iter()
            .filter(|s| !s.is_empty())
        {
            if planning::routed(&self.version.index, "playmusic", raw, "").is_some() {
                continue;
            }
            if let Some(archives) = &self.version.archives {
                if archives
                    .cached(&Lookup::Asset(raw.to_lowercase()))?
                    .is_some()
                {
                    if audio.state == "current" {
                        audio.state = "historical".into();
                    }
                } else {
                    audio.state = "lookup".into();
                }
            } else {
                audio.state = "unavailable".into();
                audio.reason = "当前来源缺少这首音乐，可开启 PRTS 历史资源补齐后重试".into();
            }
        }
        Ok(())
    }
    fn music(&self, id: &str) -> Variant {
        let (name, audio) = match self.musics.get(id) {
            Some((name, signal)) => (name.trim().to_owned(), self.audio(signal)),
            None => {
                let mut audio = Audio::empty("曲目配置缺失");
                audio.state = "unavailable".into();
                (String::new(), audio)
            }
        };
        Variant {
            id: format!("music:{id}"),
            name,
            audio,
        }
    }
    fn event(&self, signal: &str, name: String) -> Variant {
        Variant {
            id: format!("event:{signal}"),
            name,
            audio: self.audio(signal),
        }
    }
}

fn optional(f: &Flat<'_>, table: usize, slot: usize) -> Result<Option<usize>> {
    f.field(table, slot)?.map(|at| f.pointer(at)).transpose()
}
fn add(track: &mut Track, variant: Variant) -> String {
    if let Some(existing) = track
        .options
        .iter_mut()
        .find(|v| v.audio.same(&variant.audio))
    {
        if existing.id == "default" && existing.name == "默认曲目" && !variant.name.is_empty() {
            existing.name = format!("默认曲目 · {}", variant.name);
        }
        return existing.id.clone();
    }
    let id = variant.id.clone();
    track.options.push(variant);
    id
}
fn music_options(
    tracks: &mut BTreeMap<String, Track>,
    raw: &[u8],
    audio: &AudioTable<'_>,
) -> Result<()> {
    let f = Flat::new(raw)?;
    let data = f.table(f.root()?, 8)?;
    for (archive, row) in f.pairs(data, 4)? {
        let group = archive
            .strip_prefix("rogue_")
            .map(|id| format!("ro{id}"))
            .unwrap_or(archive);
        let Some(track) = tracks.get_mut(&group) else {
            continue;
        };
        let Some(music) = optional(&f, row, 6)? else {
            continue;
        };
        let mut items = f
            .pairs(music, 4)?
            .into_iter()
            .map(|(_, v)| Ok((f.scalar(v, 6)?, f.string(v, 4)?)))
            .collect::<Result<Vec<_>>>()?;
        items.sort();
        for (_, id) in items {
            let mut option = audio.music(&id);
            if option.name.is_empty() {
                option.name = format!("曲目 {}", track.options.len() + 1);
            }
            add(track, option);
        }
    }
    Ok(())
}

// Use publisher trigger/review bindings; a missing mapping stays unsupported.
fn stage_stories(version: &Version, group: &str, stage: &str) -> Option<Vec<String>> {
    if stage.is_empty() {
        return Some(Vec::new());
    }
    let group = version.base.catalog.groups.iter().find(|g| g.id == group)?;
    let allowed = group
        .stories
        .iter()
        .map(|s| s.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut ids = version
        .base
        .metadata
        .entries
        .iter()
        .filter(|e| {
            !e.trigger.use_regex
                && e.trigger
                    .key
                    .as_deref()
                    .is_some_and(|key| key.eq_ignore_ascii_case(stage))
                && allowed.contains(e.id.as_str())
        })
        .map(|e| e.id.clone())
        .collect::<BTreeSet<_>>();
    if ids.is_empty() {
        if let Some(review) = version
            .base
            .metadata
            .review
            .iter()
            .find(|r| r.id == group.id)
        {
            ids.extend(
                review
                    .stories
                    .iter()
                    .filter(|s| {
                        s.required_stages
                            .iter()
                            .any(|key| key.eq_ignore_ascii_case(stage))
                    })
                    .filter_map(|s| s.story_txt.as_ref())
                    .filter(|id| allowed.contains(id.as_str()))
                    .cloned(),
            );
        }
    }
    (!ids.is_empty()).then(|| ids.into_iter().collect())
}

pub(super) fn build(
    version: &Version,
    native: &native_catalog::Catalog,
    raw: &[u8],
    activity: &[u8],
    review: &[u8],
) -> Result<Vec<Track>> {
    let audio = AudioTable::new(raw, version)?;
    let mut tracks = BTreeMap::new();
    for group in &version.base.catalog.groups {
        let signal = match group.category {
            Category::Roguelike => format!(
                "sys.ON_ROGUELIKE_LOADED.{}",
                group.id.replacen("ro", "rogue_", 1)
            ),
            Category::Sandbox if group.id.starts_with("sandbox_") => {
                format!("sys.ON_SANDBOX_ENTRY.{}", group.id)
            }
            _ => format!("sys.ON_ACTIVITY_LOADED.{}", group.id),
        };
        let default = if let Some(id) = native
            .sets
            .values()
            .find(|s| s.group == group.id)
            .and_then(|s| s.music.as_deref())
            .filter(|s| !s.is_empty())
        {
            audio.music(id).audio
        } else if audio.contains(&signal) {
            audio.audio(&signal)
        } else {
            Audio::empty("本章没有独立目录音乐")
        };
        let mut track = Track {
            id: group.id.clone(),
            name: group.name.clone(),
            audio: default.clone(),
            automatic: Automatic::default(),
            options: vec![Variant {
                id: "default".into(),
                name: "默认曲目".into(),
                audio: default,
            }],
        };
        // Mini-story controllers use the unlocked count as a numeric sub-signal.
        // If every count resolves identically, no player state is needed.
        if group.category == Category::Mini {
            let prefix = format!("sys.ON_ACTIVITY_LOADED.{}.", group.id);
            let entries = audio
                .banks
                .keys()
                .chain(audio.aliases.keys())
                .filter_map(|k| {
                    k.strip_prefix(&prefix)
                        .and_then(|n| n.parse::<u32>().ok())
                        .map(|n| (n, k))
                })
                .collect::<BTreeMap<_, _>>();
            let mut phases: Vec<Variant> = Vec::new();
            let mut schedule = Vec::new();
            for (count, event) in entries {
                let sound = audio.event(event, String::new());
                let index = phases
                    .iter()
                    .position(|v| v.audio.same(&sound.audio))
                    .unwrap_or_else(|| {
                        phases.push(sound);
                        phases.len() - 1
                    });
                schedule.push((count, index));
            }
            let multiple = phases.len() > 1;
            let ids = phases
                .into_iter()
                .enumerate()
                .map(|(i, mut option)| {
                    option.name = if multiple {
                        format!("阶段曲目 {}", i + 1)
                    } else {
                        "活动大厅曲目".into()
                    };
                    add(&mut track, option)
                })
                .collect::<Vec<_>>();
            if multiple {
                let stories = version
                    .base
                    .metadata
                    .review
                    .iter()
                    .find(|r| r.id == group.id)
                    .map(|r| {
                        r.stories
                            .iter()
                            .filter_map(|s| s.story_txt.as_ref())
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !stories.is_empty()
                    && stories
                        .iter()
                        .all(|id| group.stories.iter().any(|s| &s.id == id))
                {
                    track.automatic = Automatic::Count {
                        stories,
                        schedule: schedule
                            .into_iter()
                            .map(|(count, i)| CountEntry {
                                count,
                                option: ids[i].clone(),
                            })
                            .collect(),
                        description: "按本章已完整观看的剧情数量自动切换".into(),
                    };
                } else {
                    track.automatic = Automatic::fallback("未能对应本章剧情进度，使用默认曲目");
                }
            } else if let Some(id) = ids.first() {
                track.automatic = Automatic::Fixed {
                    option: id.clone(),
                    description: "使用原版活动大厅曲目".into(),
                };
            }
        }
        tracks.insert(group.id.clone(), track);
    }
    music_options(&mut tracks, review, &audio)?;
    let f = Flat::new(activity)?;
    let root = f.root()?;
    let detail = f.table(root, 18)?;
    // ActivityDynEntrySwitchData: entry, random-entry and animation selections.
    for (id, row) in f.pairs(root, 46)? {
        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };
        let before = track.options.len();
        let mut variants = BTreeMap::new();
        for (slot, signal_slot, stage_slot) in [(4, 10, 8), (6, 10, 8), (8, 12, 10)] {
            let mut choices = f
                .pairs(row, slot)?
                .into_iter()
                .map(|(key, v)| Ok((f.scalar(v, 6)?, key, v)))
                .collect::<Result<Vec<_>>>()?;
            choices.sort_by_key(|r| r.0);
            let mut entries = Vec::new();
            for (order, key, v) in choices {
                let signal = f.string(v, signal_slot)?;
                let option = if signal.is_empty() {
                    "default".into()
                } else {
                    add(
                        track,
                        audio.event(
                            &format!("sys.ON_ACTIVITY_LOADED.{signal}"),
                            format!("背景曲目 {order}"),
                        ),
                    )
                };
                let stage = if slot == 8 && f.boolean(v, 8)? {
                    String::new()
                } else {
                    f.string(v, stage_slot)?
                };
                entries.push(ProgressEntry {
                    id: key,
                    option,
                    stories: stage_stories(version, &id, &stage),
                });
            }
            variants.insert(slot, entries);
        }
        if track.options.len() > before {
            let slot = if !variants[&8].is_empty() {
                8
            } else if !variants[&4].is_empty() {
                4
            } else {
                6
            };
            track.automatic = Automatic::Progress {
                entries: variants.remove(&slot).unwrap_or_default(),
                random: slot == 6,
                description: "按对应关卡剧情的完整观看进度自动切换".into(),
            };
        }
    }
    // Act27SideData's clock schedule applies to originals and reruns alike.
    for (id, row) in f.pairs(detail, 54)? {
        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };
        let mut schedule = Vec::new();
        for item in f.vector(row, 14)? {
            let hour = f.scalar(item, 6)?;
            ensure!((0..24).contains(&hour), "章节昼夜时间无效");
            let signal = f.string(item, 8)?;
            let label = match signal.rsplit('.').next() {
                Some("day") => "日间曲".into(),
                Some("night") => "夜间曲".into(),
                _ => format!("{hour:02}:00 时段曲目"),
            };
            let option = add(
                track,
                audio.event(&format!("sys.ON_ACTIVITY_LOADED.{signal}"), label),
            );
            schedule.push(ClockEntry {
                start_hour: hour as u8,
                option,
            });
        }
        schedule.sort_by_key(|r| r.start_hour);
        if !schedule.is_empty() {
            ensure!(schedule[0].start_hour == 0, "章节昼夜配置缺少起始时段");
            track.automatic = Automatic::Clock {
                schedule,
                utc_offset_hours: 8,
                description: "按 UTC+8 时间自动切换昼夜曲目".into(),
            };
        }
    }
    // Artist choices use the full camp theme; _climax is only a preview clip.
    for (id, row) in f.pairs(detail, 12)? {
        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };
        for (camp, info) in f.pairs(row, 4)? {
            let name = f.string(info, 6)?;
            add(
                track,
                audio.event(&format!("sys.ON_ACTIVITY_LOADED.{id}.{camp}"), name),
            );
        }
        if track.options.len() > 1 {
            track.automatic = Automatic::fallback("原版按艺人阵营选曲，当前使用默认曲目");
        }
    }
    // Act45SideData: sleep, rehearsal (TV) and live (full) are gameplay states.
    for (id, row) in f.pairs(detail, 84)? {
        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };
        let data = f.table(row, 8)?;
        for (slot, label) in [
            (22, "日常曲目"),
            (18, "排练曲目（短版）"),
            (20, "演出曲目（完整版）"),
        ] {
            let id = f.string(data, slot)?;
            if !id.is_empty() {
                let mut option = audio.music(&id);
                option.name = label.into();
                if add(track, option) == "default" {
                    track.options[0].name = format!("默认曲目 · {label}");
                }
            }
        }
        if track.options.len() > 1 {
            track.automatic = Automatic::fallback("原版按活动舞台状态选曲，当前使用默认曲目");
        }
    }
    Ok(version
        .base
        .catalog
        .groups
        .iter()
        .filter_map(|g| tracks.remove(&g.id))
        .collect())
}
