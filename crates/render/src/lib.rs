use std::{collections::HashMap, fs, path::Path};

use anyhow::{ensure, Context, Result};
use tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, Transform};
use tokotoko_core::rig::{DrawPart, Filter, Image, Rig};

mod sheet;

pub use sheet::contact_sheet;

pub struct Atlas {
    parts: HashMap<String, Sprites>,
}

enum Sprites {
    File(Pixmap),
    Variants(HashMap<String, Pixmap>),
}

pub fn read_rig(dir: &Path) -> Result<Rig> {
    let path = dir.join("rig.toml");
    let input = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    Rig::from_toml(&input).with_context(|| format!("parse {}", path.display()))
}

impl Atlas {
    pub fn load(rig: &Rig, dir: &Path) -> Result<Self> {
        let (atlas, issues) = Self::load_partial(rig, dir);
        match issues.into_iter().next() {
            Some(error) => Err(error),
            None => Ok(atlas),
        }
    }

    pub fn load_partial(rig: &Rig, dir: &Path) -> (Self, Vec<anyhow::Error>) {
        let mut parts = HashMap::with_capacity(rig.parts().len());
        let mut issues = Vec::new();
        for part in rig.parts() {
            let mut variants = HashMap::new();
            for (variant, file) in part.image.files() {
                let path = dir.join(file);
                match Pixmap::load_png(&path)
                    .with_context(|| format!("part '{}' image {}", part.name, path.display()))
                {
                    Ok(image) => match variant {
                        Some(name) => {
                            variants.insert(name.to_owned(), image);
                        }
                        None => {
                            parts.insert(part.name.clone(), Sprites::File(image));
                        }
                    },
                    Err(error) => issues.push(error),
                }
            }
            if matches!(part.image, Image::Variants(_)) {
                parts.insert(part.name.clone(), Sprites::Variants(variants));
            }
        }
        (Self { parts }, issues)
    }

    pub fn image_size(&self, part: &str, variant: Option<&str>) -> Option<[u32; 2]> {
        let image = self.sprite(part, variant)?;
        Some([image.width(), image.height()])
    }

    fn sprite(&self, part: &str, variant: Option<&str>) -> Option<&Pixmap> {
        match self.parts.get(part)? {
            Sprites::File(image) => Some(image),
            Sprites::Variants(images) => images.get(variant?),
        }
    }
}

pub struct Renderer {
    atlas: Atlas,
    pixmap: Pixmap,
    paint: PixmapPaint,
    scale: [f32; 2],
    offset: [f32; 2],
}

impl Renderer {
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    pub fn pixmap_mut(&mut self) -> &mut Pixmap {
        &mut self.pixmap
    }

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
            scale: [rig.scale; 2],
            offset: [0.0; 2],
        })
    }

    pub fn resize(
        &mut self,
        [width, height]: [u32; 2],
        scale: [f32; 2],
        offset: [f32; 2],
    ) -> Result<()> {
        if [self.pixmap.width(), self.pixmap.height()] != [width, height] {
            self.pixmap = Pixmap::new(width, height).context("invalid scaled canvas size")?;
        }
        self.scale = scale;
        self.offset = offset;
        Ok(())
    }

    pub fn draw(&mut self, parts: &[DrawPart<'_>]) -> &Pixmap {
        self.pixmap.fill(Color::TRANSPARENT);
        for part in parts {
            let Some(sprite) = self.atlas.sprite(&part.part.name, part.variant) else {
                continue;
            };

            let x = part.transform.matrix2.x_axis;
            let y = part.transform.matrix2.y_axis;
            let origin = part.transform.translation;
            let [sx, sy] = self.scale;
            let transform = Transform::from_row(
                x.x * sx,
                x.y * sy,
                y.x * sx,
                y.y * sy,
                origin.x * sx + self.offset[0],
                origin.y * sy + self.offset[1],
            );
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
