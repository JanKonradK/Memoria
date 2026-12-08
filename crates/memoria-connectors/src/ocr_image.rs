//! The pixel and layout work around an OCR engine: which passes read an image, how a small crop is
//! upscaled, bright HUD text turned dark on white, and recognised lines arranged into rows.
//!
//! The engine itself (Windows OCR, ML Kit) is the host's. It reads the pixels this module prepares and
//! hands back [`LineBox`]es and [`WordBox`]es; [`Pass::to_ocr_pass`] turns them into the
//! [`OcrPass`]es [`crate::ocr_match`] reads.

use std::path::Path;
use std::time::Duration;

use crate::ocr_match::{OcrPass, OcrPassName, OcrWordBox};

pub const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];
/// Larger files are not screenshots.
pub const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
/// How long a new file in a watched folder is left to finish writing before it is read.
pub const SETTLE: Duration = Duration::from_millis(800);
/// The preview's longest side, in pixels.
pub const PREVIEW_MAX_SIDE: u32 = 1080;
/// At most this many word boxes are kept from one pass.
pub const MAX_WORDS: usize = 1000;
/// At most this many lines are read from one image.
pub const MAX_LINES: usize = 400;

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// A preview data URL as the page gets it: None when it could not be made.
pub fn preview_url(data_url: &str) -> Option<&str> {
    (!data_url.is_empty()).then_some(data_url)
}

/// The size an image is scaled to so its longest side is at most `max_side`.
pub fn fit_within(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = (u64::from(side) * u64::from(max_side) + u64::from(longest) / 2) / u64::from(longest);
        u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
    };
    (scale(width), scale(height))
}

/// Crops narrower or shorter than this are upscaled before OCR: Windows reads small HUD digits
/// (`145/200`, `1,200/2,400`) far better at twice the size.
const UPSCALE_BELOW: (u32, u32) = (960, 540);
/// An upscaled crop's longest side stays within this, so OCR stays quick.
pub const UPSCALE_MAX_SIDE: u32 = 2400;

/// The size a crop is upscaled to before OCR: twice its size, or less when that would pass
/// `max_side` on its longest side. None when it is large enough already, empty, or could not grow
/// by at least a pixel.
pub fn upscale_size(width: u32, height: u32, max_side: u32) -> Option<(u32, u32)> {
    let longest = width.max(height);
    if width == 0 || height == 0 || (width >= UPSCALE_BELOW.0 && height >= UPSCALE_BELOW.1) {
        return None;
    }
    let scale = (f64::from(max_side) / f64::from(longest)).min(2.0);
    let size = |side: u32| (f64::from(side) * scale).round().max(1.0) as u32;
    let (scaled_width, scaled_height) = (size(width), size(height));
    (scaled_width > width && scaled_height > height).then_some((scaled_width, scaled_height))
}

/// Resizes top-down BGRA pixels with bilinear filtering, sampling at pixel centres. None when a size
/// is zero or the buffer is short.
pub fn resize_bgra(src: &[u8], width: u32, height: u32, to_width: u32, to_height: u32) -> Option<Vec<u8>> {
    let (w, h, tw, th) = (width as usize, height as usize, to_width as usize, to_height as usize);
    if w == 0 || h == 0 || tw == 0 || th == 0 || src.len() < w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    // Each destination column or row: the two source ones it lies between, and its weight toward the second.
    let taps = |from: usize, to: usize| -> Vec<(usize, usize, f32)> {
        let ratio = from as f32 / to as f32;
        (0..to)
            .map(|i| {
                let at = ((i as f32 + 0.5) * ratio - 0.5).clamp(0.0, (from - 1) as f32);
                let low = at.floor() as usize;
                (low, (low + 1).min(from - 1), at - low as f32)
            })
            .collect()
    };
    let (columns, rows) = (taps(w, tw), taps(h, th));
    let mut out = vec![0u8; tw.checked_mul(th)?.checked_mul(4)?];
    for (y, &(top, bottom, fy)) in rows.iter().enumerate() {
        let (top_row, bottom_row) = (&src[top * w * 4..][..w * 4], &src[bottom * w * 4..][..w * 4]);
        let line = &mut out[y * tw * 4..][..tw * 4];
        for (x, &(left, right, fx)) in columns.iter().enumerate() {
            for channel in 0..4 {
                let at = |row: &[u8], column: usize| f32::from(row[column * 4 + channel]);
                let upper = at(top_row, left) + (at(top_row, right) - at(top_row, left)) * fx;
                let lower = at(bottom_row, left) + (at(bottom_row, right) - at(bottom_row, left)) * fx;
                line[x * 4 + channel] = (upper + (lower - upper) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(out)
}

/// Bright HUD text as dark text on white, for OCR to read past busy art.
///
/// Brightness is `V = max(R, G, B)`. The brightest text sets the level: the 99.5th percentile of V
/// (at least 160), so a stray hot pixel does not. Pixels well above
/// `threshold = peak - max(12% of peak, 24)` turn black and those well below it white, on a 32-level
/// ramp around it. Run it on the 2x upscaled pixels, so a 1px slash is about 2px wide before it is
/// thresholded.
pub fn bright_text_pass(bgra: &[u8]) -> Vec<u8> {
    let (pixels, _) = bgra.as_chunks::<4>();
    let brightness = |px: &[u8; 4]| px[0].max(px[1]).max(px[2]);
    let mut histogram = [0u64; 256];
    for px in pixels {
        histogram[usize::from(brightness(px))] += 1;
    }
    let total: u64 = histogram.iter().sum();
    let wanted = (total * 995).div_ceil(1000).max(1);
    let mut seen = 0;
    let mut peak = 255;
    for (level, count) in (0i32..).zip(histogram) {
        seen += count;
        if seen >= wanted {
            peak = level;
            break;
        }
    }
    let peak = peak.max(160);
    let threshold = peak - (peak * 12 / 100).max(24);
    let mut out = Vec::with_capacity(bgra.len());
    for px in pixels {
        let v = i32::from(brightness(px));
        let ink = (255 - (v - (threshold - 16)) * 255 / 32).clamp(0, 255) as u8;
        out.extend_from_slice(&[ink, ink, ink, 255]);
    }
    out
}

/// A crop smaller than this is too small for Windows to read as it is: only its upscaled passes run.
const TINY_BELOW: (u32, u32) = (48, 24);
/// A snip with up to this many areas reads each in every pass; more read only the primary one.
pub const MULTI_PASS_MAX_CROPS: usize = 4;
/// A window's top band: its top fifth, where stamina bars and endgame floors sit.
const TOP_BAND_PERCENT: u32 = 20;
/// A top band shorter than this holds nothing worth reading.
const TOP_BAND_MIN_HEIGHT: u32 = 16;
/// The upscaled top band's longest side stays within this.
const TOP_BAND_MAX_SIDE: u32 = 4096;

/// The passes a snipped area or a picked image is read with, the primary one (whose lines the page
/// keeps as `lines`) first. A large image is read once, as it is; a small one upscaled, then (with
/// `multi`) as it is too, unless tiny, since 2x can drop a line 1x reads, and as bright text on
/// white. `engine_max` is the longest side the OCR engine reads.
pub fn image_plan(width: u32, height: u32, engine_max: u32, multi: bool) -> Vec<OcrPassName> {
    use OcrPassName::{Bright2x, Raw1x, Raw2x};
    if upscale_size(width, height, UPSCALE_MAX_SIDE.min(engine_max)).is_none() {
        return vec![Raw1x];
    }
    if !multi {
        return vec![Raw2x];
    }
    let tiny = width < TINY_BELOW.0 || height < TINY_BELOW.1;
    let mut plan = vec![Raw2x];
    if !tiny {
        plan.push(Raw1x);
    }
    plan.push(Bright2x);
    plan
}

/// The passes a whole game window is read with: all of it as it is (or upscaled, when the window is
/// small enough to be upscaled whole), and its top band upscaled twice.
pub fn window_plan(width: u32, height: u32, engine_max: u32) -> Vec<OcrPassName> {
    if upscale_size(width, height, UPSCALE_MAX_SIDE.min(engine_max)).is_some() {
        return vec![OcrPassName::Raw2x];
    }
    let mut plan = vec![OcrPassName::Raw1x];
    if top_band(width, height, engine_max).is_some() {
        plan.push(OcrPassName::TopBand2x);
    }
    plan
}

/// A window's top band as `(band height, upscaled width, upscaled height)`, or None when it is too
/// short or cannot grow.
pub fn top_band(width: u32, height: u32, engine_max: u32) -> Option<(u32, u32, u32)> {
    let band = height * TOP_BAND_PERCENT / 100;
    if band < TOP_BAND_MIN_HEIGHT {
        return None;
    }
    let (to_width, to_height) = upscale_size(width, band, TOP_BAND_MAX_SIDE.min(engine_max))?;
    Some((band, to_width, to_height))
}

/// One recognised word and where it sits, in the pixels of the image its region was cut from.
#[derive(Clone, Debug, PartialEq)]
pub struct WordBox {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// What one pass read: its lines in rows (see [`arrange_lines`]) and its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassText {
    pub lines: Vec<String>,
    pub words: Vec<WordBox>,
}

/// One pass over one region.
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub kind: OcrPassName,
    pub text: PassText,
}

impl Pass {
    /// The pass as the matcher and the page take it, word edges in whole pixels.
    pub fn to_ocr_pass(&self, region: usize) -> OcrPass {
        let whole = |edge: f32| f64::from(edge.round());
        OcrPass {
            name: self.kind,
            lines: self.text.lines.clone(),
            words: Some(
                self.text
                    .words
                    .iter()
                    .map(|word| OcrWordBox {
                        text: word.text.clone(),
                        l: whole(word.left),
                        t: whole(word.top),
                        r: whole(word.right),
                        b: whole(word.bottom),
                    })
                    .collect(),
            ),
            region: Some(i64::try_from(region).unwrap_or(i64::MAX)),
        }
    }
}

/// Word boxes read from a scaled image, put back in the source image's pixels.
pub fn unscale_words(words: Vec<WordBox>, scale: (f32, f32)) -> Vec<WordBox> {
    words
        .into_iter()
        .map(|word| WordBox {
            left: word.left * scale.0,
            top: word.top * scale.1,
            right: word.right * scale.0,
            bottom: word.bottom * scale.1,
            ..word
        })
        .collect()
}

/// One recognised line and where it sits in the image, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct LineBox {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl LineBox {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }

    fn height(&self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    /// No horizontal overlap: side by side, not stacked.
    fn apart(&self, other: &LineBox) -> bool {
        self.right <= other.left || other.right <= self.left
    }

    /// On the same row: vertical centres within 0.55 of the shorter line's height, and side by side.
    fn beside(&self, other: &LineBox) -> bool {
        (self.center_y() - other.center_y()).abs() <= 0.55 * self.height().min(other.height()) && self.apart(other)
    }
}

/// Lines between the columns of one row, so a label and its value read as one line.
pub const ROW_GAP: &str = "   ";
/// A recognised line is clipped to this many characters.
const MAX_LINE_CHARS: usize = 500;

/// The lines top to bottom, then left to right. Lines sitting side by side on one row (a two-column
/// HUD table: `Trailblaze Power` and `145/200`) are joined left to right with [`ROW_GAP`], replacing
/// the separate fragments, so a label and its number stay on one line for matching.
pub fn arrange_lines(mut boxes: Vec<LineBox>) -> Vec<String> {
    boxes.sort_by(|a, b| a.center_y().total_cmp(&b.center_y()).then(a.left.total_cmp(&b.left)));
    let mut rows: Vec<Vec<LineBox>> = Vec::new();
    for line in boxes {
        // Measured against the row's first line, so a row never drifts down the page.
        if let Some(row) = rows.last_mut()
            && row[0].beside(&line)
            && row.iter().all(|other| other.apart(&line))
        {
            row.push(line);
            continue;
        }
        rows.push(vec![line]);
    }
    rows.into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.left.total_cmp(&b.left));
            let texts: Vec<&str> = row.iter().map(|line| line.text.trim()).collect();
            texts.join(ROW_GAP).chars().take(MAX_LINE_CHARS).collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_images_are_read() {
        assert!(is_image(Path::new(r"C:\Shots\a.PNG")));
        assert!(is_image(Path::new("b.jpeg")));
        assert!(!is_image(Path::new("c.gif")));
        assert!(!is_image(Path::new("d")));
    }

    #[test]
    fn previews_fit_the_longest_side() {
        assert_eq!(fit_within(1920, 1080, 1080), (1080, 608));
        assert_eq!(fit_within(1080, 2400, 1080), (486, 1080));
        assert_eq!(fit_within(800, 600, 1080), (800, 600));
        assert_eq!(fit_within(5000, 1, 1080), (1080, 1));
        assert_eq!(fit_within(0, 0, 1080), (0, 0));
        assert_eq!(preview_url(""), None);
        assert_eq!(
            preview_url("data:image/jpeg;base64,AA"),
            Some("data:image/jpeg;base64,AA")
        );
    }

    #[test]
    fn small_crops_are_upscaled_within_the_limit() {
        assert_eq!(upscale_size(300, 80, 2400), Some((600, 160)));
        assert_eq!(upscale_size(959, 1080, 2400), Some((1918, 2160)));
        // Wide but short: grows only as far as the longest side allows.
        assert_eq!(upscale_size(1900, 100, 2400), Some((2400, 126)));
        // Large enough already, or no room to grow.
        assert_eq!(upscale_size(960, 540, 2400), None);
        assert_eq!(upscale_size(1920, 1080, 2400), None);
        assert_eq!(upscale_size(2400, 100, 2400), None);
        assert_eq!(upscale_size(0, 100, 2400), None);
        assert_eq!(upscale_size(100, 0, 2400), None);
    }

    #[test]
    fn bilinear_resize_keeps_flat_colour_and_blends_edges() {
        // A flat 3x2 image stays flat at any size.
        let flat: Vec<u8> = [10u8, 20, 30, 255].repeat(6);
        let doubled = resize_bgra(&flat, 3, 2, 6, 4).unwrap();
        assert_eq!(doubled.len(), 6 * 4 * 4);
        assert!(doubled.chunks(4).all(|px| px == [10, 20, 30, 255]));
        // Black then white: the doubled row ramps between them, ends kept exact.
        let edge = [0u8, 0, 0, 255, 255, 255, 255, 255];
        let row = resize_bgra(&edge, 2, 1, 4, 1).unwrap();
        let blue: Vec<u8> = row.chunks(4).map(|px| px[0]).collect();
        assert_eq!(blue, [0, 64, 191, 255]);
        assert!(row.chunks(4).all(|px| px[3] == 255));
        // Same size is a copy.
        assert_eq!(resize_bgra(&edge, 2, 1, 2, 1).unwrap(), edge);
        assert!(resize_bgra(&edge, 2, 1, 0, 1).is_none());
        assert!(resize_bgra(&edge[..4], 2, 1, 4, 1).is_none());
    }

    /// A `size x size` BGRA image: `V = 60` ground, a `V = 200` grey block at 4..10, and a 1px
    /// `V = 230` slash down the diagonal, crossing the block.
    fn slash_over_grey(size: usize) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                let px: [u8; 4] = if x == y {
                    [230, 120, 40, 255]
                } else if (4..10).contains(&x) && (4..10).contains(&y) {
                    [200, 200, 200, 255]
                } else {
                    [30, 45, 60, 255]
                };
                pixels.extend_from_slice(&px);
            }
        }
        pixels
    }

    #[test]
    fn bright_text_keeps_the_slash_dark_and_the_grey_light() {
        let size = 20;
        let out = bright_text_pass(&slash_over_grey(size));
        assert_eq!(out.len(), size * size * 4);
        let at = |x: usize, y: usize| &out[(y * size + x) * 4..][..4];
        // The 99.5th percentile is the slash: peak 230, threshold 230 - 27 = 203.
        for i in 0..size {
            assert_eq!(at(i, i), [0, 0, 0, 255], "slash at {i}");
        }
        // Inside the block the slash is still the darkest thing there.
        assert_eq!(at(6, 6), [0, 0, 0, 255]);
        // The grey block falls on the white side of the ramp around the threshold...
        let grey = at(5, 7)[0];
        assert_eq!(grey, 152);
        assert!(grey > 128 && at(5, 7) == [grey, grey, grey, 255]);
        // ...and the ground is plain white.
        assert_eq!(at(15, 2), [255, 255, 255, 255]);
        assert_eq!(at(0, 19), [255, 255, 255, 255]);
    }

    #[test]
    fn bright_text_needs_bright_text() {
        // Nothing past 160: the peak floor keeps a dim picture from turning to ink.
        let dim = [90u8, 100, 80, 255].repeat(64);
        assert!(bright_text_pass(&dim).chunks(4).all(|px| px == [255, 255, 255, 255]));
        assert!(bright_text_pass(&[]).is_empty());
    }

    #[test]
    fn passes_are_planned_by_size() {
        use OcrPassName::*;
        // A small snip: upscaled first (the primary), then as it is, then as bright text.
        assert_eq!(image_plan(300, 80, 10_000, true), [Raw2x, Raw1x, Bright2x]);
        // Tiny: 1x is not worth reading.
        assert_eq!(image_plan(40, 18, 10_000, true), [Raw2x, Bright2x]);
        // Many areas: only the primary pass.
        assert_eq!(image_plan(300, 80, 10_000, false), [Raw2x]);
        // Large: read once, as it is.
        assert_eq!(image_plan(1920, 1080, 10_000, true), [Raw1x]);
        // A whole window: all of it, and its top band.
        assert_eq!(window_plan(1920, 1080, 10_000), [Raw1x, TopBand2x]);
        // A small window is upscaled whole, so it has no band of its own.
        assert_eq!(window_plan(800, 450, 10_000), [Raw2x]);
        assert_eq!(
            [Raw1x, Raw2x, Bright2x, TopBand2x, Mlkit].map(OcrPassName::name),
            ["raw1x", "raw2x", "bright2x", "topBand2x", "mlkit"]
        );
    }

    #[test]
    fn the_top_band_is_the_top_fifth_upscaled() {
        assert_eq!(top_band(1920, 1080, 10_000), Some((216, 3840, 432)));
        // A wide window grows only as far as the band's longest side allows.
        assert_eq!(top_band(3840, 2160, 10_000), Some((432, 4096, 461)));
        // Too short to hold a HUD.
        assert_eq!(top_band(1920, 70, 10_000), None);
    }

    #[test]
    fn passes_reach_the_page_with_their_region_and_words() {
        let passes = [
            Pass {
                kind: OcrPassName::Raw2x,
                text: PassText {
                    lines: vec!["388   61/240".into()],
                    words: vec![WordBox {
                        text: "61/240".into(),
                        left: 40.4,
                        top: 2.5,
                        right: 90.0,
                        bottom: 20.2,
                    }],
                },
            },
            Pass {
                kind: OcrPassName::Bright2x,
                text: PassText::default(),
            },
        ];
        assert_eq!(
            serde_json::to_value(passes[0].to_ocr_pass(2)).unwrap(),
            json!({
                "name": "raw2x",
                "region": 2,
                "lines": ["388   61/240"],
                "words": [{ "text": "61/240", "l": 40.0, "t": 3.0, "r": 90.0, "b": 20.0 }],
            })
        );
        assert_eq!(
            serde_json::to_value(passes[1].to_ocr_pass(2)).unwrap(),
            json!({ "name": "bright2x", "region": 2, "lines": [], "words": [] })
        );
        // Words read at twice the size go back to the crop's own pixels.
        let words = unscale_words(passes[0].text.words.clone(), (0.5, 0.5));
        assert_eq!((words[0].left, words[0].right, words[0].bottom), (20.2, 45.0, 10.1));
    }

    fn line(text: &str, left: f32, top: f32, right: f32, bottom: f32) -> LineBox {
        LineBox {
            text: text.into(),
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn side_by_side_lines_read_as_one_row() {
        // A two-column HUD table, given out of order with the values a little lower.
        let lines = arrange_lines(vec![
            line("145/200", 600.0, 104.0, 700.0, 124.0),
            line("Daily Training", 40.0, 150.0, 260.0, 170.0),
            line("Trailblaze Power", 40.0, 100.0, 300.0, 120.0),
            line("400/500", 600.0, 151.0, 700.0, 171.0),
            line("Simulated Universe", 40.0, 220.0, 380.0, 240.0),
        ]);
        assert_eq!(
            lines,
            [
                "Trailblaze Power   145/200",
                "Daily Training   400/500",
                "Simulated Universe"
            ]
        );
    }

    #[test]
    fn stacked_or_distant_lines_stay_apart() {
        // Overlapping horizontally: a line under another, not beside it.
        let stacked = arrange_lines(vec![
            line("Stellar Jade", 40.0, 100.0, 300.0, 120.0),
            line("1,200", 100.0, 108.0, 200.0, 128.0),
        ]);
        assert_eq!(stacked, ["Stellar Jade", "1,200"]);
        // Centres further apart than 0.55 of the shorter height: two rows.
        let rows = arrange_lines(vec![
            line("Echo of War", 40.0, 100.0, 300.0, 120.0),
            line("1/3", 600.0, 112.0, 650.0, 132.0),
        ]);
        assert_eq!(rows, ["Echo of War", "1/3"]);
        // Three columns join left to right.
        let three = arrange_lines(vec![
            line("C", 500.0, 0.0, 520.0, 20.0),
            line("A", 0.0, 0.0, 20.0, 20.0),
            line("B", 250.0, 2.0, 270.0, 22.0),
        ]);
        assert_eq!(three, ["A   B   C"]);
        assert!(arrange_lines(Vec::new()).is_empty());
    }
}
