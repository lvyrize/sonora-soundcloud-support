//! Letters as filled outlines, so they can turn to follow a curve. Each letter is read from the
//! bundled Inter faces and cut into triangles once; after that a frame only moves its corners.
//! Letters Inter doesn't have, like Japanese, come from an installed font that has them (the one
//! fontconfig names on Linux, one of the system's own on Windows), mapped rather than read so
//! only the pages used take memory. The cache lives with the
//! desktop layer and goes when the layer does.

use std::collections::{HashMap, HashSet};
#[cfg(target_os = "linux")]
use std::process::Command;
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

    /// The weight to ask fontconfig for.
    #[cfg(target_os = "linux")]
    fn fontconfig(self) -> &'static str {
        match self {
            Weight::Regular => "regular",
            Weight::SemiBold => "demibold",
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
    glow: Vec<[f32; 2]>,
}

/// Outline units per em the letters are cut at. The type on the desktop stays under about 40
/// pixels, where this keeps curves within a tenth of a pixel; finer only costs triangles.
const UNITS: f32 = 40.;
/// How wide the halo ring is, in ems; half of it lies under the letter.
const RING: f32 = 0.16;
/// How wide the glow is, a fainter ring past the halo that softens its edge into the wallpaper.
const GLOW: f32 = 0.36;

/// Which part of a letter to paint.
#[derive(Clone, Copy)]
pub enum Part {
    Letter,
    Halo,
    Glow,
}

/// An installed font found for letters Inter lacks.
struct Fallback {
    weight: Weight,
    path: String,
    index: u32,
    data: memmap2::Mmap,
}

pub struct Fonts {
    faces: Vec<(Weight, Face<'static>)>,
    fallbacks: Vec<Fallback>,
    /// Letters no installed font was found for, so fontconfig is asked once each.
    missing: HashSet<(Weight, char)>,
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
            fallbacks: Vec::new(),
            missing: HashSet::new(),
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
        let glyph = Rc::new(match self.face(weight).glyph_index(ch) {
            Some(_) => cut(self.face(weight), ch),
            None => match self.fallback(ch, weight) {
                Some(face) => cut(&face, ch),
                // nothing installed has it: a gap, rather than a box or a question mark
                None => cut(self.face(weight), ch),
            },
        });
        self.glyphs.insert((weight, ch), glyph.clone());
        glyph
    }

    /// An installed face that has `ch`, from those found already or else from fontconfig.
    fn fallback(&mut self, ch: char, weight: Weight) -> Option<Face<'_>> {
        let has = |fallback: &Fallback| {
            fallback.weight == weight
                && Face::parse(&fallback.data, fallback.index)
                    .is_ok_and(|face| face.glyph_index(ch).is_some())
        };
        if let Some(at) = self.fallbacks.iter().position(has) {
            return Face::parse(&self.fallbacks[at].data, self.fallbacks[at].index).ok();
        }
        if self.missing.contains(&(weight, ch)) {
            return None;
        }
        let found = find(ch, weight).and_then(|(path, index)| {
            let known = self
                .fallbacks
                .iter()
                .any(|f| f.weight == weight && f.path == path);
            if known {
                return None;
            }
            let file = std::fs::File::open(&path).ok()?;
            // Safety: font files are only read, and one changing under a running app would at
            // worst draw a wrong letter.
            let data = unsafe { memmap2::Mmap::map(&file) }.ok()?;
            let index = face_for(&data, index, ch);
            Some(Fallback {
                weight,
                path,
                index,
                data,
            })
        });
        match found {
            Some(fallback) if has(&fallback) => {
                self.fallbacks.push(fallback);
                let last = self.fallbacks.last()?;
                Face::parse(&last.data, last.index).ok()
            }
            _ => {
                self.missing.insert((weight, ch));
                None
            }
        }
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
            Part::Glow => &glyph.glow,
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
}

/// Cuts `ch` from `face` into triangles, and its edge into the halo's ring.
fn cut(face: &Face<'_>, ch: char) -> Glyph {
    let upem = face.units_per_em() as f32;
    let id = face.glyph_index(ch);
    let advance = id
        .and_then(|id| face.glyph_hor_advance(id))
        .map_or(0.5, |advance| advance as f32 / upem);
    let cut = |builder: PathBuilder| -> Vec<[f32; 2]> {
        let mut outline = Outline {
            builder,
            scale: UNITS / upem,
            open: false,
        };
        if id
            .and_then(|id| face.outline_glyph(id, &mut outline))
            .is_none()
        {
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
                    .map(|v| {
                        [
                            f32::from(v.xy_position.x) / UNITS,
                            f32::from(v.xy_position.y) / UNITS,
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    Glyph {
        advance,
        triangles: cut(PathBuilder::fill()),
        ring: cut(PathBuilder::stroke(px(RING * UNITS))),
        glow: cut(PathBuilder::stroke(px(GLOW * UNITS))),
    }
}

/// Asks fontconfig for the installed sans face that best covers `ch`: its file and index there.
#[cfg(target_os = "linux")]
fn find(ch: char, weight: Weight) -> Option<(String, u32)> {
    let code = ch as u32;
    let lang = lang(ch).map_or(String::new(), |(lang, _)| format!(":lang={lang}"));
    let pattern = format!(
        "sans-serif:charset={code:x}{lang}:weight={}",
        weight.fontconfig()
    );
    let out = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", &pattern])
        .output()
        .ok()?;
    let out = String::from_utf8(out.stdout).ok()?;
    let mut lines = out.lines();
    let path = lines.next()?.trim().to_owned();
    let index = lines
        .next()
        .and_then(|index| index.trim().parse().ok())
        .unwrap_or(0);
    (!path.is_empty()).then_some((path, index))
}

/// The first of the fonts Windows ships for `ch`'s script that has it: its file, and face 0.
/// Han with kana around it is most likely Japanese; Chinese faces come after the Japanese ones.
#[cfg(windows)]
fn find(ch: char, weight: Weight) -> Option<(String, u32)> {
    let fonts = std::env::var_os("WINDIR")
        .map_or_else(
            || std::path::PathBuf::from(r"C:\Windows"),
            std::path::PathBuf::from,
        )
        .join("Fonts");
    let bold = weight == Weight::SemiBold;
    let files: &[&str] = match (lang(ch).map(|(lang, _)| lang), bold) {
        (Some("ja"), false) => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc", "msyh.ttc"],
        (Some("ja"), true) => &[
            "YuGothB.ttc",
            "meiryob.ttc",
            "YuGothM.ttc",
            "msyhbd.ttc",
            "msyh.ttc",
        ],
        (Some("ko"), false) => &["malgun.ttf"],
        (Some("ko"), true) => &["malgunbd.ttf", "malgun.ttf"],
        (_, false) => &[
            "segoeui.ttf",
            "Nirmala.ttc",
            "Nirmala.ttf",
            "LeelawUI.ttf",
            "seguisym.ttf",
            "msyh.ttc",
            "arial.ttf",
        ],
        (_, true) => &[
            "seguisb.ttf",
            "segoeui.ttf",
            "NirmalaB.ttc",
            "Nirmala.ttc",
            "Nirmala.ttf",
            "LeelaUIb.ttf",
            "LeelawUI.ttf",
            "seguisym.ttf",
            "msyhbd.ttc",
            "msyh.ttc",
            "arial.ttf",
        ],
    };
    files.iter().find_map(|file| {
        let path = fonts.join(file);
        let file = std::fs::File::open(&path).ok()?;
        // Safety: as in `Fonts::fallback`, the file is only read.
        let data = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        let has = Face::parse(&data, 0).is_ok_and(|face| face.glyph_index(ch).is_some());
        has.then(|| (path.to_string_lossy().into_owned(), 0))
    })
}

/// The language `ch` most likely belongs to, and how a font collection names its face for it.
/// Han is shared between languages; on a desktop showing lyrics with kana around it, Japanese.
fn lang(ch: char) -> Option<(&'static str, &'static str)> {
    match ch as u32 {
        0x3000..=0x30ff | 0x31f0..=0x31ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xff00..=0xffef => {
            Some(("ja", " JP"))
        }
        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => Some(("ko", " KR")),
        _ => None,
    }
}

/// In a collection that has a face for each language, like Noto Sans CJK, the one named for
/// `ch`'s language; fontconfig can rank another first, whose Han letters are drawn differently.
fn face_for(data: &[u8], index: u32, ch: char) -> u32 {
    let Some((_, tag)) = lang(ch) else {
        return index;
    };
    let named = |at: u32| {
        Face::parse(data, at).ok().is_some_and(|face| {
            face.glyph_index(ch).is_some()
                && face.names().into_iter().any(|name| {
                    name.name_id == ttf_parser::name_id::FAMILY
                        && name.to_string().is_some_and(|family| family.ends_with(tag))
                })
        })
    };
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    (0..count).find(|at| named(*at)).unwrap_or(index)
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
