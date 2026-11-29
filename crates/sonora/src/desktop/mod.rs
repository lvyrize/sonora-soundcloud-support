//! Desktop lyrics: while the focused Hyprland workspace has nothing tiled on it, the playing
//! song's lyrics move across the desktop on a layer under every window. The layer only exists
//! while it can be seen; going to a busy workspace closes it and frees what it held.
//!
//! Settings → Lyrics turns it off and on; `SONORA_DESKTOP_LYRICS=0` keeps it off whatever the
//! setting says.

mod font;
mod hypr;
mod sides;
mod song;
#[cfg(test)]
mod preview;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use futures::StreamExt as _;
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer as ShellLayer, LayerShellOptions};
use gpui::{
    App, AppContext as _, Bounds, Context, FontWeight, IntoElement, ParentElement as _, Pixels,
    Point, Render, Styled as _, Subscription, TextRun, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div, point, px, size,
};
use state::{PlaybackState, Sonora};
use ui::ActiveTheme as _;

use font::{Fonts, Part, Weight};
use sides::{Mark, Pace, Sides};
use song::Song;

pub fn install(cx: &mut App) {
    if std::env::var_os("SONORA_DESKTOP_LYRICS").is_some_and(|value| value == "0") {
        return;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let Some(sockets) = hypr::sockets() else {
        return;
    };
    let (sender, mut workspaces) = futures::channel::mpsc::unbounded();
    hypr::watch(sockets, sender);

    let desk = cx.new(|_| Desk {
        empty: false,
        window: None,
    });
    let (playback, settings) = {
        let sonora = Sonora::global(cx);
        (sonora.playback.clone(), sonora.settings.clone())
    };
    let weak = desk.downgrade();
    cx.observe(&playback, move |_, cx| {
        weak.update(cx, |desk, cx| desk.sync(cx)).ok();
    })
    .detach();
    // flipping the switch in Settings opens or closes the layer straight away
    let weak = desk.downgrade();
    cx.observe(&settings, move |_, cx| {
        weak.update(cx, |desk, cx| desk.sync(cx)).ok();
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Some(empty) = workspaces.next().await {
            desk.update(cx, |desk, cx| {
                desk.empty = empty;
                desk.sync(cx);
            });
        }
    })
    .detach();
}

struct Desk {
    empty: bool,
    window: Option<WindowHandle<Lyrics>>,
}

impl Desk {
    fn sync(&mut self, cx: &mut Context<Self>) {
        let sonora = Sonora::global(cx);
        let playing = sonora.playback.read(cx).shown_track(cx).is_some();
        let wanted = sonora.settings.read(cx).desktop_lyrics();
        let want = wanted && self.empty && playing;
        match (want, self.window) {
            (true, None) => self.window = open(cx),
            (false, Some(window)) => {
                self.window = None;
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
            (true, Some(window)) => {
                // the compositor may have closed it
                if window.update(cx, |_, _, _| ()).is_err() {
                    self.window = open(cx);
                }
            }
            (false, None) => {}
        }
    }
}

fn open(cx: &mut App) -> Option<WindowHandle<Lyrics>> {
    let size = cx
        .primary_display()
        .map(|display| display.bounds().size)
        .unwrap_or(size(px(1920.), px(1080.)));
    let opened = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size,
            })),
            focus: false,
            show: true,
            is_movable: false,
            is_resizable: false,
            app_id: Some("sonora-desktop-lyrics".into()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "sonora-desktop-lyrics".into(),
                layer: ShellLayer::Bottom,
                anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                keyboard_interactivity: KeyboardInteractivity::None,
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Lyrics::new(window, cx)),
    );
    match opened {
        Ok(window) => Some(window),
        Err(error) => {
            log::warn!("desktop lyrics: cannot open the layer: {error:#}");
            None
        }
    }
}

/// The layer's view: reads the player every frame it draws, and draws only while something moves.
struct Lyrics {
    sides: Sides,
    fonts: Option<Rc<RefCell<Fonts>>>,
    song: Option<Rc<Song>>,
    /// What the song was read from, so it is read again only when that changes.
    source: (String, u64, usize, usize),
    last: Instant,
    aspect: f32,
    wake: Option<gpui::Task<()>>,
    _watch: Vec<Subscription>,
}

impl Lyrics {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sonora = Sonora::global(cx);
        let (playback, lyrics) = (sonora.playback.clone(), sonora.lyrics.clone());
        let watch = vec![
            cx.observe(&playback, |_, _, cx| cx.notify()),
            cx.observe(&lyrics, |_, _, cx| cx.notify()),
        ];
        // Clicks go straight through to the desktop and any widgets on it.
        window.set_input_region(Some(&[]));
        let viewport = window.viewport_size();
        let aspect = aspect_of(viewport);
        Self {
            sides: Sides::new(aspect),
            fonts: Fonts::new().map(|fonts| Rc::new(RefCell::new(fonts))),
            song: None,
            source: (String::new(), 0, 0, 0),
            last: Instant::now(),
            aspect,
            wake: None,
            _watch: watch,
        }
    }

    /// The song on show and where in it playback is, in seconds.
    fn read(&mut self, cx: &mut Context<Self>) -> Option<(Rc<Song>, f32, bool)> {
        let sonora = Sonora::global(cx);
        let playback = sonora.playback.read(cx);
        let track = playback.shown_track(cx)?;
        let own = playback.track().map(|own| &own.id) == Some(&track.id);
        let at = match own {
            true => playback.live_position(),
            false => playback.shown_time(cx).0,
        };
        let playing = !own || matches!(playback.state(), PlaybackState::Playing);
        let id = track.id.clone().unwrap_or_else(|| format!("{}|{}", track.name, track.artists));
        let lyrics = sonora.lyrics.read(cx);
        let hit = match lyrics.following() == track.id.as_deref() {
            true => lyrics.current(),
            false => None,
        };
        let lines = match hit.map(|hit| &hit.lyrics) {
            Some(music::Lyrics::Synced { lines }) => lines.len(),
            _ => 0,
        };
        let source = (id.clone(), lyrics.revision(), lyrics.hits().len(), lines);
        if self.song.is_none() || source != self.source {
            self.source = source;
            self.song = Some(Rc::new(Song::new(
                id,
                track.name.clone(),
                track.artists.clone(),
                hit.map(|hit| &hit.lyrics),
            )));
        }
        Some((self.song.clone()?, at.as_secs_f32(), playing))
    }
}

fn aspect_of(viewport: gpui::Size<Pixels>) -> f32 {
    let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
    match h > 1. {
        true => w / h,
        false => 16. / 9.,
    }
}

impl Render for Lyrics {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.05);
        self.last = now;
        let viewport = window.viewport_size();
        let aspect = aspect_of(viewport);
        if (aspect - self.aspect).abs() > 0.01 {
            // the compositor answered with the real size after the first frame
            self.aspect = aspect;
            self.sides = Sides::new(aspect);
        }
        let read = self.read(cx);
        let (marks, pace) = match (&self.fonts, read) {
            (Some(fonts), Some((song, t, playing))) => {
                let mut fonts = fonts.borrow_mut();
                let text = window.text_system().clone();
                let mut measure = |line: &str, weight: Weight| measure(&text, line, weight);
                self.sides.step(&mut fonts, &mut measure, &song, t, dt, playing)
            }
            _ => (Vec::new(), Pace::Still),
        };
        // Frames come from a timer rather than the screen's refresh: a fast screen would
        // otherwise have the compositor redraw the whole desktop hundreds of times a second.
        let wait = match pace {
            Pace::Motion => Some(16),
            Pace::Live => Some(50),
            Pace::Wait(seconds) => Some(((seconds * 1000.) as u64).clamp(16, 2000)),
            Pace::Still => None,
        };
        // a new frame plan replaces the old one, so a long wait never holds up a jump or a skip
        self.wake = wait.map(|ms| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
        });
        let (color, shade) = (cx.theme().foreground, cx.theme().background);
        let fonts = self.fonts.clone();
        let scale = f32::from(viewport.height) / sides::H;
        div()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let Some(fonts) = fonts else {
                            return;
                        };
                        let mut fonts = fonts.borrow_mut();
                        for mark in marks {
                            paint(&mut fonts, window, bounds.origin, scale, (color, shade), mark);
                        }
                    },
                )
                .size_full(),
            )
    }
}

/// Where each character of `line` starts, then the whole width, in ems, shaped by the text
/// system so pairs like "Te" sit as the face kerns them.
fn measure(text: &gpui::WindowTextSystem, line: &str, weight: Weight) -> Vec<f32> {
    const SIZE: f32 = 100.;
    let font = gpui::Font {
        weight: match weight {
            Weight::Regular => FontWeight::NORMAL,
            Weight::SemiBold => FontWeight::SEMIBOLD,
        },
        ..gpui::font("Inter")
    };
    let run = TextRun {
        len: line.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = text.shape_line(line.to_owned().into(), px(SIZE), &[run], None);
    let mut xs: Vec<f32> = line
        .char_indices()
        .map(|(i, _)| f32::from(shaped.x_for_index(i)) / SIZE)
        .collect();
    xs.push(f32::from(shaped.width) / SIZE);
    xs
}

/// Around each letter, a faint halo in the theme's background colour, so the type reads on a
/// busy or bright wallpaper without a box behind it: a ring round its edge, set a touch low so
/// it falls off like a shadow.
const HALO: (f32, f32) = (0., 0.7);

/// How a letter is drawn, back to front: which part, where, whether in the theme's text colour
/// (else its background colour), and how strongly.
fn letter(size: f32, alpha: f32) -> [(Part, [(f32, f32); 1], bool, f32); 2] {
    let k = size / 24.;
    [
        (Part::Halo, [(HALO.0 * k, HALO.1 * k)], false, 0.32 * alpha),
        (Part::Letter, [(0., 0.)], true, alpha),
    ]
}

fn paint(
    fonts: &mut Fonts,
    window: &mut Window,
    origin: Point<Pixels>,
    scale: f32,
    (color, shade): (gpui::Hsla, gpui::Hsla),
    mark: Mark,
) {
    let at = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
    match mark {
        Mark::Glyph { ch, weight, x, y, angle, size, alpha } => {
            let alpha = alpha.clamp(0., 1.);
            for (part, copies, ink, alpha) in letter(size, alpha) {
                let color = if ink { color } else { shade };
                fonts.paint(window, origin, scale, ch, weight, (x, y, angle), size, part, &copies, color.opacity(alpha));
            }
        }
        Mark::Dot { x, y, r, alpha } => {
            if alpha <= 0.004 {
                return;
            }
            let centre = at(x, y);
            let r = r * scale;
            let ring: Vec<Point<Pixels>> = (0..=24)
                .map(|i| {
                    let a = i as f32 / 24. * std::f32::consts::TAU;
                    point(centre.x + px(r * a.cos()), centre.y + px(r * a.sin()))
                })
                .collect();
            let corners = ring.windows(2).flat_map(|pair| [centre, pair[0], pair[1]]);
            font::paint_triangles(window, corners, color.opacity(alpha));
        }
        Mark::Trail { points, width, alpha } => {
            if points.len() < 2 || alpha <= 0.004 {
                return;
            }
            let mut builder = gpui::PathBuilder::stroke(px(width * scale.max(1.)));
            builder.move_to(at(points[0].0, points[0].1));
            for (x, y) in &points[1..] {
                builder.line_to(at(*x, *y));
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, color.opacity(alpha));
            }
        }
        Mark::Ring { x, y, r, width, alpha } => {
            if alpha <= 0.004 {
                return;
            }
            let centre = at(x, y);
            let (outer, inner) = ((r + width / 2.) * scale, (r - width / 2.).max(0.) * scale);
            let edge = |radius: f32, i: usize| {
                let a = i as f32 / 72. * std::f32::consts::TAU;
                point(centre.x + px(radius * a.cos()), centre.y + px(radius * a.sin()))
            };
            let corners = (0..72).flat_map(|i| {
                let (a, b, c, d) = (edge(outer, i), edge(outer, i + 1), edge(inner, i), edge(inner, i + 1));
                [a, b, c, b, d, c]
            });
            font::paint_triangles(window, corners, color.opacity(alpha));
        }
    }
}
