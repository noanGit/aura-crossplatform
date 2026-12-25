//! Shared helpers for synchronized-lyrics animation and word-by-word
//! highlighting. Used by both the right-side lyrics pane and the fullscreen
//! Now Playing overlay so they animate identically.

use eframe::egui::{self, Color32, FontId, Pos2};
use std::sync::Arc;
use crate::model::{LyricLine, LyricsDocument};
use crate::i18n;

/// Pauses before the first sung line and between sung lines (in seconds)
/// get a filling `♪ ♪ ♪` marker line.
pub const INTRO_GAP_MIN_SECS: f64 = 5.0;
pub const LINE_GAP_MIN_SECS: f64 = 10.0;
pub const GAP_MARKER_TEXT: &str = "♪ ♪ ♪";
pub const GAP_NOTE_COUNT: usize = 3;

#[derive(Clone, Copy, Debug)]
pub enum RowKind {
    Lyric { line_idx: usize, time: f64 },
    Gap { start: f64, end: f64 },
}

#[derive(Clone, Debug)]
pub struct DisplayRow {
    pub kind: RowKind,
    pub text: String,
}

impl DisplayRow {
    pub fn activation_time(&self) -> f64 {
        match self.kind {
            RowKind::Lyric { time, .. } => time,
            RowKind::Gap { start, .. } => start,
        }
    }

    pub fn is_gap(&self) -> bool {
        matches!(self.kind, RowKind::Gap { .. })
    }
}

/// Build the timed lyric rows, inserting a `♪ ♪ ♪` pause row whenever the
/// intro lasts at least [`INTRO_GAP_MIN_SECS`] or the interval between lines
/// lasts at least [`LINE_GAP_MIN_SECS`].
pub fn display_rows(doc: &LyricsDocument) -> Vec<DisplayRow> {
    if doc.lines.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    if doc.timed {
        let first = doc.lines[0].time;
        if first >= INTRO_GAP_MIN_SECS {
            rows.push(DisplayRow {
                kind: RowKind::Gap { start: 0.0, end: first },
                text: GAP_MARKER_TEXT.to_string(),
            });
        }
    }
    for (i, line) in doc.lines.iter().enumerate() {
        let text = if doc.instrumental && line.text == "Instrumental" {
            i18n::t("Instrumental").to_string()
        } else {
            line.text.clone()
        };
        rows.push(DisplayRow {
            kind: RowKind::Lyric { line_idx: i, time: line.time },
            text: text.clone(),
        });
        if doc.timed {
            if let Some(next) = doc.lines.get(i + 1) {
                let delta = next.time - line.time;
                if delta >= LINE_GAP_MIN_SECS {
                    let natural = natural_line_span(&text, delta);
                    let start = (line.time + natural)
                        .min(next.time - 0.4)
                        .max(line.time + 0.4);
                    if start < next.time - 0.05 {
                        rows.push(DisplayRow {
                            kind: RowKind::Gap { start, end: next.time },
                            text: GAP_MARKER_TEXT.to_string(),
                        });
                    }
                }
            }
        }
    }
    rows
}

/// Index of the display row that owns the playback clock at `sec`.
pub fn active_row_index(rows: &[DisplayRow], sec: f64) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let mut active = 0usize;
    for (i, row) in rows.iter().enumerate() {
        if row.activation_time() <= sec + 0.05 {
            active = i;
        } else {
            break;
        }
    }
    active
}

/// Estimated time a lyric line takes to be sung, capped by the time available
/// before the next line.
pub fn natural_line_span(text: &str, limit: f64) -> f64 {
    let words = text.split_whitespace().count();
    if words == 0 {
        return 0.35;
    }
    let chars = text.chars().filter(|c| !c.is_whitespace()).count() as f64;
    let natural = (0.72 + words as f64 * 0.27 + chars * 0.048).clamp(1.55, 6.2);
    natural.min(limit).max(0.35)
}

/// Fill three pause notes left-to-right during `start..end`.
pub fn gap_highlights(start: f64, end: f64, sec: f64) -> Vec<f32> {
    let dur = (end - start).max(0.05);
    let p = ((sec - start) / dur).clamp(0.0, 1.0) as f32;
    let sweep = p * GAP_NOTE_COUNT as f32;
    (0..GAP_NOTE_COUNT)
        .map(|i| smoothstep01((sweep - i as f32).clamp(0.0, 1.0)))
        .collect()
}

/// Duration of the active-line emphasis transition (opacity + scale).
pub const LINE_ANIM_SECS: f32 = 0.50;
/// Duration of the auto-scroll that centres the active line.
pub const SCROLL_ANIM_SECS: f32 = 0.65;
/// Opacity of words on the active line that have not been sung yet.
pub const UNSUNG_WORD_OPACITY: f32 = 0.36;

pub fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn blend_alpha_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    // Color32 stores premultiplied sRGBA; blend in unpremultiplied space so a
    // dim white word does not get its RGB squared and turn nearly black.
    let ua = a.to_srgba_unmultiplied();
    let ub = b.to_srgba_unmultiplied();
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(ua[0], ub[0]),
        mix(ua[1], ub[1]),
        mix(ua[2], ub[2]),
        mix(ua[3], ub[3]),
    )
}

/// Paint a galley with a continuous scale around its top-left anchor.
/// `TextShape::transform` scales the pre-rasterised glyph mesh, unlike changing
/// font size every frame (epaint rounds font raster sizes to whole pixels,
/// which makes the scale animation visibly stepped).
pub fn paint_scaled_text(
    painter: &egui::Painter,
    pos: Pos2,
    galley: Arc<egui::Galley>,
    fallback_color: Color32,
    scale: f32,
) {
    let scale = scale.clamp(0.01, 4.0);
    let mut shape = egui::epaint::TextShape::new(pos, galley, fallback_color);
    if (scale - 1.0).abs() > 0.0005 {
        shape.transform(egui::emath::TSTransform::new(
            pos.to_vec2() * (1.0 - scale),
            scale,
        ));
    }
    painter.add(shape);
}

/// Per-word highlight progress (`0..1`) for the timed line at `idx` while the
/// playback clock (already including the lyrics offset) is at `sec`.
///
/// The words light up left-to-right during the line's own time window, each
/// with a short eased fade. If a line is followed by a long instrumental gap
/// the cascade completes at a natural reading/singing pace instead of dragging
/// across the whole gap.
pub fn word_highlights(text: &str, lines: &[LyricLine], idx: usize, sec: f64) -> Vec<f32> {
    let count = text.split_whitespace().count();
    if count == 0 {
        return Vec::new();
    }
    let Some(line) = lines.get(idx) else {
        return Vec::new();
    };
    let start = line.time;
    if sec + 0.05 < start {
        return vec![0.0; count];
    }
    let next_delta = lines
        .get(idx + 1)
        .map(|next| next.time - start)
        .filter(|d| *d > 0.05);
    let span = next_delta
        .map(|d| natural_line_span(text, d))
        .unwrap_or_else(|| natural_line_span(text, f64::INFINITY));
    let p = ((sec - start) / span).clamp(0.0, 1.0) as f32;
    let sweep = p * count as f32;
    (0..count)
        .map(|i| {
            let local = (sweep - i as f32).clamp(0.0, 1.0);
            smoothstep01(local)
        })
        .collect()
}

/// Whether a word cascade should be painted at all (i.e. at least one word is
/// still waiting to be highlighted).
pub fn cascade_in_progress(progress: &[f32]) -> bool {
    progress.iter().any(|p| *p < 0.999)
}

/// Append `text` to a layout job, coloring each whitespace-delimited word by
/// the next entry in `progress`. Spaces are colored with `base`. `cursor` is
/// shared across visual rows so wrapped lines keep their word sequence.
pub fn append_colored_words(
    job: &mut egui::text::LayoutJob,
    text: &str,
    font: &FontId,
    base: Color32,
    lit: Color32,
    progress: &[f32],
    cursor: &mut usize,
) {
    let mut i = 0usize;
    while i < text.len() {
        let start = i;
        let first = match text[i..].chars().next() {
            Some(c) => c,
            None => break,
        };
        if first.is_whitespace() {
            while i < text.len() {
                let c = text[i..].chars().next().unwrap();
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            job.append(
                &text[start..i],
                0.0,
                egui::text::TextFormat {
                    font_id: font.clone(),
                    color: base,
                    ..Default::default()
                },
            );
        } else {
            while i < text.len() {
                let c = text[i..].chars().next().unwrap();
                if c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            let p = progress.get(*cursor).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            *cursor += 1;
            let color = blend_alpha_color(base, lit, p);
            job.append(
                &text[start..i],
                0.0,
                egui::text::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                },
            );
        }
    }
}

/// Layout a single unwrapped visual row of lyrics with cascading word colors.
pub fn layout_colored_row(
    ctx: &egui::Context,
    text: &str,
    font: &FontId,
    base: Color32,
    lit: Color32,
    progress: &[f32],
    cursor: &mut usize,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    append_colored_words(&mut job, text, font, base, lit, progress, cursor);
    ctx.fonts(|f| f.layout_job(job))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_highlights_cascade_in_order() {
        let lines = vec![
            LyricLine { time: 10.0, text: "one two three".into() },
            LyricLine { time: 13.0, text: "next".into() },
        ];
        let start = word_highlights("one two three", &lines, 0, 10.0);
        assert!(start.iter().all(|p| *p <= 0.001));
        let mid = word_highlights("one two three", &lines, 0, 11.0);
        assert!(mid[0] > 0.99);
        assert!(mid[1] > 0.1 && mid[1] < 0.99);
        assert!(mid[2] <= 0.001);
        let end = word_highlights("one two three", &lines, 0, 13.0);
        assert!(end.iter().all(|p| *p > 0.99));
    }

    #[test]
    fn dim_white_words_stay_white() {
        let base = Color32::from_rgba_unmultiplied(255, 255, 255, 92);
        let lit = Color32::from_rgba_unmultiplied(255, 255, 255, 255);
        let c = blend_alpha_color(base, lit, 0.0);
        let u = c.to_srgba_unmultiplied();
        assert_eq!(u[3], 92);
        assert!(u[0] >= 254 && u[1] >= 254 && u[2] >= 254);
        let mid = blend_alpha_color(base, lit, 0.5).to_srgba_unmultiplied();
        assert!(mid[3] > 160 && mid[3] < 190);
        assert!(mid[0] >= 254 && mid[1] >= 254 && mid[2] >= 254);
    }

    #[test]
    fn inserts_gap_markers_and_fills_notes() {
        let doc = LyricsDocument {
            timed: true,
            lines: vec![
                LyricLine { time: 6.0, text: "first line".into() },
                LyricLine { time: 10.0, text: "second".into() },
                LyricLine { time: 20.0, text: "third".into() },
                LyricLine { time: 27.0, text: "fourth".into() },
            ],
            ..Default::default()
        };
        let rows = display_rows(&doc);
        let gap_count = rows.iter().filter(|r| r.is_gap()).count();
        assert_eq!(gap_count, 2);
        assert!(rows[0].is_gap());
        assert_eq!(rows[0].text, GAP_MARKER_TEXT);
        assert!(rows.iter().any(|r| matches!(r.kind, RowKind::Gap { start, end } if start > 10.0 && end == 20.0)));
        assert!(!rows.iter().any(|r| matches!(r.kind, RowKind::Gap { end, .. } if end == 10.0 || end == 27.0)));
        assert_eq!(active_row_index(&rows, 2.0), 0);
        assert!(rows[active_row_index(&rows, 14.0)].is_gap());
        let mid = gap_highlights(10.0, 22.0, 16.0);
        assert!(mid[0] > 0.99);
        assert!(mid[1] > 0.1 && mid[1] < 0.99);
        assert!(mid[2] <= 0.001);
        let end = gap_highlights(10.0, 22.0, 22.0);
        assert!(end.iter().all(|p| *p > 0.99));
    }
}
