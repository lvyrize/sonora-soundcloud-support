//! Draws the desktop lyrics offscreen over a picture, frame by frame, the way the layer would,
//! so they can be looked at without a desktop to show them on. Ignored unless asked for:
//!
//! ```text
//! SONORA_PREVIEW=out/dir SONORA_PREVIEW_BG=wall.rgb cargo test -p sonora preview -- --ignored
//! ```
//!
//! `SONORA_PREVIEW_BG` is raw 960x540 RGB (`magick wall.jpg -resize 960x540^ -gravity center
//! -extent 960x540 rgb:wall.rgb`). Writes `preview.mp4` and a still for every second as PPM,
//! and for any moments listed in `SONORA_PREVIEW_AT` ("8.4,8.6").

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::rc::Rc;

use super::ear::Heard;
use super::font::{Fonts, Weight};
use super::letter;
use super::sides::{H, Mark, Sides};
use super::song::{Line, Song, Word};

const W: usize = 960;
const HT: usize = 540;
const FPS: f32 = 30.;

struct Canvas {
    px: Vec<[f32; 3]>,
}

impl Canvas {
    fn blend(&mut self, x: usize, y: usize, color: [f32; 3], a: f32) {
        let p = &mut self.px[y * W + x];
        for i in 0..3 {
            p[i] = p[i] * (1. - a) + color[i] * a;
        }
    }

    /// Fills a triangle, sampling each pixel nine times for soft edges.
    fn triangle(&mut self, t: [(f32, f32); 3], color: [f32; 3], alpha: f32) {
        let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| {
            (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
        };
        let area = edge(t[0], t[1], t[2]);
        if area.abs() < 1e-6 {
            return;
        }
        let sign = area.signum();
        let xs = t.map(|p| p.0);
        let ys = t.map(|p| p.1);
        let x0 = xs.iter().cloned().fold(f32::MAX, f32::min).floor().max(0.) as usize;
        let x1 = (xs.iter().cloned().fold(f32::MIN, f32::max).ceil() as usize).min(W - 1);
        let y0 = ys.iter().cloned().fold(f32::MAX, f32::min).floor().max(0.) as usize;
        let y1 = (ys.iter().cloned().fold(f32::MIN, f32::max).ceil() as usize).min(HT - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let mut hit = 0;
                for sy in 0..3 {
                    for sx in 0..3 {
                        let p = (
                            x as f32 + (sx as f32 + 0.5) / 3.,
                            y as f32 + (sy as f32 + 0.5) / 3.,
                        );
                        let inside = (0..3).all(|i| edge(t[i], t[(i + 1) % 3], p) * sign >= 0.);
                        hit += inside as u32;
                    }
                }
                if hit > 0 {
                    self.blend(x, y, color, alpha * hit as f32 / 9.);
                }
            }
        }
    }

    /// Fills the ring between `inner` and `outer` around `(cx, cy)`; a dot is a ring with no hole.
    fn ring(&mut self, (cx, cy): (f32, f32), inner: f32, outer: f32, color: [f32; 3], alpha: f32) {
        let x0 = (cx - outer - 1.).max(0.) as usize;
        let x1 = ((cx + outer + 1.) as usize).min(W - 1);
        let y0 = (cy - outer - 1.).max(0.) as usize;
        let y1 = ((cy + outer + 1.) as usize).min(HT - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                let cover = (outer - d + 0.5).clamp(0., 1.) * (d - inner + 0.5).clamp(0., 1.);
                if cover > 0. {
                    self.blend(x, y, color, alpha * cover);
                }
            }
        }
    }
}

fn line(start: f32, end: f32, text: &str, backing: Option<(f32, &str)>) -> Line {
    let spread = |from: f32, to: f32, text: &str| -> Vec<Word> {
        let words: Vec<&str> = text.split(' ').collect();
        let total: f32 = words.iter().map(|w| w.len() as f32 + 1.5).sum();
        let mut at = from;
        words
            .iter()
            .map(|w| {
                let length = (to - from) * (w.len() as f32 + 1.5) / total;
                let word = Word {
                    text: (*w).into(),
                    start: at,
                    end: at + length - 0.02,
                };
                at += length;
                word
            })
            .collect()
    };
    Line {
        start,
        end,
        words: spread(start, end, text),
        background: backing.map_or(Vec::new(), |(at, text)| spread(at, end, text)),
    }
}

/// A made-up song with a verse, a chorus that comes back, a held word, a long break and a
/// second verse: everything the layer does something different for.
fn song() -> Rc<Song> {
    let lines = vec![
        line(6.0, 8.8, "I left the porch light burning for you", None),
        line(9.2, 12.2, "the road is quiet and the night is long", None),
        line(12.6, 15.6, "every car that passes sounds like you", None),
        line(16.0, 18.6, "come home, come home", None),
        line(19.0, 21.6, "before the light goes out", None),
        line(
            22.0,
            24.6,
            "come home, come home",
            Some((22.8, "(come home)")),
        ),
        line(25.0, 27.6, "before the light goes out", None),
        line(28.0, 32.0, "stay", None),
        line(42.0, 44.8, "the radio hums an old song", None),
        line(45.2, 48.0, "you used to sing along", None),
        line(48.4, 51.2, "I still know every word", None),
        line(51.6, 54.2, "come home, come home", None),
        line(54.6, 57.2, "before the light goes out", None),
        line(57.6, 60.0, "夜明けの街で君を待っている", None),
    ];
    Rc::new(Song {
        key: "porchlight".into(),
        title: "Porchlight".into(),
        artist: "Hollow Coast".into(),
        lines,
    })
}

#[test]
#[ignore = "draws a video for a person to look at"]
fn preview() {
    let (Some(dir), Some(bg)) = (
        std::env::var_os("SONORA_PREVIEW"),
        std::env::var_os("SONORA_PREVIEW_BG"),
    ) else {
        panic!("set SONORA_PREVIEW and SONORA_PREVIEW_BG");
    };
    let dir = std::path::PathBuf::from(dir);
    let bytes = std::fs::read(bg).expect("background");
    assert_eq!(bytes.len(), W * HT * 3, "background is raw 960x540 RGB");
    let background: Vec<[f32; 3]> = bytes
        .chunks(3)
        .map(|c| [c[0] as f32 / 255., c[1] as f32 / 255., c[2] as f32 / 255.])
        .collect();

    let mut fonts = Fonts::new().expect("bundled fonts");
    let mut measure = |text: &str, weight: Weight| {
        let mut fonts = Fonts::new().unwrap();
        let mut x = 0.;
        let mut xs: Vec<f32> = text
            .chars()
            .map(|ch| {
                let at = x;
                x += fonts.advance(ch, weight);
                at
            })
            .collect();
        xs.push(x);
        xs
    };
    let mut sides = Sides::new(W as f32 / HT as f32);
    let song = song();
    let scale = HT as f32 / H;
    let (ink, shade) = ([0.93, 0.93, 0.95], [0.04, 0.04, 0.06]);

    let mut ffmpeg = Command::new("nice")
        .args([
            "-n",
            "19",
            "ffmpeg",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            "960x540",
            "-r",
            "30",
            "-i",
            "-",
        ])
        .args([
            "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-crf", "20",
        ])
        .arg(dir.join("preview.mp4"))
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut pipe = ffmpeg.stdin.take().unwrap();

    // stills for every second, and at any moments asked for, as "8.4,8.6"
    let moments: Vec<f32> = std::env::var("SONORA_PREVIEW_AT")
        .unwrap_or_default()
        .split(',')
        .filter_map(|at| at.trim().parse().ok())
        .collect();
    let frames = (64. * FPS) as usize;
    for frame in 0..frames {
        let t = frame as f32 / FPS;
        // the drop lands as the second verse bursts back in, and the bass kicks after it
        if frame == (42. * FPS) as usize {
            sides.hear(t, Heard::Drop(1.));
        } else if t > 42.3 && t < 52. && frame % (FPS as usize / 2) == 0 {
            sides.hear(t, Heard::Kick);
        }
        let (marks, _) = sides.step(&mut fonts, &mut measure, &song, t, 1. / FPS, true);
        let mut canvas = Canvas {
            px: background.clone(),
        };
        for mark in marks {
            match mark {
                Mark::Glyph {
                    ch,
                    weight,
                    x,
                    y,
                    angle,
                    size,
                    alpha,
                } => {
                    for (part, copies, is_ink, alpha) in letter(size, alpha.clamp(0., 1.)) {
                        if alpha <= 0.004 {
                            continue;
                        }
                        let corners = fonts.corners(ch, weight, (x, y, angle), size, part, &copies);
                        for t in corners.chunks_exact(3) {
                            let t = [t[0], t[1], t[2]].map(|(x, y)| (x * scale, y * scale));
                            canvas.triangle(t, if is_ink { ink } else { shade }, alpha);
                        }
                    }
                }
                Mark::Dot { x, y, r, alpha } => {
                    canvas.ring((x * scale, y * scale), -1., r * scale, ink, alpha)
                }
                Mark::Trail {
                    points,
                    width,
                    alpha,
                } => {
                    let half = width * scale.max(1.) / 2.;
                    for pair in points.windows(2) {
                        let (a, b) = (
                            (pair[0].0 * scale, pair[0].1 * scale),
                            (pair[1].0 * scale, pair[1].1 * scale),
                        );
                        let length = (b.0 - a.0).hypot(b.1 - a.1).max(1e-4);
                        let (nx, ny) = (-(b.1 - a.1) / length * half, (b.0 - a.0) / length * half);
                        let quad = [
                            (a.0 + nx, a.1 + ny),
                            (b.0 + nx, b.1 + ny),
                            (b.0 - nx, b.1 - ny),
                            (a.0 - nx, a.1 - ny),
                        ];
                        canvas.triangle([quad[0], quad[1], quad[2]], ink, alpha);
                        canvas.triangle([quad[0], quad[2], quad[3]], ink, alpha);
                    }
                }
                Mark::Ring {
                    x,
                    y,
                    r,
                    width,
                    alpha,
                } => {
                    let (inner, outer) = ((r - width / 2.) * scale, (r + width / 2.) * scale);
                    canvas.ring((x * scale, y * scale), inner, outer, ink, alpha);
                }
            }
        }
        let rgb: Vec<u8> = canvas
            .px
            .iter()
            .flat_map(|p| p.map(|v| (v.clamp(0., 1.) * 255.) as u8))
            .collect();
        pipe.write_all(&rgb).expect("frames reach ffmpeg");
        let asked = moments
            .iter()
            .any(|at| (at * FPS).round() as usize == frame);
        if frame % FPS as usize == 0 || asked {
            let mut still = format!("P6\n{W} {HT}\n255\n").into_bytes();
            still.extend_from_slice(&rgb);
            std::fs::write(dir.join(format!("t{:05.1}.ppm", t)), still).unwrap();
        }
    }
    drop(pipe);
    assert!(ffmpeg.wait().unwrap().success());
}
