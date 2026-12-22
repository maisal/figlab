//! The only adapter to the font stack (ADR 0010).
use figlab_draw::{Font, Glyph, GlyphRun, PathCommand, TextData};
use harfrust::{Buffer, Direction, ShaperFont, font::Blob};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag, string::StringId};
use std::collections::{BTreeMap, btree_map::Entry};

/// A failure while measuring a label or building its outlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    /// The supplied bytes could not be read as the bundled face.
    InvalidFont,
    /// Size or scaled metrics are outside the positive finite range.
    InvalidSize,
    /// Shaping failed or text offsets could not be represented.
    Shaping,
    /// A glyph could not be drawn.
    Outline(u32),
}

impl std::fmt::Display for TextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFont => f.write_str("cannot read Arimo Regular"),
            Self::InvalidSize => f.write_str("invalid text size"),
            Self::Shaping => f.write_str("cannot shape the label"),
            Self::Outline(id) => write!(f, "cannot draw glyph {id}"),
        }
    }
}

impl std::error::Error for TextError {}

/// Loaded Arimo Regular. Keep one shaper across labels and redraws.
pub struct TextShaper {
    data: Blob,
    font: harfrust::Font,
    ascent: f64,
    descent: f64,
}

impl TextShaper {
    /// Native builds embed the exact file that the browser fetches separately.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bundled() -> Result<Self, TextError> {
        Self::load(Blob::Static(include_bytes!(
            "../../../web/public/fonts/Arimo-Regular.ttf"
        )))
    }

    /// Take ownership of the bundled Arimo Regular bytes from the browser.
    pub fn from_arimo(bytes: Vec<u8>) -> Result<Self, TextError> {
        Self::load(bytes.into())
    }

    fn load(data: Blob) -> Result<Self, TextError> {
        let face = FontRef::new(&data).map_err(|_| TextError::InvalidFont)?;
        // Check the face name and reject variable fonts. The build supplies
        // the matching font bytes (docs/fonts.md).
        if face.table_data(Tag::new(b"fvar")).is_some()
            || !face
                .localized_strings(StringId::POSTSCRIPT_NAME)
                .any(|name| name.chars().eq("Arimo-Regular".chars()))
        {
            return Err(TextError::InvalidFont);
        }
        let metrics = face.metrics(Size::unscaled(), LocationRef::default());
        let font = harfrust::Font::new(data.clone(), 0).ok_or(TextError::InvalidFont)?;
        if metrics.units_per_em == 0 || font.units_per_em() != metrics.units_per_em {
            return Err(TextError::InvalidFont);
        }
        Ok(Self {
            data,
            font,
            ascent: f64::from(metrics.ascent),
            descent: -f64::from(metrics.descent),
        })
    }

    /// Shape a single left-to-right label at the origin. Layout can move
    /// and rotate the resulting run without remeasuring it.
    pub fn shape(&self, text: &str, size_pt: f64) -> Result<GlyphRun, TextError> {
        let scale = size_pt / f64::from(self.font.units_per_em());
        if !scale.is_finite() || scale <= 0.0 {
            return Err(TextError::InvalidSize);
        }
        let text_len = u32::try_from(text.len()).map_err(|_| TextError::Shaping)?;
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.set_direction(Direction::LeftToRight);
        buffer.guess_segment_properties();
        harfrust::shape(
            &ShaperFont::new(&self.font),
            &mut buffer,
            Default::default(),
        )
        .map_err(|_| TextError::Shaping)?;
        if !buffer.allocation_successful() {
            return Err(TextError::Shaping);
        }

        // Keep advances in integer font units until each final conversion.
        // Font y points up. The page y coordinate increases downwards.
        let mut glyphs = Vec::with_capacity(buffer.glyph_infos().len());
        let (mut x, mut y) = (0i64, 0i64);
        for (info, pos) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
            let x_pt = (x + i64::from(pos.x_offset)) as f64 * scale;
            let y_pt = -(y + i64::from(pos.y_offset)) as f64 * scale;
            if !x_pt.is_finite() || !y_pt.is_finite() {
                return Err(TextError::InvalidSize);
            }
            glyphs.push(Glyph {
                id: info.glyph_id,
                cluster: info.cluster..text_len,
                x_pt,
                y_pt,
            });
            x += i64::from(pos.x_advance);
            y += i64::from(pos.y_advance);
        }

        // A cluster ends at the next distinct start, even if several glyphs
        // share the same original characters.
        let mut end = text_len;
        for group in glyphs
            .chunk_by_mut(|a, b| a.cluster.start == b.cluster.start)
            .rev()
        {
            let start = group[0].cluster.start;
            if start >= end || !text.is_char_boundary(start as usize) {
                return Err(TextError::Shaping);
            }
            for glyph in group {
                glyph.cluster.end = end;
            }
            end = start;
        }
        let width_pt = x as f64 * scale;
        let ascent_pt = self.ascent * scale;
        let descent_pt = self.descent * scale;
        if ![width_pt, ascent_pt, descent_pt]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(TextError::InvalidSize);
        }
        Ok(GlyphRun {
            font: Font::ArimoRegular,
            size_pt,
            x_pt: 0.0,
            y_pt: 0.0,
            rotation_deg: 0.0,
            width_pt,
            ascent_pt,
            descent_pt,
            text: text.to_owned(),
            glyphs,
        })
    }

    /// Extract each distinct outline once for the entire figure.
    pub fn draw_data(&self, runs: Vec<GlyphRun>) -> Result<TextData, TextError> {
        let face = FontRef::new(&self.data).map_err(|_| TextError::InvalidFont)?;
        let font_outlines = face.outline_glyphs();
        let mut outlines = BTreeMap::new();
        for glyph in runs.iter().flat_map(|run| &run.glyphs) {
            if let Entry::Vacant(entry) = outlines.entry(glyph.id) {
                let outline = font_outlines
                    .get(GlyphId::new(glyph.id))
                    .ok_or(TextError::Outline(glyph.id))?;
                let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
                let mut pen = Pen(Vec::new());
                outline
                    .draw(settings, &mut pen)
                    .map_err(|_| TextError::Outline(glyph.id))?;
                entry.insert(pen.0);
            }
        }
        Ok(TextData {
            units_per_em: self.font.units_per_em(),
            outlines,
            runs,
        })
    }
}

struct Pen(Vec<PathCommand>);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(PathCommand::Move([x, y]));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(PathCommand::Line([x, y]));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.push(PathCommand::Quad([cx, cy, x, y]));
    }
    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        self.0.push(PathCommand::Cubic([cx, cy, dx, dy, x, y]));
    }
    fn close(&mut self) {
        self.0.push(PathCommand::Close);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn bundled_face_is_static_regular_without_hinting() {
        let shaper = TextShaper::bundled().unwrap();
        let face = FontRef::new(&shaper.data).unwrap();
        assert!(
            face.localized_strings(StringId::POSTSCRIPT_NAME)
                .any(|name| name.to_string() == "Arimo-Regular")
        );
        for tag in [b"fvar", b"fpgm", b"prep", b"cvt "] {
            assert!(face.table_data(Tag::new(tag)).is_none());
        }
        assert!(
            face.outline_glyphs()
                .iter()
                .all(|(_, glyph)| glyph.has_hinting() == Some(false))
        );
    }

    #[test]
    fn advances_include_kerning_and_scale_with_font_size() {
        let shaper = TextShaper::bundled().unwrap();
        let av = shaper.shape("AV", 8.0).unwrap();
        assert_eq!(av.glyphs[1].x_pt, 1214.0 * 8.0 / 2048.0);
        assert_eq!(av.width_pt, (1214.0 + 1366.0) * 8.0 / 2048.0);
        assert!(av.ascent_pt > 0.0 && av.descent_pt > 0.0);
        assert_eq!(
            shaper.shape("time", 9.0).unwrap().width_pt,
            3869.0 * 9.0 / 2048.0
        );
        assert_eq!(
            shaper.shape("signal", 9.0).unwrap().width_pt,
            5351.0 * 9.0 / 2048.0
        );
        assert_eq!(shaper.shape("0.0", 8.0).unwrap().width_pt, 11.12109375);
        assert_eq!(shaper.shape("−0.0055", 8.0).unwrap().width_pt, 29.140625);
        assert_eq!(shaper.shape("", 8.0).unwrap().width_pt, 0.0);
    }

    #[test]
    fn glyphs_share_utf8_clusters_and_keep_original_text() {
        let shaper = TextShaper::bundled().unwrap();
        let label = "A\u{301}\u{320}B";
        let run = shaper.shape(label, 9.0).unwrap();
        assert_eq!(run.text, label);
        assert_eq!(run.glyphs[0].cluster, 0..5);
        assert_eq!(run.glyphs[1].cluster, 0..5);
        assert_eq!(run.glyphs[2].cluster, 5..6);
        let tick = shaper.shape("−1", 8.0).unwrap();
        assert_eq!(tick.glyphs[0].cluster, 0..3);
        assert_ne!(tick.glyphs[0].id, 0);
        assert_eq!(tick.glyphs[1].cluster, 3..4);
    }

    #[test]
    fn screen_and_export_share_one_outline_per_id_at_any_size() {
        let shaper = TextShaper::bundled().unwrap();
        let tick = shaper.shape("0.0", 8.0).unwrap();
        let label = shaper.shape("00", 9.0).unwrap();
        let data = shaper.draw_data(vec![tick, label]).unwrap();
        assert_eq!(data.units_per_em, 2048);
        assert_eq!(data.outlines.len(), 2);
        assert_eq!(data.runs[0].text, "0.0");
        assert_eq!(data.runs[1].text, "00");
        for run in &data.runs {
            assert_eq!(run.font.family(), "Arimo");
            for glyph in &run.glyphs {
                let path = &data.outlines[&glyph.id];
                assert!(matches!(path.first(), Some(PathCommand::Move(_))));
                assert_eq!(path.last(), Some(&PathCommand::Close));
            }
        }
        let browser = TextShaper::from_arimo(shaper.data.to_vec()).unwrap();
        let same = browser
            .draw_data(vec![
                browser.shape("0.0", 8.0).unwrap(),
                browser.shape("00", 9.0).unwrap(),
            ])
            .unwrap();
        assert_eq!(data.encode().unwrap(), same.encode().unwrap());
    }

    #[test]
    fn space_and_missing_glyph_keep_their_places_with_empty_outlines() {
        let shaper = TextShaper::bundled().unwrap();
        let run = shaper.shape("A ∝B", 9.0).unwrap();
        let data = shaper.draw_data(vec![run]).unwrap();
        let run = &data.runs[0];
        assert_eq!(run.text, "A ∝B");
        let space = &run.glyphs[1];
        let missing = &run.glyphs[2];
        assert_ne!(space.id, 0);
        assert_eq!(missing.id, 0);
        assert_eq!(space.cluster, 1..2);
        assert_eq!(missing.cluster, 2..5);
        assert!(data.outlines[&space.id].is_empty());
        assert!(data.outlines[&missing.id].is_empty());
        assert!(missing.x_pt > space.x_pt);
        assert!(run.glyphs[3].x_pt > missing.x_pt);
    }

    #[test]
    fn invalid_inputs_do_not_emit_partial_draw_data() {
        assert!(matches!(
            TextShaper::from_arimo(vec![]),
            Err(TextError::InvalidFont)
        ));
        let shaper = TextShaper::bundled().unwrap();
        for size in [0.0, -1.0, f64::INFINITY, f64::NAN, f64::MAX] {
            assert_eq!(shaper.shape("time", size), Err(TextError::InvalidSize));
        }
        let mut run = shaper.shape("A", 8.0).unwrap();
        run.glyphs[0].id = u32::MAX;
        assert_eq!(
            shaper.draw_data(vec![run]),
            Err(TextError::Outline(u32::MAX))
        );
    }
}
