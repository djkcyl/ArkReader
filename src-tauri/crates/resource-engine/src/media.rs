use crate::image_plan::ImagePlan;
use crate::{
    prefab::Vec2,
    unity::{ObjectId, Unity},
};
use anyhow::{ensure, Context, Result};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use unity_rs_core::{
    serialized::ObjectReference,
    simple_assets::SimpleAssetReadLimits,
    sprite::{Sprite, SpriteReadLimits},
    texture::{read_texture2d, TextureFormat, TextureReadLimits},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageFile {
    pub url: String,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteMetadata {
    pub pivot: Vec2,
    pub rect: Rect,
    pub pixels_per_unit: f64,
    pub texture_rect: Rect,
    pub texture_rect_offset: Vec2,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaSources {
    pub main: ImageFile,
    pub color_main: ImageFile,
    pub split: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<ImageFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_face: Option<ImageFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_rect: Option<Rect>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterLayout {
    pub position: Vec2,
    pub size: Vec2,
    pub pivot: Vec2,
    pub scale: crate::prefab::Vec3,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    pub kind: String,
    pub body_index: usize,
    pub expression_index: usize,
    pub face_rect: Rect,
    pub body_path_id: String,
    pub face_path_id: String,
    pub sampling: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageAsset {
    #[serde(flatten)]
    pub file: ImageFile,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub sprite: Option<SpriteMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_repeat_uv: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha_sources: Option<AlphaSources>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<CharacterLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composition: Option<Composition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_effect_texture: Option<ImageEffectTexture>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageEffectTexture {
    #[serde(flatten)]
    pub file: ImageFile,
    pub kind: String,
    pub filter: i64,
    pub wrap_u: i64,
    pub wrap_v: i64,
    pub bundle: String,
    pub md5: String,
    pub texture_id: String,
}
impl ImageAsset {
    pub fn new(file: ImageFile) -> Self {
        Self {
            file,
            sprite: None,
            border: None,
            tile_repeat_uv: None,
            alpha_sources: None,
            layout: None,
            composition: None,
            image_effect_texture: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Asset {
    Image(Box<ImageAsset>),
    Audio { url: String },
    Video(VideoAsset),
    Effect(EffectAsset),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MovieTrack {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoAsset {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub codecs: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<MovieTrack>,
    pub bundle: String,
    pub md5: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectAsset {
    pub url: String,
    #[serde(flatten)]
    pub content: EffectContent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EffectContent {
    Particle {
        profile: serde_json::Value,
    },
    Stamp {
        stamp: serde_json::Value,
    },
    AnimatedKv {
        #[serde(rename = "animatedKV")]
        animated_kv: serde_json::Value,
    },
    Interlude {
        interlude: serde_json::Value,
    },
}

#[derive(Clone)]
pub struct MediaStore {
    pub directory: PathBuf,
    resources: Arc<Mutex<BTreeMap<String, Resource>>>,
    leases: Arc<Mutex<LeaseState>>,
    permanent: Arc<Mutex<BTreeSet<String>>>,
    uses: Arc<Mutex<BTreeMap<String, u64>>>,
    sequence: Arc<AtomicU64>,
}
#[derive(Default)]
struct LeaseState {
    current: BTreeMap<String, BTreeSet<String>>,
    retired: VecDeque<String>,
}
#[derive(Clone)]
pub enum Resource {
    Image(ImagePlan),
    Audio(AudioSource),
    Region(unity_rs_core::source::Region),
    Bytes(Arc<[u8]>),
}
#[derive(Clone)]
pub struct TextureSource {
    pub sources: crate::source_set::SourceSet,
    pub file: usize,
    pub path: i64,
}
impl TextureSource {
    pub fn load(&self) -> Result<unity_rs_core::texture::Texture2D> {
        let studio = self.sources.load()?;
        let object = studio
            .object(self.file, self.path)
            .context("Texture object missing")?;
        Ok(read_texture2d(
            studio.collection(),
            &studio.collection().serialized_files()[self.file].file,
            object.object_index(),
            TextureReadLimits::default(),
        )?)
    }
}
#[derive(Clone)]
pub struct AudioSource {
    sources: crate::source_set::SourceSet,
    file: usize,
    path: i64,
    streaming: Arc<Mutex<Option<unity_rs_core::source::Region>>>,
}
impl AudioSource {
    pub fn cached_wave(&self) -> Option<unity_rs_core::source::Region> {
        self.streaming.lock().unwrap().clone()
    }
    pub fn seekable_wave(&self) -> Result<Option<unity_rs_core::source::Region>> {
        let mut saved = self.streaming.lock().unwrap();
        if let Some(region) = &*saved {
            return Ok(Some(region.clone()));
        }
        let clip = self.load()?;
        if let Some(unity_rs_core::audio::DirectWavKind::Fsb5Vorbis(stream)) = clip.direct_wav {
            let region = crate::audio_stream::vorbis_wave(clip.payload, stream)?;
            *saved = Some(region.clone());
            return Ok(Some(region));
        }
        Ok(None)
    }
    pub fn load(&self) -> Result<unity_rs_core::simple_assets::AudioClipAsset> {
        let studio = self.sources.load()?;
        Ok(studio
            .object(self.file, self.path)
            .context("Audio object missing")?
            .read_audio_clip(SimpleAssetReadLimits::default())?)
    }
}
impl MediaStore {
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            directory: path.to_owned(),
            resources: Arc::new(Mutex::new(BTreeMap::new())),
            leases: Arc::new(Mutex::new(LeaseState::default())),
            permanent: Arc::new(Mutex::new(BTreeSet::new())),
            uses: Arc::new(Mutex::new(BTreeMap::new())),
            sequence: Arc::new(AtomicU64::new(0)),
        })
    }
    pub fn resource(&self, name: &str) -> Option<Resource> {
        let value = self.resources.lock().unwrap().get(name).cloned();
        #[cfg(target_os = "emscripten")]
        let value = value.or_else(|| {
            crate::ui::builtin::read(name)
                .ok()
                .flatten()
                .map(|bytes| Resource::Bytes(Arc::from(bytes)))
        });
        if value.is_some() {
            self.touch(name);
        }
        value
    }
    fn touch(&self, name: &str) {
        self.uses
            .lock()
            .unwrap()
            .insert(name.into(), self.sequence.fetch_add(1, Ordering::Relaxed));
    }
    pub fn contains(&self, name: &str) -> bool {
        #[cfg(target_os = "emscripten")]
        if crate::ui::builtin::contains(name) {
            return true;
        }
        self.resources.lock().unwrap().contains_key(name)
    }
    pub fn names(&self) -> Vec<String> {
        let names = self
            .resources
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>();
        #[cfg(target_os = "emscripten")]
        let names = names
            .into_iter()
            .chain(
                crate::ui::builtin::files()
                    .into_iter()
                    .map(|n| n.trim_start_matches("media/").to_owned())
                    .filter(|n| crate::ui::builtin::contains(n)),
            )
            .collect::<BTreeSet<_>>();
        names.into_iter().collect()
    }
    pub fn available(&self, value: &serde_json::Value) -> bool {
        let mut names = Vec::new();
        crate::artifacts::media_files(value, &mut names);
        names
            .iter()
            .all(|n| self.contains(n.trim_start_matches("media/")))
    }
    pub fn pin(&self, names: &BTreeSet<String>) {
        *self.permanent.lock().unwrap() = names
            .iter()
            .map(|n| n.trim_start_matches("media/").to_owned())
            .collect();
    }
    pub fn retain(&self, id: &str, value: &serde_json::Value) {
        let mut names = Vec::new();
        crate::artifacts::media_files(value, &mut names);
        if names.is_empty() {
            return;
        }
        let mut leases = self.leases.lock().unwrap();
        if leases.retired.iter().any(|old| old == id) {
            return;
        }
        leases.current.insert(
            id.into(),
            names
                .into_iter()
                .map(|n| n.trim_start_matches("media/").to_owned())
                .collect(),
        );
    }
    pub fn release(&self, id: &str) {
        let mut leases = self.leases.lock().unwrap();
        leases.current.remove(id);
        if !leases.retired.iter().any(|old| old == id) {
            leases.retired.push_back(id.into());
        }
        while leases.retired.len() > 4096 {
            leases.retired.pop_front();
        }
    }
    pub fn lease_ids(&self) -> Vec<String> {
        self.leases
            .lock()
            .unwrap()
            .current
            .keys()
            .cloned()
            .collect()
    }
    pub fn has_lease(&self, id: &str) -> bool {
        self.leases.lock().unwrap().current.contains_key(id)
    }
    pub fn trim(&self) {
        self.sweep(true);
    }
    pub fn clear_cached_indexes(&self) {
        self.sweep(false);
        crate::source_set::release_idle();
        crate::unity_bundle::release_idle();
    }
    fn sweep(&self, cache_indexes: bool) {
        let mut keep = self.permanent.lock().unwrap().clone();
        let leases = self.leases.lock().unwrap();
        for files in leases.current.values() {
            keep.extend(files.iter().cloned());
        }
        drop(leases);
        let uses = self.uses.lock().unwrap().clone();
        let mut resources = self.resources.lock().unwrap();
        for (name, resource) in resources.iter() {
            if !keep.contains(name) {
                if let Resource::Audio(audio) = resource {
                    *audio.streaming.lock().unwrap() = None;
                }
            }
        }
        // Re-entry reuses bounded source/scene indexes, never RGBA or PCM.
        let mut candidates = resources
            .iter()
            .filter(|(name, _)| !keep.contains(*name))
            .filter_map(|(name, resource)| {
                let bytes = match resource {
                    Resource::Image(p) => p.metadata_bytes,
                    Resource::Audio(p) => p.sources.metadata_bytes + 128,
                    Resource::Bytes(b) if name.ends_with(".json") => b.len(),
                    _ => return None,
                };
                Some((uses.get(name).copied().unwrap_or(0), name.clone(), bytes))
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|(used, _, _)| std::cmp::Reverse(*used));
        let mut retained = 0;
        for (_, name, bytes) in candidates {
            if cache_indexes && retained + bytes <= 32 * 1024 * 1024 {
                retained += bytes;
                keep.insert(name);
            }
        }
        resources.retain(|name, _| keep.contains(name));
        let names = resources.keys().cloned().collect::<BTreeSet<_>>();
        drop(resources);
        self.uses
            .lock()
            .unwrap()
            .retain(|name, _| names.contains(name));
        // Live requests own their sources. Drop cache ownership even when a
        // different scene or home music still has a lease.
        crate::source_set::release_idle();
        crate::unity_bundle::release_idle();
    }
    pub fn memory(&self) -> serde_json::Value {
        let resources = self.resources.lock().unwrap();
        serde_json::json!({"handles":resources.len(),"residentEncodedBytes":resources.values().map(|r|if let Resource::Bytes(b)=r{b.len()}else{0}).sum::<usize>(),"packagedArchiveBytes":crate::ui::builtin::archive_bytes(),"bundleBlockBytes":crate::unity_bundle::cached_bytes(),"leases":self.leases.lock().unwrap().current.len(),"runtimeMediaFiles":std::fs::read_dir(&self.directory).map(|entries|entries.count()).unwrap_or(0)})
    }
    pub fn register(&self, name: String, resource: Resource) -> Result<String> {
        crate::cache::resource_path(&name)?;
        let hashed = name
            .split('.')
            .next()
            .is_some_and(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
        let mut resources = self.resources.lock().unwrap();
        if hashed && !matches!(resource, Resource::Region(_)) {
            resources.entry(name.clone()).or_insert(resource);
        } else {
            resources.insert(name.clone(), resource);
        }
        drop(resources);
        self.touch(&name);
        Ok(format!("/media/{name}"))
    }
    pub fn metadata(&self, name: &str) -> Result<Vec<u8>> {
        match self.resource(name).context("Missing resource metadata")? {
            Resource::Bytes(b) => Ok(b.to_vec()),
            _ => anyhow::bail!("Resource is not metadata"),
        }
    }
    pub fn bytes(&self, data: &[u8], extension: &str) -> Result<String> {
        ensure!(
            extension.bytes().all(|b| b.is_ascii_alphanumeric()),
            "Invalid media extension"
        );
        let digest = format!("{:x}", Sha256::digest(data));
        let name = format!("{digest}.{extension}");
        self.register(name, Resource::Bytes(Arc::from(data)))
    }
    pub fn named(&self, name: &str, data: &[u8]) -> Result<String> {
        self.register(name.into(), Resource::Bytes(Arc::from(data)))
    }
    pub fn image(&self, image: &ImagePlan) -> Result<ImageFile> {
        Ok(ImageFile {
            url: self.register(format!("{}.png", image.key), Resource::Image(image.clone()))?,
            width: image.width(),
            height: image.height(),
        })
    }
    pub fn named_image(&self, name: &str, image: &ImagePlan) -> Result<String> {
        self.register(name.into(), Resource::Image(image.clone()))
    }

    pub fn webp(&self, image: &ImagePlan) -> Result<ImageFile> {
        Ok(ImageFile {
            url: self.register(
                format!("{}.webp", image.key),
                Resource::Image(image.clone()),
            )?,
            width: image.width(),
            height: image.height(),
        })
    }
    pub fn audio(&self, env: &Unity, id: ObjectId) -> Result<Asset> {
        let clip = env
            .object(id)?
            .read_audio_clip(SimpleAssetReadLimits::default())?;
        clip.direct_wav
            .context("Unsupported official audio codec")?;
        let key = crate::artifacts::fingerprint(&("audio", &env.sources.key, id.file, id.path))?;
        Ok(Asset::Audio {
            url: self.register(
                format!("{key}.wav"),
                Resource::Audio(AudioSource {
                    sources: env.sources.clone(),
                    file: id.file,
                    path: id.path,
                    streaming: Arc::new(Mutex::new(None)),
                }),
            )?,
        })
    }
    pub fn font(&self, env: &Unity, id: ObjectId, name: Option<&str>) -> Result<String> {
        let font = env
            .object(id)?
            .read_font(SimpleAssetReadLimits::default())?;
        ensure!(!font.payload.is_empty(), "Official font is empty");
        let key = crate::artifacts::fingerprint(&("font", &env.sources.key, id.file, id.path))?;
        self.register(
            name.map(str::to_owned)
                .unwrap_or_else(|| format!("{key}.otf")),
            Resource::Region(font.payload),
        )
    }
    pub fn image_asset(&self, image: &ImagePlan, sprite: Option<&Sprite>) -> Result<ImageAsset> {
        let mut result = ImageAsset::new(self.image(image)?);
        if let Some(sprite) = sprite {
            result.sprite = Some(sprite_metadata(sprite));
        }
        Ok(result)
    }
    pub fn ui_sprite_asset(&self, image: &ImagePlan, sprite: &Sprite) -> Result<ImageAsset> {
        let mut asset = self.image_asset(image, Some(sprite))?;
        let b = sprite.border;
        asset.border = Some([b.x.into(), b.y.into(), b.z.into(), b.w.into()]);
        Ok(asset)
    }
}

pub fn texture(env: &Unity, id: ObjectId) -> Result<ImagePlan> {
    let object = env.object(id)?;
    let collection = env.studio.collection();
    let source = read_texture2d(
        collection,
        &collection.serialized_files()[id.file].file,
        object.object_index(),
        TextureReadLimits::default(),
    )?;
    let eligible = source.image_count == 1
        && source.mips_stripped == 0
        && matches!(source.format.0, 10 | 12 | 34 | 45..=59);
    let source_ref = TextureSource {
        sources: env.sources.clone(),
        file: id.file,
        path: id.path,
    };
    let deferred = source_ref.clone();
    let mut plan = ImagePlan::new(
        &("texture", &env.sources.key, id.file, id.path),
        source.width,
        source.height,
        move || {
            let source = deferred.load()?;
            let rgba = source.decode_mip_rgba8(0, TextureReadLimits::default())?;
            let mut image = RgbaImage::from_raw(rgba.width, rgba.height, rgba.pixels)
                .context("Invalid decoded texture dimensions")?;
            image::imageops::flip_vertical_in_place(&mut image);
            if source.format == TextureFormat::ALPHA8 {
                alpha_only_color(&mut image);
            }
            Ok(image)
        },
    )?;
    if eligible {
        plan.compressed = Some(source_ref);
    }
    plan.metadata_bytes += env.sources.metadata_bytes;
    Ok(plan)
}
pub fn sprite(env: &Unity, id: ObjectId) -> Result<(ImagePlan, Sprite)> {
    let object = env.object(id)?;
    let metadata = object.read_sprite(SpriteReadLimits::default())?;
    let sources = env.sources.clone();
    let mut black = false;
    let pointer = metadata.render_data.texture;
    if let Some(texture) = env.reference(
        id,
        ObjectReference {
            file_id: pointer.file_id,
            path_id: pointer.path_id,
        },
    )? {
        let object = env.object(texture)?;
        let collection = env.studio.collection();
        let source = read_texture2d(
            collection,
            &collection.serialized_files()[texture.file].file,
            object.object_index(),
            TextureReadLimits::default(),
        )?;
        if source.format == TextureFormat::ALPHA8 {
            black = true;
        }
    }
    let image = sprite_plan(&sources, id.file, &metadata, black)?;
    Ok((image, metadata))
}

pub fn sprite_plan(
    sources: &crate::source_set::SourceSet,
    file: usize,
    sprite: &Sprite,
    black: bool,
) -> Result<ImagePlan> {
    // Atlas variants can override the authored rect. Ask the verified decoder
    // for their dimensions; retain only the recipe, never the decoded page.
    let (width, height) = if !sprite.sprite_atlas.is_null()
        || (sprite.render_data_key.is_some() && sources.has_atlas)
    {
        let studio = sources.load()?;
        let p = unity_rs_core::sprite::decode_sprite_rgba8_by_file_index(
            studio.collection(),
            file,
            sprite,
            SpriteReadLimits::default(),
            TextureReadLimits::default(),
        )?;
        (p.width, p.height)
    } else {
        let r = sprite.render_data.texture_rect;
        let w = ((r.x + r.width).ceil() - r.x.floor()) as u32;
        let h = ((r.y + r.height).ceil() - r.y.floor()) as u32;
        if sprite.render_data.settings.packed && sprite.render_data.settings.packing_rotation == 4 {
            (h, w)
        } else {
            (w, h)
        }
    };
    let key = ("sprite", &sources.key, file, format!("{sprite:?}"), black);
    let mut plan = ImagePlan::new(&key, width, height, {
        let sources = sources.clone();
        let sprite = sprite.clone();
        move || {
            let studio = sources.load()?;
            let p = unity_rs_core::sprite::decode_sprite_rgba8_by_file_index(
                studio.collection(),
                file,
                &sprite,
                SpriteReadLimits::default(),
                TextureReadLimits::default(),
            )?;
            let mut image = RgbaImage::from_raw(p.width, p.height, p.pixels)
                .context("Invalid sprite dimensions")?;
            if black {
                alpha_only_color(&mut image)
            }
            Ok(image)
        }
    })?;
    plan.metadata_bytes += sources.metadata_bytes;
    Ok(plan)
}

fn alpha_only_color(image: &mut RgbaImage) {
    // Alpha-only UI masks carry no authored color; their exported RGB stays black.
    for pixel in image.pixels_mut() {
        pixel[0] = 0;
        pixel[1] = 0;
        pixel[2] = 0;
    }
}
pub fn texture_id(env: &Unity, id: ObjectId, sprite: &Sprite) -> Result<ObjectId> {
    let reference = sprite.render_data.texture;
    env.reference(
        id,
        ObjectReference {
            file_id: reference.file_id,
            path_id: reference.path_id,
        },
    )?
    .context("Sprite has no texture")
}
pub fn sprite_metadata(sprite: &Sprite) -> SpriteMetadata {
    let r = sprite.rect;
    let t = sprite.render_data.texture_rect;
    let p = sprite.pivot;
    let o = sprite.render_data.texture_rect_offset;
    SpriteMetadata {
        pivot: Vec2 {
            x: p.x.into(),
            y: p.y.into(),
        },
        rect: Rect {
            x: r.x.into(),
            y: r.y.into(),
            width: r.width.into(),
            height: r.height.into(),
        },
        pixels_per_unit: sprite.pixels_to_units.into(),
        texture_rect: Rect {
            x: t.x.into(),
            y: t.y.into(),
            width: t.width.into(),
            height: t.height.into(),
        },
        texture_rect_offset: Vec2 {
            x: o.x.into(),
            y: o.y.into(),
        },
    }
}

pub fn sample_linear(image: &RgbaImage, x: f64, y: f64) -> Rgba<u8> {
    let x = x.clamp(0.0, (image.width() - 1) as f64);
    let y = y.clamp(0.0, (image.height() - 1) as f64);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(image.width() - 1);
    let y1 = (y0 + 1).min(image.height() - 1);
    let a = x - x0 as f64;
    let b = y - y0 as f64;
    Rgba(std::array::from_fn(|c| {
        let top =
            image.get_pixel(x0, y0)[c] as f64 * (1.0 - a) + image.get_pixel(x1, y0)[c] as f64 * a;
        let bottom =
            image.get_pixel(x0, y1)[c] as f64 * (1.0 - a) + image.get_pixel(x1, y1)[c] as f64 * a;
        (top * (1.0 - b) + bottom * b).clamp(0.0, 255.0) as u8
    }))
}
pub fn resize_linear(image: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage> {
    ensure!(
        width > 0 && height > 0 && (width as u64) * (height as u64) <= 64 * 1024 * 1024,
        "Invalid image size"
    );
    let sx = image.width() as f64 / width as f64;
    let sy = image.height() as f64 / height as f64;
    Ok(RgbaImage::from_fn(width, height, |x, y| {
        sample_linear(
            image,
            (x as f64 + 0.5) * sx - 0.5,
            (y as f64 + 0.5) * sy - 0.5,
        )
    }))
}
pub fn replace_face(body: &RgbaImage, face: &RgbaImage, rect: Rect) -> Result<RgbaImage> {
    ensure!(
        [rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .all(f64::is_finite)
            && rect.width > 0.0
            && rect.height > 0.0,
        "Invalid face UV rectangle"
    );
    let left = (rect.x - 0.5).ceil().max(0.0) as u32;
    let top = (rect.y - 0.5).ceil().max(0.0) as u32;
    let right = (rect.x + rect.width - 0.5)
        .floor()
        .min((body.width() - 1) as f64);
    let bottom = (rect.y + rect.height - 0.5)
        .floor()
        .min((body.height() - 1) as f64);
    let mut result = body.clone();
    if left as f64 <= right && top as f64 <= bottom {
        for y in top..=bottom as u32 {
            for x in left..=right as u32 {
                let pixel = sample_linear(
                    face,
                    (x as f64 + 0.5 - rect.x) * face.width() as f64 / rect.width - 0.5,
                    (y as f64 + 0.5 - rect.y) * face.height() as f64 / rect.height - 0.5,
                );
                result.put_pixel(x, y, pixel);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "../tests/unit/media-lifetime.rs"]
mod lifetime_tests;
