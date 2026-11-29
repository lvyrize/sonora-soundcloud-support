//! The playing track's lyrics, read once into what the desktop layer draws from: seconds instead
//! of durations, and words on every line, so a line can light up word by word as it is sung.

use music::{Lyrics, LyricsLine};

pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
}

pub struct Line {
    pub start: f32,
    pub end: f32,
    pub words: Vec<Word>,
    /// Backing vocals, timed like words.
    pub background: Vec<Word>,
}

pub struct Song {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub lines: Vec<Line>,
}

impl Song {
    pub fn new(key: String, title: String, artist: String, lyrics: Option<&Lyrics>) -> Self {
        let lines = match lyrics {
            Some(Lyrics::Synced { lines }) => read(lines),
            _ => Vec::new(),
        };
        Self {
            key,
            title,
            artist,
            lines,
        }
    }
}

fn secs(duration: std::time::Duration) -> f32 {
    duration.as_secs_f32()
}

fn sung(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn read(lines: &[LyricsLine]) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !sung(&line.text) {
            continue;
        }
        let start = secs(line.start);
        let rest = &lines[i + 1..];
        let next = rest
            .iter()
            .find(|line| sung(&line.text))
            .map(|line| secs(line.start));
        // a blank or ♪ line straight after marks where the singing stops
        let pause = rest
            .first()
            .filter(|line| !sung(&line.text))
            .map(|line| secs(line.start))
            .filter(|pause| *pause > start + 0.2);
        let end = line
            .sung_end()
            .map(secs)
            .filter(|end| *end > start + 0.2)
            .or(pause)
            .or(next.map(|next| (next - 0.15).min(start + 8.)))
            .unwrap_or(start + 4.)
            .max(start + 0.4);
        let words: Vec<Word> = match &line.words {
            Some(words) if !words.is_empty() => words
                .iter()
                .filter(|word| !word.text.trim().is_empty())
                .map(|word| Word {
                    text: word.text.trim().to_owned(),
                    start: secs(word.start),
                    end: secs(word.end).max(secs(word.start) + 0.05),
                })
                .collect(),
            _ => spread(&line.text, start, end),
        };
        if words.is_empty() {
            continue;
        }
        let background = line
            .secondary
            .iter()
            .filter(|lane| sung(&lane.text))
            .flat_map(|lane| {
                let from = secs(lane.start);
                spread(
                    &lane.text,
                    from,
                    lane.end.map(secs).unwrap_or(end).max(from + 0.6),
                )
            })
            .collect();
        out.push(Line {
            start,
            end,
            words,
            background,
        });
    }
    out
}

/// Words timed only by their line get timed by length, so they still light up as sung.
fn spread(text: &str, start: f32, end: f32) -> Vec<Word> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let weight = |token: &str| token.chars().count() as f32 + 1.5;
    let total: f32 = tokens.iter().map(|token| weight(token)).sum();
    let span = (end - start).max(0.2);
    let mut at = start;
    tokens
        .iter()
        .map(|token| {
            let length = span * weight(token) / total.max(1.);
            let word = Word {
                text: (*token).to_owned(),
                start: at,
                end: at + length - 0.02,
            };
            at += length;
            word
        })
        .collect()
}
