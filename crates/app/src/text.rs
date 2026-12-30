use std::collections::BTreeMap;

use cosmic_text::fontdb;
use cosmic_text::{
    Align, Attrs, Buffer, Color, Fallback, Family, FontSystem, Metrics, Shaping, SwashCache,
};
use engine::Assets;
use unicode_script::Script;

/// An image of text drawn in white.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub(crate) struct Fonts {
    system: FontSystem,
    cache: SwashCache,
    /// A font file and the name of the family inside it.
    families: BTreeMap<String, Option<String>>,
}

impl Fonts {
    pub fn new() -> Self {
        Self { system: system_fonts(), cache: SwashCache::new(), families: BTreeMap::new() }
    }

    /// Returns the reason if it cannot be read.
    pub fn load(&mut self, assets: &Assets, path: &str) -> Result<(), String> {
        if self.families.contains_key(path) {
            return Ok(());
        }
        let result = assets.read(path).map_err(|error| error.to_string()).and_then(|bytes| {
            let db = self.system.db_mut();
            let source = cosmic_text::fontdb::Source::Binary(std::sync::Arc::new(bytes));
            let id = *db.load_font_source(source).first().ok_or("cannot be read as a font")?;
            let face = db.face(id).ok_or("cannot be read as a font")?;
            Ok(face.families.first().map(|(name, _)| name.clone()))
        });
        self.families.insert(path.into(), result.as_ref().ok().cloned().flatten());
        result.map(|_: Option<String>| ())
    }

    /// Draws centered text. Lines wider than `wrap` are wrapped.
    pub fn draw(
        &mut self,
        text: &str,
        font: Option<&str>,
        size: f32,
        wrap: Option<f32>,
    ) -> Picture {
        let family = font.and_then(|font| self.families.get(font).cloned().flatten());
        let attrs = Attrs::new().family(family.as_deref().map_or(Family::SansSerif, Family::Name));
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, size * 1.25));
        buffer.set_size(wrap, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        let width = buffer.layout_runs().map(|run| run.line_w).fold(1.0, f32::max).ceil();
        buffer.set_size(Some(width), None);
        for line in &mut buffer.lines {
            line.set_align(Some(Align::Center));
        }
        buffer.shape_until_scroll(&mut self.system, false);

        // Glyphs may extend slightly outside the line box.
        let margin = (size * 0.25).ceil() as i32;
        let lines = buffer.layout_runs().count().max(1) as f32;
        let picture_width = (width as i32 + margin * 2).clamp(1, 4096);
        let picture_height = ((lines * size * 1.25).ceil() as i32 + margin * 2).clamp(1, 4096);
        let mut pixels = [255, 255, 255, 0].repeat((picture_width * picture_height) as usize);
        let white = Color::rgb(255, 255, 255);
        buffer.draw(&mut self.system, &mut self.cache, white, |x, y, w, h, color| {
            for y in y + margin..y + margin + h as i32 {
                for x in x + margin..x + margin + w as i32 {
                    if (0..picture_width).contains(&x) && (0..picture_height).contains(&y) {
                        let at = ((y * picture_width + x) * 4) as usize;
                        if color.a() > pixels[at + 3] {
                            pixels[at..at + 4].copy_from_slice(&color.as_rgba());
                        }
                    }
                }
            }
        });
        Picture { width: picture_width as u32, height: picture_height as u32, pixels }
    }
}

/// On iOS and Android, spells out where the OS fonts are and which one to use for Japanese.
fn system_fonts() -> FontSystem {
    let (dirs, sans): (&[&str], _) = if cfg!(target_os = "ios") {
        (&["/System/Library/Fonts"], "Hiragino Sans")
    } else if cfg!(target_os = "android") {
        (&["/system/fonts"], "Roboto")
    } else {
        return FontSystem::new();
    };
    // In the simulator, the OS files are in a different place.
    let root = std::env::var("IPHONE_SIMULATOR_ROOT").unwrap_or_default();
    let mut db = fontdb::Database::new();
    dirs.iter().for_each(|dir| db.load_fonts_dir(format!("{root}{dir}")));
    db.set_sans_serif_family(sans);
    FontSystem::new_with_locale_and_db_and_fallback("ja".into(), db, MobileFallback)
}

struct MobileFallback;

impl Fallback for MobileFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &["Hiragino Sans", "Noto Sans CJK JP", "Apple Symbols", "Noto Sans Symbols"]
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn script_fallback(&self, _: Script, _: &str) -> &[&'static str] {
        &["Hiragino Sans", "Noto Sans CJK JP"]
    }
}
