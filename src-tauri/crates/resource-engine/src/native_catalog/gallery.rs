use crate::{
    flat::Flat,
    media::{self, MediaStore},
    model::{Index, Route},
    unity::Unity,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
pub struct Part {
    pub key: String,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Picture {
    pub id: String,
    pub direction: i32,
    pub parts: Vec<Part>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Display {
    pub id: String,
    pub name: String,
    pub description: String,
    pub order: i32,
    pub pictures: Vec<Picture>,
    pub story: Option<String>,
}

pub fn parse(f: &Flat<'_>, root: usize) -> Result<BTreeMap<String, Vec<Display>>> {
    let cgs = f.pairs(root, 56)?.into_iter().collect::<BTreeMap<_, _>>();
    let mut galleries: BTreeMap<String, Vec<Display>> = BTreeMap::new();
    for (id, row) in f.pairs(root, 52)? {
        let prefix = match f.scalar(row, 8)? {
            0 => "avg/images/",
            1 => "avg/backgrounds/",
            2 => "avg/items/",
            _ => anyhow::bail!("Unknown gallery image source"),
        };
        let mut pictures = Vec::new();
        for at in f.vector(row, 6)? {
            let len = f.u32(at)? as usize;
            let id = std::str::from_utf8(f.bytes(at + 4, len)?)?.to_owned();
            let cg = *cgs.get(&id).context("Gallery image definition missing")?;
            let direction = f.scalar(cg, 8)?;
            let mut parts = Vec::new();
            for part in f.vector(cg, 10)? {
                parts.push(Part {
                    key: format!("{prefix}{}", f.string(part, 4)?.to_lowercase()),
                    width: u32::try_from(f.scalar(part, 6)?)?,
                    height: u32::try_from(f.scalar(part, 8)?)?,
                });
            }
            if parts.is_empty() {
                parts.push(Part {
                    key: format!("{prefix}{}", id.to_lowercase()),
                    width: 0,
                    height: 0,
                });
            }
            pictures.push(Picture {
                id,
                direction,
                parts,
            });
        }
        galleries
            .entry(f.string(row, 14)?)
            .or_default()
            .push(Display {
                id,
                name: f.string(row, 10)?,
                description: f.string(row, 12)?,
                order: f.scalar(row, 16)?,
                pictures,
                story: f.optional_string(row, 18)?.filter(|id| !id.is_empty()),
            });
    }
    for rows in galleries.values_mut() {
        rows.sort_by_key(|r| r.order);
    }
    Ok(galleries)
}

pub fn route<'a>(index: &'a Index, part: &Part) -> Result<&'a Route> {
    index
        .routes
        .get(&part.key)
        .with_context(|| format!("Gallery image route missing: {}", part.key))
}

pub fn export(
    env: &Unity,
    store: &MediaStore,
    index: &Index,
    picture: &Picture,
) -> Result<media::ImageFile> {
    ensure!(
        (0..=2).contains(&picture.direction),
        "Unsupported gallery composition"
    );
    let mut images = Vec::new();
    for part in &picture.parts {
        let route = route(index, part)?;
        let path = route
            .container
            .as_deref()
            .context("Gallery image container missing")?;
        let ids = env
            .containers
            .get(&path.to_lowercase())
            .context("Gallery image not in bundle")?;
        let pixels = if let Some(&id) = ids
            .iter()
            .find(|&&id| env.object(id).is_ok_and(|o| o.class_id() == 213))
        {
            media::sprite(env, id)?.0
        } else {
            let id = *ids
                .iter()
                .find(|&&id| env.object(id).is_ok_and(|o| o.class_id() == 28))
                .context("Gallery image object missing")?;
            media::texture(env, id)?
        };
        let pixels = if part.width > 0 && part.height > 0 {
            ensure!(
                part.width <= 16384 && part.height <= 16384,
                "Gallery image too large"
            );
            image::imageops::resize(
                &pixels,
                part.width,
                part.height,
                image::imageops::FilterType::Triangle,
            )
        } else {
            pixels
        };
        images.push(pixels);
    }
    ensure!(!images.is_empty(), "Gallery contains no image");
    if images.len() == 1 {
        return store.image(&images[0]);
    }
    let width = if picture.direction == 1 {
        images.iter().map(|i| i.width()).sum()
    } else {
        images.iter().map(|i| i.width()).max().unwrap()
    };
    let height = if picture.direction == 2 {
        images.iter().map(|i| i.height()).sum()
    } else {
        images.iter().map(|i| i.height()).max().unwrap()
    };
    ensure!(
        u64::from(width) * u64::from(height) <= 128 * 1024 * 1024,
        "Gallery composition too large"
    );
    let mut result = image::RgbaImage::new(width, height);
    let (mut x, mut y) = (0, 0);
    for image in images {
        image::imageops::overlay(&mut result, &image, x, y);
        if picture.direction == 1 {
            x += i64::from(image.width());
        } else {
            y += i64::from(image.height());
        }
    }
    store.image(&result)
}
