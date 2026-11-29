use crate::{
    media::{self, MediaStore},
    prefab::Prefab,
    unity::{ObjectId, Unity},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
use tokio_util::sync::CancellationToken;

pub async fn navigation(exporter: &crate::export::Exporter) -> Result<Value> {
    let requests = [
        (213, "btn_topmenu_back".to_owned()),
        (213, "btn_topmenu_home".to_owned()),
    ];
    let locations = exporter.client.locate(&requests).await?;
    let files = locations
        .values()
        .flatten()
        .map(|row| row.file.clone())
        .collect::<BTreeSet<_>>();
    let common = std::sync::Arc::new(exporter.open("avg/[uc]common.ab").await?);
    let env = exporter
        .client
        .environment(&files.into_iter().collect::<Vec<_>>(), common)
        .await?;
    let store = exporter.store.clone();
    crate::runtime::blocking(move || {
        let mut controls = BTreeMap::new();
        let prefab = Prefab::new(&env, "panel_common_topmenu", Some([1280.0, 720.0]))?;
        for (_, name) in requests {
            let rows = locations
                .get(&(213, name.clone()))
                .context("Native navigation image missing")?;
            ensure!(rows.len() == 1, "Native navigation image is ambiguous");
            let id = crate::ui::locate(&env, &rows[0])?;
            let (pixels, sprite) = media::sprite(&env, id)?;
            let (image_path, hit_path) = if name == "btn_topmenu_back" {
                (
                    "panel_default/btn_back_img",
                    "btn_topmenu_back/panel_hotspot",
                )
            } else {
                (
                    "panel_default/btn_topmenu_home",
                    "panel_default/btn_topmenu_home/panel_hotspot",
                )
            };
            controls.insert(
                name,
                json!({
                    "image":store.image(&pixels)?,"sprite":media::sprite_metadata(&sprite),
                    "rect":prefab.rect(&format!("panel_common_topmenu/{image_path}"))?,
                    "hitbox":prefab.rect(&format!("panel_common_topmenu/{hit_path}"))?
                }),
            );
        }
        Ok::<_, anyhow::Error>(json!(controls))
    })
    .await?
}

pub const BUNDLES: &[&str] = &[
    "ui/[uc]mixstory.ab",
    "ui/stage/dynres/zone_group_holder.ab",
    "ui/[uc]cggallery.ab",
    "ui/pages/story_review_page.ab",
    "arts/ui/[uc]packed.ab",
];
const ROOTS: &[(&str, Option<[f64; 2]>)] = &[
    ("panel_zone_group_mixstory", Some([1280.0, 720.0])),
    ("stage_mix_story_brief_state", Some([1280.0, 720.0])),
    ("stage_mix_story_brief_line_item", None),
    ("stage_mix_story_overall_state", Some([1280.0, 720.0])),
    ("stage_mix_story_overall_group_head_view", None),
    ("stage_mix_story_overall_group_row_view", None),
    ("stage_mix_story_overall_group_item_view", None),
    ("cg_gallery_inspect_state", Some([1280.0, 720.0])),
    ("cg_gallery_page", Some([1280.0, 720.0])),
    ("cg_gallery_collection_state", Some([1280.0, 720.0])),
    ("cg_gallery_collection_display_item", None),
    ("cg_gallery_collection_display_head", None),
    ("cg_gallery_collection_display_column", None),
    ("cg_gallery_collection_line_item", None),
    ("act_view", None),
    ("other_line_view", None),
    ("split_view", None),
    ("storyline_view", None),
    ("activity_review_detail_state", Some([1280.0, 720.0])),
    ("activity_review_item", None),
    ("mini_review_detail_state", Some([1280.0, 720.0])),
    ("story_review_mini_detail_item", None),
];

struct Graphics<'a> {
    env: &'a Unity,
    store: &'a MediaStore,
    sprites: BTreeMap<ObjectId, Value>,
    atlases: BTreeMap<ObjectId, BTreeMap<String, Value>>,
    flows: BTreeMap<ObjectId, Value>,
    dynamic: BTreeMap<(String, String), ObjectId>,
}
impl Graphics<'_> {
    fn dynamic(&mut self, bake: &Value) -> Result<Value> {
        let holder = bake["holderName"]
            .as_str()
            .context("Dynamic sprite holder missing")?;
        let guid = bake["id"].as_str().context("Dynamic sprite key missing")?;
        let key = (holder.to_owned(), guid.to_owned());
        if let Some(&id) = self.dynamic.get(&key) {
            return self.sprite(id);
        }
        let prefab = Prefab::new(self.env, holder, None)?;
        for component in &prefab.objects[&prefab.root].components {
            let Some(id) = component.component.resolve(self.env, prefab.root)? else {
                continue;
            };
            if self.env.object(id)?.class_id() != 114
                || self.env.script_name(id)? != "DynamicSpriteHolder"
            {
                continue;
            }
            let row = self.env.tree(id)?;
            for sprite in row["_sprites"]
                .as_array()
                .context("Dynamic sprite collection missing")?
            {
                let guid = sprite["guid"]
                    .as_str()
                    .context("Dynamic sprite has no key")?;
                let target = self
                    .env
                    .resolve(id, &sprite["sprite"])?
                    .context("Dynamic sprite is unbound")?;
                self.dynamic
                    .insert((holder.to_owned(), guid.to_owned()), target);
            }
            let id = *self
                .dynamic
                .get(&key)
                .context("Dynamic sprite not in its holder")?;
            return self.sprite(id);
        }
        anyhow::bail!("Dynamic sprite holder has no collection: {holder}")
    }
    fn flow(&mut self, owner: ObjectId, pointer: &Value) -> Result<Option<Value>> {
        let Some(id) = self.env.resolve(owner, pointer)? else {
            return Ok(None);
        };
        if let Some(value) = self.flows.get(&id) {
            return Ok(Some(value.clone()));
        }
        let material = self.env.tree(id)?;
        let shader = self
            .env
            .resolve(id, &material["m_Shader"])?
            .context("UI material shader missing")?;
        let form = self.env.field(shader, "m_ParsedForm")?;
        if form["m_Name"].as_str() != Some("Torappu/UI/FlowLine") {
            return Ok(None);
        }
        let saved = &material["m_SavedProperties"];
        let mut values = serde_json::Map::new();
        for property in form["m_PropInfo"]["m_Props"]
            .as_array()
            .context("FlowLine properties missing")?
        {
            let name = property["m_Name"]
                .as_str()
                .context("FlowLine property name missing")?;
            match property["m_Type"].as_i64() {
                Some(0 | 1) => {
                    values.insert(
                        name.into(),
                        json!((0..4)
                            .map(|i| property[format!("m_DefValue[{i}]")].clone())
                            .collect::<Vec<_>>()),
                    );
                }
                Some(2 | 3) => {
                    values.insert(name.into(), property["m_DefValue[0]"].clone());
                }
                _ => {}
            }
        }
        values.extend(crate::materials::map(&saved["m_Floats"])?);
        for (key, color) in crate::materials::map(&saved["m_Colors"])? {
            values.insert(key, json!([color["r"], color["g"], color["b"], color["a"]]));
        }
        let mut textures = BTreeMap::new();
        for (key, slot) in crate::materials::map(&saved["m_TexEnvs"])? {
            if !matches!(key.as_str(), "_BaseTex" | "_MaskTex") {
                continue;
            }
            values.insert(
                format!("{key}_ST"),
                json!([
                    slot["m_Scale"]["x"],
                    slot["m_Scale"]["y"],
                    slot["m_Offset"]["x"],
                    slot["m_Offset"]["y"]
                ]),
            );
            if let Some(texture) = self.env.resolve(id, &slot["m_Texture"])? {
                textures.insert(key,json!({"image":self.store.image(&media::texture(self.env,texture)?)?,"settings":self.env.field(texture,"m_TextureSettings")?}));
            }
        }
        let value = json!({"values":values,"textures":textures});
        self.flows.insert(id, value.clone());
        Ok(Some(value))
    }
    fn sprite(&mut self, id: ObjectId) -> Result<Value> {
        if let Some(value) = self.sprites.get(&id) {
            return Ok(value.clone());
        }
        let (pixels, sprite) = media::sprite(self.env, id)?;
        let value = json!({"image":self.store.image(&pixels)?,"sprite":media::sprite_metadata(&sprite),"border":[sprite.border.x,sprite.border.y,sprite.border.z,sprite.border.w]});
        self.sprites.insert(id, value.clone());
        Ok(value)
    }
    fn atlas(&mut self, owner: ObjectId, row: &Value) -> Result<Value> {
        let id = self
            .env
            .resolve(owner, &row["_initAtlas"])?
            .context("Native atlas missing")?;
        if !self.atlases.contains_key(&id) {
            let data = self.env.tree(id)?;
            let mut textures = BTreeMap::new();
            for slot in data["_atlases"].as_array().context("Invalid UI atlas")? {
                let texture = self
                    .env
                    .resolve(id, &slot["texture"])?
                    .context("Atlas texture missing")?;
                let mut pixels = media::texture(self.env, texture)?;
                if let Some(alpha) = self.env.resolve(id, &slot["alpha"])? {
                    let mask = media::texture(self.env, alpha)?;
                    ensure!(
                        mask.dimensions() == pixels.dimensions(),
                        "UI atlas alpha dimensions changed"
                    );
                    let alpha_only = mask.pixels().all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0);
                    for (p, a) in pixels.pixels_mut().zip(mask.pixels()) {
                        p[3] = if alpha_only { a[3] } else { a[0] };
                    }
                }
                textures.insert(
                    slot["index"].as_i64().context("Atlas index missing")?,
                    pixels,
                );
            }
            let mut sprites = BTreeMap::new();
            for sprite in data["_sprites"]
                .as_array()
                .context("Atlas sprites missing")?
            {
                let image = &textures[&sprite["atlas"].as_i64().context("Sprite atlas missing")?];
                let r = &sprite["rect"];
                let n = |key: &str| -> Result<u32> {
                    Ok(u32::try_from(
                        r[key].as_u64().context("Invalid atlas rectangle")?,
                    )?)
                };
                let (x, y, w, h) = (n("x")?, n("y")?, n("w")?, n("h")?);
                ensure!(
                    x + w <= image.width() && y + h <= image.height(),
                    "Atlas sprite outside image"
                );
                let mut pixels =
                    image::imageops::crop_imm(image, x, image.height() - y - h, w, h).to_image();
                if sprite["rotate"].as_i64() == Some(1) {
                    pixels = image::imageops::rotate270(&pixels);
                }
                let (w, h) = pixels.dimensions();
                let value = json!({"image":self.store.image(&pixels)?,"sprite":{"rect":{"width":w,"height":h},"textureRect":{"width":w,"height":h},"textureRectOffset":{"x":0,"y":0},"pivot":{"x":0.5,"y":0.5}},"name":sprite["name"]});
                sprites.insert(
                    sprite["guid"]
                        .as_str()
                        .context("Atlas sprite identity missing")?
                        .to_owned(),
                    value,
                );
            }
            self.atlases.insert(id, sprites);
        }
        self.atlases[&id]
            .get(
                row["_initSpriteId"]
                    .as_str()
                    .context("Atlas binding missing")?,
            )
            .cloned()
            .context("Native atlas sprite absent")
    }
}

fn export_prefab(
    env: &Unity,
    graphics: &mut Graphics<'_>,
    root: &str,
    size: Option<[f64; 2]>,
    fonts: &mut BTreeSet<String>,
    animation_names: &mut BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<Value> {
    crate::error::checkpoint(cancel)?;
    let prefab = Prefab::new(env, root, size)?;
    let mut nodes = BTreeMap::new();
    let mut settings = serde_json::Map::new();
    for &go in prefab.by_object.keys() {
        let path = prefab.layout_path(go)?;
        if path != root && !path.starts_with(&format!("{root}/")) {
            continue;
        }
        let transform = &prefab.transforms[&prefab.by_object[&go]];
        let mut node = json!({"rect":prefab.rect_object(go)?,"active":prefab.objects[&go].active,"scale":transform.scale,"anchorMin":transform.anchor_min,"anchorMax":transform.anchor_max,"pivot":transform.pivot,"position":transform.position,"size":transform.size,"rotation":transform.rotation});
        let mut node_settings = serde_json::Map::new();
        let mut bindings = serde_json::Map::new();
        let mut dimensions = serde_json::Map::new();
        let mut animation_bindings = serde_json::Map::new();
        let mut dynamic_sprite = None;
        for c in &prefab.objects[&go].components {
            let Some(id) = c.component.resolve(env, go)? else {
                continue;
            };
            if env.object(id)?.class_id() == 225 {
                node["alpha"] = env.field(id, "m_Alpha")?;
                continue;
            }
            if env.object(id)?.class_id() != 114 {
                continue;
            }
            let name = env.script_name(id)?;
            let row = env.tree(id)?;
            if row.get("m_DecelerationRate").is_some() {
                node["scroll"] = json!({
                    "inertia":row["m_Inertia"],
                    "decelerationRate":row["m_DecelerationRate"],
                    "elasticity":row["m_Elasticity"],
                    "movement":row["m_MovementType"],
                    "sensitivity":row["m_ScrollSensitivity"]
                });
            }
            if matches!(
                name.as_str(),
                "HorizontalLayoutGroup" | "VerticalLayoutGroup"
            ) {
                node["layout"] =
                    json!({"axis":if name=="HorizontalLayoutGroup"{0}else{1},"fields":row});
            }
            if name == "ContentSizeFitter" {
                node["fit"] = json!([row["m_HorizontalFit"], row["m_VerticalFit"]]);
            }
            if name == "GridLayoutGroup" {
                node["grid"] = json!({"cell":row["m_CellSize"],"spacing":row["m_Spacing"],"alignment":row["m_ChildAlignment"],"padding":row["m_Padding"]});
            }
            if name == "LayoutElement" {
                node["layoutElement"] = row.clone();
            }
            let padding = row.get("_padding").or_else(|| row.get("m_Padding"));
            if let Some(padding) = padding {
                for side in ["Left", "Right", "Top", "Bottom"] {
                    if let Some(value) = padding
                        .get(format!("m_{side}"))
                        .or_else(|| padding.get(side.to_lowercase()))
                    {
                        node_settings.insert(format!("padding{side}"), value.clone());
                    }
                }
            }
            if let Some(spacing) = row.get("m_Spacing").filter(|v| v.is_number()) {
                node_settings.insert("spacing".into(), spacing.clone());
            }
            for (key, value) in row.as_object().context("Invalid native UI component")? {
                if !key.starts_with('_') {
                    continue;
                }
                if value.is_number() || value.is_boolean() || value.is_string() {
                    node_settings.insert(key.trim_start_matches('_').into(), value.clone());
                }
                if let Some(name) = value
                    .get("animationName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if let Some(wrapper) = value
                        .get("animationWrapper")
                        .map(|pointer| env.resolve(id, pointer))
                        .transpose()?
                        .flatten()
                    {
                        if let Some(go) =
                            env.resolve(wrapper, &env.tree(wrapper)?["m_GameObject"])?
                        {
                            let animation_path = prefab.path(go)?;
                            let Some(relative) = animation_path.strip_prefix(root) else {
                                continue;
                            };
                            let relative = relative.trim_start_matches('/');
                            animation_names.insert(name.to_owned());
                            animation_bindings.insert(
                                key.trim_start_matches('_').into(),
                                json!({"name":name,"path":relative}),
                            );
                        }
                    }
                }
                if value.get("x").is_some_and(Value::is_number)
                    && value.get("y").is_some_and(Value::is_number)
                {
                    dimensions.insert(key.trim_start_matches('_').into(), value.clone());
                }
                if value.get("m_FileID").is_some() {
                    if let Ok(Some(target)) = env.resolve(id, value) {
                        let target_go = prefab
                            .transforms
                            .get(&target)
                            .and_then(|t| t.game_object.resolve(env, target).ok().flatten())
                            .or_else(|| prefab.objects.contains_key(&target).then_some(target))
                            .or_else(|| {
                                env.tree(target).ok().and_then(|v| {
                                    env.resolve(target, &v["m_GameObject"]).ok().flatten()
                                })
                            });
                        if let Some(target_go) = target_go {
                            let target_path = prefab.layout_path(target_go)?;
                            if let Some(relative) = target_path.strip_prefix(root) {
                                bindings.insert(
                                    key.trim_start_matches('_').into(),
                                    relative.trim_start_matches('/').into(),
                                );
                            }
                        }
                    }
                }
            }
            if name == "DynamicSpriteLoader" {
                dynamic_sprite = Some(row["_bakeInfo"].clone());
            }
            if name == "Image" {
                node["color"] = row["m_Color"].clone();
                node["imageType"] = row["m_Type"].clone();
                node["preserveAspect"] = row["m_PreserveAspect"].clone();
                if let Some(sprite) = env.resolve(id, &row["m_Sprite"])? {
                    node["graphic"] = graphics.sprite(sprite)?;
                } else {
                    node["solid"] = true.into();
                }
                if let Some(flow) = graphics.flow(id, &row["m_Material"])? {
                    node["flow"] = flow;
                }
            } else if name == "UIAtlasImage" {
                node["color"] = row["m_Color"].clone();
                node["graphic"] = graphics.atlas(id, &row)?;
                node["slice"] = row["_sliceVec"].clone();
            } else if name == "Text" {
                node["text"] = json!({"value":row["m_InputText"],"id":row["m_TextId"],"size":row["m_FontData"]["m_FontSize"],"alignment":row["m_FontData"]["m_Alignment"],"color":row["m_Color"],"lineSpacing":row["m_FontData"]["m_LineSpacing"],"bestFit":row["m_FontData"]["m_BestFit"],"minSize":row["m_FontData"]["m_MinSize"],"maxSize":row["m_FontData"]["m_MaxSize"]});
            } else if name == "DynFontLoader" {
                if let Some(font) = row["_fontName"].as_str().filter(|s| !s.is_empty()) {
                    fonts.insert(font.to_owned());
                    node["font"] = font.into();
                }
            } else if name == "CanvasGroup" {
                node["alpha"] = row["m_Alpha"].clone();
            } else if name == "UIGradientGraphic" {
                node["gradient"] =
                    json!({"points":row["_colorPoints"],"direction":row["_tapeDirection"]});
            }
            if path == root {
                for (key, value) in row.as_object().context("Invalid native UI component")? {
                    if key.starts_with('_')
                        && (value.is_number() || value.is_boolean() || value.is_string())
                    {
                        settings.insert(key.trim_start_matches('_').into(), value.clone());
                    }
                }
            }
        }
        if let Some(bake) = dynamic_sprite {
            node["graphic"] = graphics.dynamic(&bake)?;
            node.as_object_mut().unwrap().remove("solid");
        }
        let mut order = Vec::new();
        let mut id = prefab.by_object[&go];
        while id != prefab.by_object[&prefab.root] {
            let Some(parent) = prefab.transforms[&id].father.resolve(env, id)? else {
                break;
            };
            let index = prefab.transforms[&parent]
                .children
                .iter()
                .position(|p| p.resolve(env, parent).ok().flatten() == Some(id))
                .unwrap_or(0);
            order.push(index);
            id = parent;
        }
        order.reverse();
        node["order"] = json!(order);
        if path == root {
            settings.extend(node_settings.clone());
        }
        node["settings"] = node_settings.into();
        node["bindings"] = bindings.into();
        node["dimensions"] = dimensions.into();
        node["animations"] = animation_bindings.into();
        nodes.insert(
            path.strip_prefix(root)
                .unwrap_or(&path)
                .trim_start_matches('/')
                .to_owned(),
            node,
        );
    }
    Ok(json!({"size":prefab.size,"settings":settings,"nodes":nodes}))
}

fn animations(env: &Unity, names: &BTreeSet<String>) -> Result<BTreeMap<String, Value>> {
    let mut animations = BTreeMap::new();
    for object in env.studio.objects().filter(|o| o.class_id() == 74) {
        if let Some(name) = object.name().filter(|n| {
            names.contains(*n)
                || matches!(
                    *n,
                    "stage_mix_story_overall_sort_mode_switch"
                        | "stage_mix_story_retro_line_item_position"
                        | "stage_mix_story_storyline_select"
                        | "stage_mix_story_storylines_select"
                        | "stage_mix_story_storyline_item_focus"
                )
        }) {
            let id = ObjectId {
                file: object.file_index(),
                path: object.path_id(),
            };
            let tracks = crate::stamp::tracks(&env.tree(id)?)?;
            let length = tracks
                .iter()
                .flat_map(|t| &t.keys)
                .filter_map(|k| k["time"].as_f64())
                .fold(0.0, f64::max);
            animations.insert(name.to_owned(), json!({"tracks":tracks,"length":length}));
        }
    }
    Ok(animations)
}

pub fn custom(
    inputs: &[(String, PathBuf)],
    store: &MediaStore,
    cancel: CancellationToken,
) -> Result<Value> {
    let env = Unity::open_named(inputs, cancel.clone())?;
    let mut graphics = Graphics {
        env: &env,
        store,
        sprites: BTreeMap::new(),
        atlases: BTreeMap::new(),
        flows: BTreeMap::new(),
        dynamic: BTreeMap::new(),
    };
    let mut fonts = BTreeSet::new();
    let mut names = BTreeSet::new();
    let prefab = export_prefab(
        &env,
        &mut graphics,
        "custom_item_info",
        None,
        &mut fonts,
        &mut names,
        &cancel,
    )?;
    Ok(json!({"prefab":prefab,"fontNames":fonts,"animations":animations(&env, &names)?}))
}

pub fn prepare(
    inputs: &[(String, PathBuf)],
    store: &MediaStore,
    source: &crate::source::Source,
    cancel: CancellationToken,
) -> Result<Value> {
    let env = Unity::open_named(inputs, cancel.clone())?;
    let mut graphics = Graphics {
        env: &env,
        store,
        sprites: BTreeMap::new(),
        atlases: BTreeMap::new(),
        flows: BTreeMap::new(),
        dynamic: BTreeMap::new(),
    };
    let mut prefabs = BTreeMap::new();
    let mut fonts = BTreeSet::new();
    let mut animation_names = BTreeSet::new();
    for &(root, size) in ROOTS {
        prefabs.insert(
            root,
            export_prefab(
                &env,
                &mut graphics,
                root,
                size,
                &mut fonts,
                &mut animation_names,
                &cancel,
            )?,
        );
    }
    let animations = animations(&env, &animation_names)?;
    let prefab = Prefab::new(&env, "stage_mix_story_overall_state", Some([1280.0, 720.0]))?;
    let mut decorations = Vec::new();
    for name in ["uiparticle_fx_bkg", "uiparticle_fx_star"] {
        let path =
            format!("stage_mix_story_overall_state/content/layer_bkg/image_bkg/group_bkg/{name}");
        let root = *prefab
            .paths
            .get(&path)
            .context("Catalog background effect missing")?;
        decorations.push(crate::animated_ui::catalog_particles(
            &env,
            source,
            store,
            "ui/[uc]mixstory.ab",
            root,
        )?);
    }
    let gallery = Prefab::new(&env, "cg_gallery_collection_state", Some([1280.0, 720.0]))?;
    let mut gallery_decorations = Vec::new();
    for path in [
        "container_panel/panel_bg/group_color/up_mask/ui_particle_color",
        "container_panel/panel_bg/ui_particle_dust",
        "container_panel/panel_ui/panel_chapter_title/bkg_fx_line",
    ] {
        let root = gallery.paths[&format!("cg_gallery_collection_state/{path}")];
        gallery_decorations.push(
            crate::animated_ui::catalog_particles(&env, source, store, "ui/[uc]cggallery.ab", root)
                .with_context(|| format!("Gallery effect: {path}"))?,
        );
    }
    let detail = Prefab::new(&env, "stage_mix_story_brief_state", Some([1280.0, 720.0]))?;
    let mut detail_effects = Vec::new();
    for name in ["fx_wipe_in", "fx_wipe"] {
        let root = detail.paths[&format!("stage_mix_story_brief_state/content/layer_bkg/{name}")];
        detail_effects.push(crate::animated_ui::catalog_particles(
            &env,
            source,
            store,
            "ui/[uc]mixstory.ab",
            root,
        )?);
    }
    let background =
        detail.paths["stage_mix_story_brief_state/content/layer_bkg/bkg_pivot_ctrl/image_bkg"];
    let detail_background = crate::animated_ui::catalog_particles(
        &env,
        source,
        store,
        "ui/[uc]mixstory.ab",
        background,
    )?;
    Ok(
        json!({"prefabs":prefabs,"fontNames":fonts,"animations":animations,"decorations":decorations,"galleryDecorations":gallery_decorations,"detailEffects":detail_effects,"detailBackground":detail_background}),
    )
}
