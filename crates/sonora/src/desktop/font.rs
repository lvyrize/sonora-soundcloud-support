//! Letters as filled outlines, so they can turn to follow a curve. Each letter is read from the
//! bundled Inter faces and cut into triangles once; after that a frame only moves its corners.
//! The cache lives with the desktop layer and goes when the layer does.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Background, Path, PathBuilder, Pixels, Point, Window, point, px};
use ttf_parser::{Face, OutlineBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    SemiBold,
}

impl Weight {
    fn file(self) -> &'static str {
        match self {
            Weight::Regular => "fonts/Inter-Regular.ttf",
            Weight::SemiBold => "fonts/Inter-SemiBold.ttf",
        }
    }

    const ALL: [Weight; 2] = [Weight::Regular, Weight::SemiBold];
}

/// One letter: how far it advances, its triangles, and the triangles of a ring around its edge
/// for the halo, all in ems with y pointing down.
struct Glyph {
    advance: f32,
    triangles: Vec<[f32; 2]>,
    ring: Vec<[f32; 2]>,
}

/// Outline units per em the letters are cut at. The type on the desktop stays under about 40
/// pixels, where this keeps curves within a tenth of a pixel; finer only costs triangles.
const UNITS: f32 = 40.;
/// How wide the halo ring is, in ems; half of it lies under the letter.
const RING: f32 = 0.16;

/// Which part of a letter to paint.
#[derive(Clone, Copy)]
pub enum Part {
    Letter,
    Halo,
}

pub struct Fonts {
    faces: Vec<(Weight, Face<'static>)>,
    glyphs: HashMap<(Weight, char), Rc<Glyph>>,
}

impl Fonts {
    pub fn new() -> Option<Self> {
        let faces: Vec<_> = Weight::ALL
            .iter()
            .filter_map(|weight| {
                let bytes = crate::assets::font(weight.file())?;
                Some((*weight, Face::parse(bytes, 0).ok()?))
            })
            .collect();
        (faces.len() == Weight::ALL.len()).then(|| Self {
            faces,
            glyphs: HashMap::new(),
        })
    }

    fn face(&self, weight: Weight) -> &Face<'static> {
        &self
            .faces
            .iter()
            .find(|(w, _)| *w == weight)
            .expect("every weight is loaded")
            .1
    }

    fn glyph(&mut self, ch: char, weight: Weight) -> Rc<Glyph> {
        if let Some(glyph) = self.glyphs.get(&(weight, ch)) {
            return glyph.clone();
        }
        let face = self.face(weight);
        let upem = face.units_per_em() as f32;
        let id = face.glyph_index(ch).or_else(|| face.glyph_index('?'));
        let advance = id
            .and_then(|id| face.glyph_hor_advance(id))
            .map_or(0.5, |advance| advance as f32 / upem);
        let cut = |builder: PathBuilder| -> Vec<[f32; 2]> {
            let mut outline = Outline {
                builder,
                scale: UNITS / upem,
                open: false,
            };
            if id.and_then(|id| face.outline_glyph(id, &mut outline)).is_none() {
                return Vec::new();
            }
            if outline.open {
                outline.builder.close();
            }
            outline
                .builder
                .build()
                .map(|path| {
                    path.vertices
                        .iter()
                        .map(|v| [f32::from(v.xy_position.x) / UNITS, f32::from(v.xy_position.y) / UNITS])
                        .collect()
                })
                .unwrap_or_default()
        };
        let triangles = cut(PathBuilder::fill());
        let ring = cut(PathBuilder::stroke(px(RING * UNITS)));
        let glyph = Rc::new(Glyph { advance, triangles, ring });
        self.glyphs.insert((weight, ch), glyph.clone());
        glyph
    }

    /// How far `ch` moves the pen, in ems.
    pub fn advance(&mut self, ch: char, weight: Weight) -> f32 {
        self.glyph(ch, weight).advance
    }

    /// The corners of `ch`'s triangles, three to a triangle, centred on `(x, y)`, turned by
    /// `angle` and `size` units tall, once for each of `copies` (offsets in units). Coordinates
    /// are the layer's own.
    #[allow(clippy::too_many_arguments)]
    pub fn corners(
        &mut self,
        ch: char,
        weight: Weight,
        (x, y, angle): (f32, f32, f32),
        size: f32,
        part: Part,
        copies: &[(f32, f32)],
    ) -> Vec<(f32, f32)> {
        if size < 1. || ch.is_whitespace() {
            return Vec::new();
        }
        let glyph = self.glyph(ch, weight);
        let triangles = match part {
            Part::Letter => &glyph.triangles,
            Part::Halo => &glyph.ring,
        };
        let (sin, cos) = angle.sin_cos();
        let (dx, dy) = (-glyph.advance * size / 2., size * 0.34);
        copies
            .iter()
            .flat_map(|(ox, oy)| {
                triangles.iter().map(move |v| {
                    let (lx, ly) = (dx + v[0] * size, dy + v[1] * size);
                    (x + ox + lx * cos - ly * sin, y + oy + lx * sin + ly * cos)
                })
            })
            .collect()
    }

    /// Paints what [`Self::corners`] gives; `scale` maps the layer's units to the window and
    /// `origin` is the canvas corner.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        window: &mut Window,
        origin: Point<Pixels>,
        scale: f32,
        ch: char,
        weight: Weight,
        place: (f32, f32, f32),
        size: f32,
        part: Part,
        copies: &[(f32, f32)],
        color: gpui::Hsla,
    ) {
        if color.a <= 0.004 {
            return;
        }
        let corners = self.corners(ch, weight, place, size, part, copies);
        let at = |(x, y): &(f32, f32)| point(origin.x + px(x * scale), origin.y + px(y * scale));
        paint_triangles(window, corners.iter().map(at), color);
    }
}

/// Paints a list of triangles, three corners each, in one colour.
pub fn paint_triangles(
    window: &mut Window,
    corners: impl Iterator<Item = Point<Pixels>>,
    color: gpui::Hsla,
) {
    let mut corners = corners.peekable();
    let Some(first) = corners.peek().copied() else {
        return;
    };
    let mut path = Path::new(first);
    let solid = (point(0., 1.), point(0., 1.), point(0., 1.));
    while let (Some(a), Some(b), Some(c)) = (corners.next(), corners.next(), corners.next()) {
        path.push_triangle((a, b, c), solid);
    }
    if path.bounds.size.width > px(0.) || path.bounds.size.height > px(0.) {
        window.paint_path(path, Background::from(color));
    }
}

/// Turns ttf outline calls into a path in outline units with y pointing down.
struct Outline {
    builder: PathBuilder,
    scale: f32,
    open: bool,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(x * self.scale), px(-y * self.scale))
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open {
            self.builder.close();
        }
        let at = self.at(x, y);
        self.builder.move_to(at);
        self.open = true;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let at = self.at(x, y);
        self.builder.line_to(at);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (ctrl, to) = (self.at(x1, y1), self.at(x, y));
        self.builder.curve_to(to, ctrl);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.builder.cubic_bezier_to(to, a, b);
    }
    fn close(&mut self) {
        self.builder.close();
        self.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_stay_light() {
        let mut fonts = Fonts::new().expect("bundled fonts");
        let (mut fill, mut ring) = (0, 0);
        for ch in "the quick brown fox jumps over a lazy dog".chars() {
            let glyph = fonts.glyph(ch, Weight::SemiBold);
            fill += glyph.triangles.len();
            ring += glyph.ring.len();
        }
        println!("corners for a line: letters {fill}, halo {ring}");
        assert!(fill > 0 && ring > 0);
        assert!(fill + ring < 20_000, "a line stays cheap to draw");
    }
}
