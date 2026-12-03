use crate::{
    character::CharacterRef,
    model::{Index, Route},
    script::{Analyzer, Compatibility, Reference, Support},
    source::Source,
    stories::Stories,
    unity::Unity,
};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub script: String,
    pub variables: BTreeMap<String, serde_json::Value>,
    pub audio_corrections: Vec<crate::stories::AudioCorrection>,
    pub script_binding: Option<crate::archives::Binding>,
    pub variable_binding: Option<crate::archives::Binding>,
    pub compatibility: Compatibility,
    pub wanted: BTreeMap<String, BTreeSet<String>>,
    pub tile_sprites: BTreeSet<String>,
    pub unresolved_sound_keys: BTreeSet<String>,
    pub unresolved_music_keys: BTreeSet<String>,
    pub missing: BTreeSet<String>,
    pub historical: Vec<crate::historical::Movie>,
    pub supplemental: Vec<RecoveredAsset>,
    #[serde(skip)]
    missing_references: Vec<Reference>,
}

#[derive(Debug, Serialize)]
pub struct RecoveredAsset {
    pub reference: Reference,
    pub binding: crate::archives::Binding,
}
#[derive(Serialize)]
pub struct PlaybackWarning {
    pub code: &'static str,
    pub message: &'static str,
    pub resources: Vec<String>,
}
impl Plan {
    /// Nonfatal diagnostics for any story. Blocking failures remain preparation
    /// errors and never reach a ready playback pack.
    pub fn warnings(&self) -> Vec<PlaybackWarning> {
        let mut warnings = Vec::new();
        for (code, message, resources) in [
            ("unresolved-sound", "部分音效未找到可用资源，继续播放时将跳过对应声音。", &self.unresolved_sound_keys),
            ("unresolved-music", "部分背景音乐未找到可用资源，将跳过这次音乐切换；已有音乐会继续，否则保持无背景音乐。", &self.unresolved_music_keys),
        ] {
            if !resources.is_empty() {
                warnings.push(PlaybackWarning { code, message, resources: resources.iter().cloned().collect() });
            }
        }
        if !self.audio_corrections.is_empty() {
            warnings.push(PlaybackWarning {
                code: "corrected-resource-reference",
                message: "本段使用了已核实的音频引用修正，将播放原先无效引用未能触发的声音。",
                resources: self
                    .audio_corrections
                    .iter()
                    .map(|c| {
                        format!(
                            "${} → {}",
                            c.variable,
                            c.resource.rsplit('/').next().unwrap_or(&c.resource)
                        )
                    })
                    .collect(),
            });
        }
        warnings
    }
    pub fn recovery_queries(&self) -> BTreeSet<crate::archives::Lookup> {
        self.missing_references
            .iter()
            .filter_map(historical_lookup)
            .collect()
    }
    pub fn recovered_groups(
        &self,
    ) -> BTreeMap<(u64, String), (&crate::archives::Binding, BTreeSet<String>)> {
        let mut groups = BTreeMap::new();
        for asset in &self.supplemental {
            groups
                .entry((asset.binding.version_id, asset.binding.route.bundle.clone()))
                .or_insert_with(|| (&asset.binding, BTreeSet::new()))
                .1
                .insert(asset.reference.key.clone());
        }
        groups
    }
}

fn historical_lookup(r: &Reference) -> Option<crate::archives::Lookup> {
    use crate::archives::Lookup;
    let bundle = match r.command.as_str() {
        "character" | "charslot" => Some(format!(
            "avg/characters/{}.ab",
            CharacterRef::parse(&r.key).base
        )),
        "imgeffect" => Some(format!("avg/effects/image/{}.ab", r.key)),
        "spellsticker" => Some(format!("avg/spellsticker/{}.ab", r.key)),
        "animated-kv" => Some(format!("avg/animatedkv/{}.ab", r.key)),
        "animtext" => Some(format!("avg/animatetext/{}.ab", r.key)),
        "bgeffect" => Some(format!("avg/effects/background/{}.ab", r.key)),
        "effect" => Some("avg/fx/battle.ab".into()),
        "interlude-mask" => Some("avg/[uc]common.ab".into()),
        "video" => r
            .raw
            .to_lowercase()
            .strip_prefix("video/")
            .and_then(|s| s.strip_suffix(".mp4"))
            .map(|s| format!("raw/video/{s}.usm")),
        _ => None,
    };
    if let Some(name) = bundle {
        return Some(Lookup::Bundle(name));
    }
    let asset = match r.command.as_str() {
        "background" => format!("avg/backgrounds/{}", r.key),
        "image" => format!("avg/images/{}", r.key),
        "imgeffect-image" => format!(
            "avg/images/{}",
            r.key.strip_prefix("imgfx:").unwrap_or(&r.key)
        ),
        "cgitem" | "showitem" => format!("avg/items/{}", r.key),
        "interlude-uichar" => format!("cutin/characters/{}", r.key),
        "playsound" | "playmusic" | "playvoice" => {
            if r.raw.starts_with('$') {
                return None;
            }
            let path = audio_path(&r.raw);
            if !path.contains('/') {
                return None;
            }
            if path.starts_with("audio/") {
                path
            } else {
                format!("audio/{path}")
            }
        }
        _ => return None,
    };
    Some(Lookup::Asset(asset))
}

pub fn routed<'a>(index: &'a Index, command: &str, raw: &str, key: &str) -> Option<&'a Route> {
    let prefix = match command {
        "background" => Some("avg/backgrounds/"),
        "image" => Some("avg/images/"),
        "cgitem" | "showitem" => Some("avg/items/"),
        "interlude-uichar" => Some("cutin/characters/"),
        _ => None,
    };
    if let Some(prefix) = prefix {
        if let Some(route) = index.routes.get(&format!("{prefix}{key}")) {
            return Some(route);
        }
    }
    if matches!(command, "playmusic" | "playsound" | "playvoice") {
        let path = audio_path(raw);
        if path.contains('/') {
            let path = if path.starts_with("audio/") {
                path
            } else {
                format!("audio/{path}")
            };
            return index.routes.get(&path);
        }
    }
    None
}

fn audio_path(raw: &str) -> String {
    let path = raw.replace('\\', "/").to_lowercase();
    path.strip_suffix(".wav")
        .or_else(|| path.strip_suffix(".ogg"))
        .unwrap_or(&path)
        .to_owned()
}
fn loop_base(key: &str) -> &str {
    key.strip_suffix("_intro")
        .or_else(|| key.strip_suffix("_loop"))
        .unwrap_or(key)
}

fn audio_candidates(raw: &str, source: &Source) -> Vec<String> {
    let path = audio_path(raw);
    let Some((parent, _)) = path.rsplit_once('/') else {
        return Vec::new();
    };
    let mut direct = vec![
        format!("audio/{path}.ab"),
        format!("audio/{parent}.ab"),
        format!("audio/{}.ab", loop_base(&path)),
    ];
    let mut ancestor = parent;
    while let Some((prefix, _)) = ancestor.rsplit_once('/') {
        ancestor = prefix;
        direct.push(format!("audio/{ancestor}.ab"));
    }
    let mut families = vec![format!("audio/{parent}")];
    if let Some(category) = parent
        .strip_prefix("sound_beta_2/customse/")
        .and_then(|s| s.split('/').next())
    {
        direct.push(format!("audio/custom_se/{category}.ab"));
    }
    if parent.starts_with("sound_beta_2/battle/") {
        families.push("audio/sound_beta_2/btl_snd".into());
    }
    if parent.starts_with("sound_beta_2/enemy/") {
        let category = parent.rsplit('/').next().unwrap_or_default();
        if let Some(family) = match category {
            "e_atk" => Some("atk"),
            "e_imp" => Some("imp"),
            "e_skill" => Some("skill"),
            _ => None,
        } {
            families.push(format!("audio/sound_beta_2/enmy_snd_{family}"));
        }
    }
    for family in families {
        for name in source.manifest.entries.keys() {
            if name
                .strip_prefix(&format!("{family}_"))
                .and_then(|s| s.strip_suffix(".ab"))
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
            {
                direct.push(name.clone());
            }
        }
    }
    let mut seen = BTreeSet::new();
    direct
        .into_iter()
        .filter(|name| source.manifest.entries.contains_key(name) && seen.insert(name.clone()))
        .collect()
}

struct Resolver<'a> {
    index: &'a Index,
    source: &'a Source,
    media: BTreeMap<String, String>,
    scanned: BTreeSet<String>,
    identified: BTreeMap<(i32, String), String>,
}
impl Resolver<'_> {
    fn exists(&self, name: String) -> Option<String> {
        self.source
            .manifest
            .entries
            .contains_key(&name)
            .then_some(name)
    }
    async fn scan(&mut self, bundle: &str, class_id: i32, prefix: Option<&str>) -> Result<()> {
        if !self.scanned.insert(bundle.into()) {
            return Ok(());
        }
        let path = self.source.bundle(bundle).await?;
        let cancel = self.source.cancellation();
        let prefix = prefix.map(str::to_owned);
        let names = crate::runtime::blocking(move || {
            let env = Unity::open(&[path], cancel)?;
            let mut names = BTreeSet::new();
            if let Some(prefix) = prefix {
                for (container, objects) in &env.containers {
                    if !container.starts_with(&prefix) {
                        continue;
                    }
                    if objects
                        .iter()
                        .any(|&id| env.object(id).is_ok_and(|o| o.class_id() == class_id))
                    {
                        if let Some(stem) =
                            Path::new(container).file_stem().and_then(|s| s.to_str())
                        {
                            names.insert(stem.to_lowercase());
                        }
                    }
                }
            } else {
                for object in env.studio.objects().filter(|o| o.class_id() == class_id) {
                    if let Some(name) = object.name() {
                        names.insert(name.to_lowercase());
                    }
                }
            }
            Ok::<_, anyhow::Error>(names)
        })
        .await??;
        for name in names {
            self.identified
                .insert((class_id, name.clone()), bundle.into());
            self.media.insert(name, bundle.into());
        }
        Ok(())
    }

    async fn resolve(&mut self, reference: &Reference) -> Result<Option<String>> {
        let Reference {
            command, raw, key, ..
        } = reference;
        if let Some(route) = routed(self.index, command, raw, key) {
            return Ok(Some(route.bundle.clone()));
        }
        let name = match command.as_str() {
            "imgeffect" => Some(format!("avg/effects/image/{key}.ab")),
            "spellsticker" => Some(format!("avg/spellsticker/{key}.ab")),
            "animated-kv" => Some(format!("avg/animatedkv/{key}.ab")),
            "animtext" => Some(format!("avg/animatetext/{key}.ab")),
            "bgeffect" => Some(format!("avg/effects/background/{key}.ab")),
            "effect" => Some("avg/fx/battle.ab".into()),
            "interlude-mask" => Some("avg/[uc]common.ab".into()),
            "character" | "charslot" => Some(format!(
                "avg/characters/{}.ab",
                CharacterRef::parse(key).base
            )),
            _ => None,
        };
        if let Some(name) = name {
            return Ok(self.exists(name));
        }
        if command == "imgeffect-image" {
            let key = key.strip_prefix("imgfx:").unwrap_or(key);
            return Ok(routed(self.index, "image", raw, key)
                .or_else(|| self.index.media.get(key))
                .map(|r| r.bundle.clone()));
        }
        if command == "video" {
            let path = raw.to_lowercase();
            if path.starts_with("video/")
                && path.ends_with(".mp4")
                && !path.split('/').any(|s| s == "..")
                && !path.contains('\\')
            {
                return Ok(self.exists(format!("raw/{}.usm", path.trim_end_matches(".mp4"))));
            }
            return Ok(None);
        }
        if matches!(command.as_str(), "cgitem" | "showitem" | "interlude-uichar") {
            if let Some(bundle) = self.identified.get(&(213, key.clone())) {
                return Ok(Some(bundle.clone()));
            }
            let cutin = command == "interlude-uichar";
            let direct = if cutin {
                format!("cutin/characters/{key}.ab")
            } else {
                format!("avg/items/{key}.ab")
            };
            let family = if cutin {
                "spritepack/cutin_char_"
            } else {
                "avg/items/avg_item_img_hub_"
            };
            let prefix = if cutin {
                "dyn/cutin/characters/"
            } else {
                "dyn/avg/items/"
            };
            let mut candidates = vec![direct];
            candidates.extend(
                self.source
                    .manifest
                    .entries
                    .keys()
                    .filter(|name| name.starts_with(family))
                    .cloned(),
            );
            for name in candidates {
                if self.source.manifest.entries.contains_key(&name) {
                    self.scan(&name, 213, Some(prefix)).await?;
                    if let Some(bundle) = self.identified.get(&(213, key.clone())) {
                        return Ok(Some(bundle.clone()));
                    }
                }
            }
            return Ok(None);
        }
        if let Some(bundle) = self.media.get(key) {
            return Ok(Some(bundle.clone()));
        }
        if matches!(command.as_str(), "playmusic" | "playsound" | "playvoice") {
            let mut candidates = Vec::new();
            if let Some(route) = self.index.media.get(loop_base(key)) {
                candidates.push(route.bundle.clone());
            }
            candidates.extend(audio_candidates(raw, self.source));
            for name in candidates {
                self.scan(&name, 83, None).await?;
                if let Some(bundle) = self.media.get(key) {
                    return Ok(Some(bundle.clone()));
                }
            }
        }
        Ok(None)
    }
}

pub async fn plan(stories: &Stories, id: &str) -> Result<Plan> {
    plan_inner(stories, id, true).await
}
pub async fn plan_index(stories: &Stories, id: &str) -> Result<Plan> {
    plan_inner(stories, id, false).await
}
async fn plan_inner(stories: &Stories, id: &str, recover: bool) -> Result<Plan> {
    let script = stories.text(id, false).await?;
    let resolved = stories.variables(id).await?;
    let variables = resolved.values;
    let script_binding = if stories.index.stories.contains_key(id) {
        None
    } else {
        stories.archive_binding(id, false).await?
    };
    let variable_binding = stories.variable_binding(id).await?;
    let mut compatibility = stories.inspect(&script, &variables).await?;
    compatibility.resource_version = Some(stories.index.source.version.clone());
    compatibility.client_version = Some(stories.index.source.client_version.clone());
    compatibility.story = Some(id.into());
    compatibility.analyzer_sha256 = Some(Analyzer::revision());
    {
        use sha2::{Digest, Sha256};
        compatibility.script_sha256 = Some(format!("{:x}", Sha256::digest(script.as_bytes())));
    }
    if recover && compatibility.status != Support::Supported {
        return Err(crate::error::Error::UnsupportedScript(Box::new(compatibility)).into());
    }
    let text = script.clone();
    let reference_variables = variables.clone();
    let cancel = stories.source.cancellation();
    let references = crate::runtime::blocking(move || {
        Analyzer::references(&text, &reference_variables, &cancel)
    })
    .await??;
    let mut result = Plan {
        id: id.into(),
        script,
        variables,
        audio_corrections: resolved.audio_corrections,
        script_binding,
        variable_binding,
        compatibility,
        wanted: BTreeMap::new(),
        tile_sprites: BTreeSet::new(),
        unresolved_sound_keys: BTreeSet::new(),
        unresolved_music_keys: BTreeSet::new(),
        missing: BTreeSet::new(),
        historical: Vec::new(),
        supplemental: Vec::new(),
        missing_references: Vec::new(),
    };
    let mut missing_references = Vec::new();
    let mut resolver = Resolver {
        index: &stories.index,
        source: &stories.source,
        media: stories
            .index
            .media
            .iter()
            .map(|(key, route)| (key.clone(), route.bundle.clone()))
            .collect(),
        scanned: BTreeSet::new(),
        identified: BTreeMap::new(),
    };
    for reference in references {
        stories.source.checkpoint()?;
        if let Some(bundle) = resolver.resolve(&reference).await? {
            result
                .wanted
                .entry(bundle)
                .or_default()
                .insert(reference.key.clone());
            if reference.tile_metadata {
                result.tile_sprites.insert(reference.key);
            }
        } else if matches!(reference.command.as_str(), "playsound" | "playmusic")
            && reference
                .raw
                .strip_prefix('$')
                .is_some_and(|key| !result.variables.contains_key(key))
        {
            if reference.command == "playmusic" {
                result.unresolved_music_keys.insert(reference.key);
            } else {
                result.unresolved_sound_keys.insert(reference.key);
            }
        } else {
            if reference.command == "video" && stories.archives.is_none() {
                if let Some(movie) = crate::historical::movie(
                    id,
                    &reference.raw,
                    &reference.key,
                    !stories.source.manifest.base_url.is_empty(),
                    stories.source.manifest.origin,
                )? {
                    result.historical.push(movie);
                    continue;
                }
            }
            result.missing.insert(reference.raw.clone());
            missing_references.push(reference);
        }
    }
    if let Some(archives) = stories.archives.as_ref().filter(|_| recover) {
        let queries = missing_references
            .iter()
            .filter_map(historical_lookup)
            .collect::<BTreeSet<_>>();
        if !queries.is_empty() {
            let recovered = archives
                .find_many(
                    &queries,
                    &stories.source.cancellation(),
                    |done, total, label| stories.history_progress(done, total, label),
                )
                .await?;
            for reference in &missing_references {
                if let Some(binding) = historical_lookup(reference)
                    .and_then(|q| recovered.get(&q))
                    .cloned()
                {
                    result.missing.remove(&reference.raw);
                    if reference.tile_metadata {
                        result.tile_sprites.insert(reference.key.clone());
                    }
                    result.supplemental.push(RecoveredAsset {
                        reference: reference.clone(),
                        binding,
                    });
                }
            }
        }
    }
    if recover && stories.archives.is_some() {
        for reference in &missing_references {
            if reference.command == "video" && result.missing.contains(&reference.raw) {
                if let Some(movie) = crate::historical::movie(
                    id,
                    &reference.raw,
                    &reference.key,
                    !stories.source.manifest.base_url.is_empty(),
                    stories.source.manifest.origin,
                )? {
                    result.missing.remove(&reference.raw);
                    result.historical.push(movie);
                }
            }
        }
    }
    // Check history before classifying an absent audio resource as skippable.
    // Index-only preflight must keep these references for the batched lookup.
    if recover {
        for reference in &missing_references {
            if result.missing.contains(&reference.raw)
                && matches!(reference.command.as_str(), "playsound" | "playmusic")
            {
                if reference.command == "playsound" {
                    result.unresolved_sound_keys.insert(reference.key.clone());
                } else {
                    result.unresolved_music_keys.insert(reference.key.clone());
                }
                if !missing_references.iter().any(|r| {
                    r.raw == reference.raw
                        && !matches!(r.command.as_str(), "playsound" | "playmusic")
                }) {
                    result.missing.remove(&reference.raw);
                }
            }
        }
    }
    result.missing_references = missing_references
        .into_iter()
        .filter(|r| result.missing.contains(&r.raw))
        .collect();
    Ok(result)
}

pub fn dependencies(index: &Index, bundles: &BTreeSet<String>) -> BTreeSet<String> {
    bundles
        .iter()
        .filter_map(|b| index.dependencies.get(b))
        .flatten()
        .filter(|b| !bundles.contains(*b))
        .cloned()
        .collect()
}
