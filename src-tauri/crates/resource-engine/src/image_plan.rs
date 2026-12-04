//! Source-backed image recipes. Preparing a scene does not materialize its pixels.
use anyhow::{ensure, Context, Result};
use image::RgbaImage;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone)]
pub struct ImagePlan {
    pub key: String,
    width: u32,
    height: u32,
    render: Arc<dyn Fn() -> Result<RgbaImage> + Send + Sync>,
    pub compressed: Option<crate::media::TextureSource>,
    pub metadata_bytes: usize,
}
impl ImagePlan {
    pub fn new(
        key: &impl Serialize,
        width: u32,
        height: u32,
        render: impl Fn() -> Result<RgbaImage> + Send + Sync + 'static,
    ) -> Result<Self> {
        ensure!(
            width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 64 * 1024 * 1024,
            "Invalid image recipe dimensions"
        );
        Ok(Self {
            key: crate::artifacts::fingerprint(&(crate::RESOURCE_REVISION, key))?,
            width,
            height,
            render: Arc::new(render),
            compressed: None,
            metadata_bytes: serde_json::to_vec(key)?.len() + 256,
        })
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn decode(&self) -> Result<RgbaImage> {
        let image = (self.render)()?;
        ensure!(
            image.dimensions() == self.dimensions(),
            "Image recipe dimensions changed: {}x{} != {}x{}",
            image.width(),
            image.height(),
            self.width,
            self.height
        );
        Ok(image)
    }
    pub fn map(
        &self,
        operation: &impl Serialize,
        width: u32,
        height: u32,
        transform: impl Fn(RgbaImage) -> Result<RgbaImage> + Send + Sync + 'static,
    ) -> Result<Self> {
        let source = self.clone();
        let mut result = Self::new(&(&self.key, operation), width, height, move || {
            transform(source.decode()?)
        })?;
        result.metadata_bytes += self.metadata_bytes;
        Ok(result)
    }
    pub fn black_rgb(&self) -> Result<Self> {
        self.map(&"black-rgb", self.width, self.height, |mut image| {
            for p in image.pixels_mut() {
                p[0] = 0;
                p[1] = 0;
                p[2] = 0;
            }
            Ok(image)
        })
    }
    pub fn channel_mask(&self, channel: usize) -> Result<Self> {
        ensure!(channel < 4, "Invalid mask channel");
        self.map(
            &("channel-mask", channel),
            self.width,
            self.height,
            move |mut image| {
                for p in image.pixels_mut() {
                    let a = p[channel];
                    *p = image::Rgba([a, a, a, 255]);
                }
                Ok(image)
            },
        )
    }
    pub fn with_alpha(&self, alpha: &Self) -> Result<Self> {
        let alpha = alpha.clone();
        let mut plan = self.map(&("split-alpha", &alpha.key), self.width, self.height, {
            let alpha = alpha.clone();
            move |mut image| {
                let mask = alpha.decode()?;
                let mask = if mask.dimensions() != image.dimensions() {
                    crate::media::resize_linear(&mask, image.width(), image.height())?
                } else {
                    mask
                };
                for (p, a) in image.pixels_mut().zip(mask.pixels()) {
                    p[3] = a[0];
                }
                Ok(image)
            }
        })?;
        plan.metadata_bytes += alpha.metadata_bytes;
        Ok(plan)
    }
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Self> {
        ensure!(
            x.checked_add(width).is_some_and(|n| n <= self.width)
                && y.checked_add(height).is_some_and(|n| n <= self.height),
            "Image crop outside source"
        );
        self.map(&("crop", x, y, width, height), width, height, move |i| {
            Ok(image::imageops::crop_imm(&i, x, y, width, height).to_image())
        })
    }
    pub fn with_atlas_alpha(&self, alpha: &Self) -> Result<Self> {
        ensure!(
            self.dimensions() == alpha.dimensions(),
            "Atlas alpha size mismatch"
        );
        let alpha = alpha.clone();
        let mut plan = self.map(&("atlas-alpha", &alpha.key), self.width, self.height, {
            let alpha = alpha.clone();
            move |mut image| {
                let mask = alpha.decode()?;
                let channel = if mask.pixels().all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0) {
                    3
                } else {
                    0
                };
                for (p, a) in image.pixels_mut().zip(mask.pixels()) {
                    p[3] = a[channel];
                }
                Ok(image)
            }
        })?;
        plan.metadata_bytes += alpha.metadata_bytes;
        Ok(plan)
    }
    pub fn rotate270(&self) -> Result<Self> {
        self.map(&"rotate270", self.height, self.width, |i| {
            Ok(image::imageops::rotate270(&i))
        })
    }
    pub fn resize(&self, width: u32, height: u32) -> Result<Self> {
        if (width, height) == self.dimensions() {
            return Ok(self.clone());
        }
        if width <= self.width && height <= self.height {
            if let Some(source) = &self.compressed {
                let source = source.clone();
                let mut plan = Self::new(
                    &(&self.key, "resize-mip-triangle", width, height),
                    width,
                    height,
                    move || {
                        let texture = source.load()?;
                        let level = (0..texture.mip_count)
                            .take_while(|&level| {
                                texture
                                    .mip_dimensions(level)
                                    .is_ok_and(|(w, h)| w >= width && h >= height)
                            })
                            .last()
                            .unwrap_or(0);
                        let decoded = texture.decode_mip_rgba8(
                            level,
                            unity_rs_core::texture::TextureReadLimits::default(),
                        )?;
                        let mut image =
                            RgbaImage::from_raw(decoded.width, decoded.height, decoded.pixels)
                                .context("Invalid thumbnail texture dimensions")?;
                        image::imageops::flip_vertical_in_place(&mut image);
                        Ok(image::imageops::resize(
                            &image,
                            width,
                            height,
                            image::imageops::FilterType::Triangle,
                        ))
                    },
                )?;
                plan.metadata_bytes += self.metadata_bytes;
                return Ok(plan);
            }
        }
        self.map(
            &("resize-triangle", width, height),
            width,
            height,
            move |i| {
                Ok(image::imageops::resize(
                    &i,
                    width,
                    height,
                    image::imageops::FilterType::Triangle,
                ))
            },
        )
    }
    pub fn resize_linear(&self, width: u32, height: u32) -> Result<Self> {
        self.map(&("resize-linear", width, height), width, height, move |i| {
            crate::media::resize_linear(&i, width, height)
        })
    }
    pub fn replace_face(&self, face: &Self, rect: crate::media::Rect) -> Result<Self> {
        let face = face.clone();
        let mut plan = self.map(
            &("replace-face", &face.key, rect),
            self.width,
            self.height,
            {
                let face = face.clone();
                move |i| crate::media::replace_face(&i, &face.decode()?, rect)
            },
        )?;
        plan.metadata_bytes += face.metadata_bytes;
        Ok(plan)
    }
    pub fn canvas(&self, width: u32, height: u32, x: i64, y: i64) -> Result<Self> {
        self.map(&("canvas", width, height, x, y), width, height, move |i| {
            let mut out = RgbaImage::new(width, height);
            image::imageops::replace(&mut out, &i, x, y);
            Ok(out)
        })
    }
    pub fn compose(images: Vec<Self>, direction: i32) -> Result<Self> {
        ensure!(!images.is_empty(), "Empty image composition");
        let width = if direction == 1 {
            images
                .iter()
                .map(Self::width)
                .try_fold(0u32, |a, b| a.checked_add(b))
                .context("Image composition width overflow")?
        } else {
            images.iter().map(Self::width).max().unwrap()
        };
        let height = if direction == 2 {
            images
                .iter()
                .map(Self::height)
                .try_fold(0u32, |a, b| a.checked_add(b))
                .context("Image composition height overflow")?
        } else {
            images.iter().map(Self::height).max().unwrap()
        };
        let mut plan = Self::new(
            &(
                "compose",
                direction,
                images.iter().map(|i| &i.key).collect::<Vec<_>>(),
            ),
            width,
            height,
            {
                let images = images.clone();
                move || {
                    let mut out = RgbaImage::new(width, height);
                    let (mut x, mut y) = (0, 0);
                    for source in &images {
                        let image = source.decode()?;
                        image::imageops::overlay(&mut out, &image, x, y);
                        if direction == 1 {
                            x += i64::from(source.width)
                        } else {
                            y += i64::from(source.height)
                        }
                    }
                    Ok(out)
                }
            },
        )?;
        plan.metadata_bytes += images.iter().map(|i| i.metadata_bytes).sum::<usize>();
        Ok(plan)
    }
}
