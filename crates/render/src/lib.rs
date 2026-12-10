use std::{collections::HashMap, path::Path};

use anyhow::{ensure, Context, Result};
use tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, Transform};
use tokotoko_core::rig::{DrawPart, Filter, Image, Rig};

pub struct Atlas {
    parts: HashMap<String, Sprites>,
}

enum Sprites {
    File(Pixmap),
    Variants(HashMap<String, Pixmap>),
}

impl Atlas {
    pub fn load(rig: &Rig, dir: &Path) -> Result<Self> {
        let load = |file: &str| {
            let path = dir.join(file);
            Pixmap::load_png(&path).with_context(|| format!("load {}", path.display()))
        };

        let mut parts = HashMap::with_capacity(rig.parts().len());
        for part in rig.parts() {
            let sprites = match &part.image {
                Image::File(file) => Sprites::File(load(file)?),
                Image::Variants(files) => {
                    let mut variants = HashMap::with_capacity(files.len());
                    for (variant, file) in files {
                        variants.insert(variant.clone(), load(file)?);
                    }
                    Sprites::Variants(variants)
                }
            };
            parts.insert(part.name.clone(), sprites);
        }
        Ok(Self { parts })
    }
}

pub struct Renderer {
    atlas: Atlas,
    pixmap: Pixmap,
    paint: PixmapPaint,
    scale: f32,
}

impl Renderer {
    pub fn new(rig: &Rig, atlas: Atlas) -> Result<Self> {
        let [width, height] = rig.canvas.map(|size| (size * rig.scale).ceil());
        ensure!(
            width.is_finite() && width >= 1.0 && height.is_finite() && height >= 1.0,
            "invalid scaled canvas size"
        );
        let pixmap =
            Pixmap::new(width as u32, height as u32).context("invalid scaled canvas size")?;
        let paint = PixmapPaint {
            quality: match rig.filter {
                Filter::Nearest => FilterQuality::Nearest,
                Filter::Smooth => FilterQuality::Bilinear,
            },
            ..PixmapPaint::default()
        };
        Ok(Self {
            atlas,
            pixmap,
            paint,
            scale: rig.scale,
        })
    }

    pub fn draw(&mut self, parts: &[DrawPart<'_>]) -> &Pixmap {
        self.pixmap.fill(Color::TRANSPARENT);
        for part in parts {
            let sprite = match self.atlas.parts.get(&part.part.name) {
                Some(Sprites::File(sprite)) => Some(sprite),
                Some(Sprites::Variants(variants)) => {
                    part.variant.and_then(|name| variants.get(name))
                }
                None => None,
            };
            let Some(sprite) = sprite else {
                continue;
            };

            let x = part.transform.matrix2.x_axis * self.scale;
            let y = part.transform.matrix2.y_axis * self.scale;
            let origin = part.transform.translation * self.scale;
            let transform = Transform::from_row(x.x, x.y, y.x, y.y, origin.x, origin.y);
            self.pixmap
                .draw_pixmap(0, 0, sprite.as_ref(), &self.paint, transform, None);
        }
        &self.pixmap
    }
}

pub fn copy_rgba(pixmap: &Pixmap) -> Vec<u8> {
    pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect()
}

pub fn copy_bgra_premultiplied(pixmap: &Pixmap) -> Vec<u8> {
    pixmap
        .pixels()
        .iter()
        .flat_map(|color| [color.blue(), color.green(), color.red(), color.alpha()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::PremultipliedColorU8;
    use tokotoko_core::rig::{Facing, PoseState};

    fn setup() -> (Rig, Renderer) {
        let rig = Rig::from_toml(
            r#"
            name = "test"
            canvas = [8, 6]
            origin = [4, 5]
            scale = 2
            filter = "nearest"
            hitbox = [0, 0, 8, 6]

            [[parts]]
            name = "body"
            image = "body.png"
            pivot = [0, 0]
            attach = [3, 1]
            z = 0
            rot = 90
        "#,
        )
        .expect("valid rig");
        let mut sprite = Pixmap::new(2, 1).expect("sprite size");
        sprite.pixels_mut()[1] = PremultipliedColorU8::from_rgba(120, 60, 0, 128).expect("pixel");
        let atlas = Atlas {
            parts: HashMap::from([("body".to_owned(), Sprites::File(sprite))]),
        };
        let renderer = Renderer::new(&rig, atlas).expect("valid canvas");
        (rig, renderer)
    }

    #[test]
    fn transformed_pixel() {
        let (rig, mut renderer) = setup();
        let parts = rig.resolve(&PoseState::default(), Facing::Right);
        let pixmap = renderer.draw(&parts);
        assert_eq!((pixmap.width(), pixmap.height()), (16, 12));
        let index = (4 * 16 + 5) * 4;
        assert_eq!(&pixmap.data()[index..index + 4], &[120, 60, 0, 128]);
        assert_eq!(&copy_rgba(pixmap)[index..index + 4], &[239, 120, 0, 128]);
        assert_eq!(
            &copy_bgra_premultiplied(pixmap)[index..index + 4],
            &[0, 60, 120, 128]
        );
        assert!(renderer.draw(&[]).data().iter().all(|&byte| byte == 0));
    }

    #[test]
    fn mirrored_pixels() {
        let (rig, mut renderer) = setup();
        let pose = PoseState::default();
        let right = renderer.draw(&rig.resolve(&pose, Facing::Right)).clone();
        let left = renderer.draw(&rig.resolve(&pose, Facing::Left));
        for y in 0..right.height() {
            for x in 0..right.width() {
                assert_eq!(right.pixel(x, y), left.pixel(right.width() - 1 - x, y));
            }
        }
    }
}
