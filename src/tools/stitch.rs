//! Long screenshots: the frames of a scrolling region, joined where they
//! overlap, so the page reads as one tall picture.

use crate::layout::RectI;

use super::capture::Shot;

/// Rows a frame must share with the last one to count as the same page.
const LEAST_OVERLAP_ROWS: usize = 6;

/// Stop before the picture gets out of hand.
const MAX_BYTES: usize = 80 << 20;

/// What one frame added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// This many new rows at the bottom.
    Added(usize),
    /// The very same picture again: the page has reached its bottom.
    Still,
    /// The page moved, but no overlap with the last frame was found.
    Lost,
    /// Too tall to keep going.
    Full,
}

pub struct Stitcher {
    w: usize,
    canvas: Vec<u8>,
    h: usize,
    /// Height of the last frame joined (the canvas' bottom rows).
    last_h: usize,
}

impl Stitcher {
    pub fn new(width: i32) -> Stitcher {
        Stitcher { w: width.max(1) as usize, canvas: Vec::new(), h: 0, last_h: 0 }
    }

    pub fn height(&self) -> usize {
        self.h
    }

    /// Adds a `height`-row frame of this width, and says what was new.
    pub fn feed(&mut self, frame: &[u8], height: usize) -> Step {
        debug_assert_eq!(frame.len(), self.w * height * 4);
        if height == 0 {
            return Step::Still;
        }
        let row = self.w * 4;
        if self.h == 0 {
            if frame.len() > MAX_BYTES {
                return Step::Full;
            }
            self.canvas.extend_from_slice(frame);
            self.h = height;
            self.last_h = height;
            return Step::Added(height);
        }
        let prev_h = self.last_h.min(self.h);
        let prev_from = (self.h - prev_h) * row;
        let prev = &self.canvas[prev_from..prev_from + prev_h * row];
        if prev_h == height && frames_match(prev, frame) {
            return Step::Still;
        }
        // 先按行键精确找接缝; 页面重绘后抗锯齿略有不同时, 再用块均值放宽一次。
        let Some(skip) = overlap(prev, prev_h, frame, height, self.w).or_else(|| overlap_fuzzy(prev, prev_h, frame, height, self.w)) else {
            return Step::Lost;
        };
        if skip == 0 {
            return Step::Still;
        }
        if self.canvas.len() + skip * row > MAX_BYTES {
            return Step::Full;
        }
        // The frame's rows below the overlap are the new ones.
        let from = (height - skip) * row;
        self.canvas.extend_from_slice(&frame[from..]);
        self.h += skip;
        self.last_h = height;
        Step::Added(skip)
    }

    /// The canvas as a picture of the region it was taken from.
    pub fn into_shot(self, at: RectI) -> Shot {
        Shot { at: RectI { bottom: at.top + self.h as i32, ..at }, px: self.canvas }
    }
}

/// Two frames of a scrolling page look the same: the page has stopped.
/// A blinking caret or a tiny animation changes a fraction of a percent
/// of the pixels; scrolling changes most of them.
pub fn frames_match(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a == b {
        return true;
    }
    let total = a.len() / 4;
    if total == 0 {
        return true;
    }
    let mut bad = 0usize;
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        if (0..3).any(|k| p[k].abs_diff(q[k]) > 6) {
            bad += 1;
            if bad * 200 > total {
                return false;
            }
        }
    }
    true
}

/// A row reduced to twelve sampled pixels with their channels rounded to
/// sixteen shades: precise enough to tell rows apart, forgiving enough for
/// anti-aliased text drawn a little differently after a scroll.
fn row_key(row: &[u8], w: usize) -> [u64; 3] {
    let mut key = [0u64; 3];
    let samples = 12usize.min(w.max(1));
    for s in 0..samples {
        let x = if samples <= 1 { 0 } else { s * (w - 1) / (samples - 1) };
        let p = &row[x * 4..x * 4 + 3];
        let v = u64::from(p[0] >> 4) | (u64::from(p[1] >> 4) << 4) | (u64::from(p[2] >> 4) << 8);
        let bit = s * 12;
        let (word, off) = (bit / 64, bit % 64);
        key[word] |= v << off;
        if off + 12 > 64 {
            key[word + 1] |= v >> (64 - off);
        }
    }
    key
}

/// How many rows at the bottom of `frame` are new: the top of the frame
/// lines up with the bottom of `prev` shifted up by that many rows.
/// `None`: no overlap found.
fn overlap(prev: &[u8], prev_h: usize, frame: &[u8], frame_h: usize, w: usize) -> Option<usize> {
    if frame_h <= LEAST_OVERLAP_ROWS + 1 || prev_h < frame_h {
        return None;
    }
    let row = w * 4;
    let cur: Vec<[u64; 3]> = (0..frame_h).map(|y| row_key(&frame[y * row..(y + 1) * row], w)).collect();
    let before: Vec<[u64; 3]> = (0..prev_h).map(|y| row_key(&prev[y * row..(y + 1) * row], w)).collect();
    // Rows that are exactly the same at the same screen height did not
    // move: a sticky header, a footer, plain background. They say nothing
    // about where the page went, so they are left out of the match.
    let fixed: Vec<bool> = (0..frame_h).map(|y| frame[y * row..(y + 1) * row] == prev[y * row..(y + 1) * row]).collect();

    // `skip` rows of the frame are new; the rest should match the previous
    // frame shifted up by `skip`.
    let mut best: Option<(usize, usize, usize)> = None;
    for skip in 1..=frame_h - LEAST_OVERLAP_ROWS {
        let shared = frame_h - skip;
        if shared + skip > prev_h {
            continue;
        }
        let mut same = 0usize;
        let mut compared = 0usize;
        for i in 0..shared {
            if fixed[i] {
                continue;
            }
            compared += 1;
            if cur[i] == before[i + skip] {
                same += 1;
            }
        }
        // Nearly every moving row: a scroll; a few: a coincidence. The best
        // share of a candidate wins: a true seam matches all its rows.
        if compared < LEAST_OVERLAP_ROWS || same * 10 < compared * 9 {
            continue;
        }
        let better = match best {
            None => true,
            Some((_, s, c)) => same * c > s * compared || (same * c == s * compared && compared > c),
        };
        if better {
            best = Some((skip, same, compared));
        }
    }
    let (skip, _, _) = best?;
    let shared = frame_h - skip;
    // The rows themselves, not just their samples, where the seam is.
    let matching: Vec<usize> = (0..shared).filter(|&i| !fixed[i] && cur[i] == before[i + skip]).collect();
    if matching.is_empty() {
        return None;
    }
    let picks: Vec<usize> = if matching.len() <= 5 {
        matching
    } else {
        (0..5).map(|n| matching[n * (matching.len() - 1) / 4]).collect()
    };
    let agree = picks
        .iter()
        .filter(|&&i| rows_agree(&frame[i * row..(i + 1) * row], &prev[(i + skip) * row..(i + skip + 1) * row]))
        .count();
    if agree * 2 < picks.len() {
        return None;
    }
    Some(skip)
}

/// A row averaged into blocks of columns: robust to the subpixel
/// anti-aliasing differences a redraw after scrolling brings.
const BLOCKS: usize = 24;

fn row_blocks(row: &[u8], w: usize) -> [u8; BLOCKS * 3] {
    let mut out = [0u8; BLOCKS * 3];
    let w = w.max(1);
    for b in 0..BLOCKS {
        let x0 = b * w / BLOCKS;
        let x1 = (((b + 1) * w / BLOCKS).max(x0 + 1)).min(w);
        let (mut r, mut g, mut bl, mut n) = (0u32, 0u32, 0u32, 0u32);
        for x in x0..x1 {
            let p = &row[x * 4..x * 4 + 3];
            r += u32::from(p[0]);
            g += u32::from(p[1]);
            bl += u32::from(p[2]);
            n += 1;
        }
        let n = n.max(1);
        out[b * 3] = (r / n) as u8;
        out[b * 3 + 1] = (g / n) as u8;
        out[b * 3 + 2] = (bl / n) as u8;
    }
    out
}

/// Two rows are the same picture: most blocks within a few shades. Text
/// redrawn at a subpixel offset shifts block means by a little, not a lot.
fn blocks_alike(a: &[u8; BLOCKS * 3], b: &[u8; BLOCKS * 3]) -> bool {
    let mut bad = 0usize;
    for i in 0..BLOCKS {
        let (p, q) = (&a[i * 3..i * 3 + 3], &b[i * 3..i * 3 + 3]);
        if (0..3).any(|k| p[k].abs_diff(q[k]) > 12) {
            bad += 1;
            if bad * 10 > BLOCKS * 3 {
                return false;
            }
        }
    }
    true
}

/// The second chance at `overlap`: block averages instead of exact row
/// keys, so a frame redrawn with slightly different anti-aliasing (a
/// fractional-DPI scroll, a fresh paint) still finds its seam.
fn overlap_fuzzy(prev: &[u8], prev_h: usize, frame: &[u8], frame_h: usize, w: usize) -> Option<usize> {
    if frame_h <= LEAST_OVERLAP_ROWS + 1 || prev_h < frame_h {
        return None;
    }
    let row = w * 4;
    let cur: Vec<[u8; BLOCKS * 3]> = (0..frame_h).map(|y| row_blocks(&frame[y * row..(y + 1) * row], w)).collect();
    let before: Vec<[u8; BLOCKS * 3]> = (0..prev_h).map(|y| row_blocks(&prev[y * row..(y + 1) * row], w)).collect();
    let fixed: Vec<bool> = (0..frame_h).map(|y| frame[y * row..(y + 1) * row] == prev[y * row..(y + 1) * row]).collect();
    let mut best: Option<(usize, usize, usize)> = None;
    for skip in 1..=frame_h - LEAST_OVERLAP_ROWS {
        let shared = frame_h - skip;
        if shared + skip > prev_h {
            continue;
        }
        let mut same = 0usize;
        let mut compared = 0usize;
        for i in 0..shared {
            if fixed[i] {
                continue;
            }
            compared += 1;
            if blocks_alike(&cur[i], &before[i + skip]) {
                same += 1;
            }
        }
        if compared < LEAST_OVERLAP_ROWS || same * 20 < compared * 17 {
            continue;
        }
        let better = match best {
            None => true,
            Some((_, s, c)) => same * c > s * compared || (same * c == s * compared && compared > c),
        };
        if better {
            best = Some((skip, same, compared));
        }
    }
    best.map(|(skip, _, _)| skip)
}

/// The same picture within a few shades (scrolling captions come and go,
/// and subpixel text is drawn a little differently after a scroll).
fn rows_agree(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let n = a.len() / 4;
    let samples = n.min(32);
    let mut bad = 0usize;
    for s in 0..samples {
        let x = if samples <= 1 { 0 } else { s * (n - 1) / (samples - 1) };
        let (p, q) = (&a[x * 4..x * 4 + 3], &b[x * 4..x * 4 + 3]);
        if (0..3).any(|k| p[k].abs_diff(q[k]) > 24) {
            bad += 1;
        }
    }
    bad * 6 <= samples
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 6;

    /// A page of `rows` rows, each one colour of its own.
    fn page(rows: usize) -> Vec<u8> {
        let mut px = Vec::with_capacity(W * rows * 4);
        for y in 0..rows {
            for x in 0..W {
                px.extend([y as u8, (x as u8) * 30, 0x40, 0xFF]);
            }
        }
        px
    }

    fn frame_of(doc: &[u8], from: usize, rows: usize) -> Vec<u8> {
        doc[from * W * 4..(from + rows) * W * 4].to_vec()
    }

    #[test]
    fn the_rows_below_the_overlap_are_the_new_ones() {
        let doc = page(220);
        let mut s = Stitcher::new(W as i32);
        assert_eq!(s.feed(&frame_of(&doc, 0, 100), 100), Step::Added(100));
        assert_eq!(s.feed(&frame_of(&doc, 60, 100), 100), Step::Added(60));
        assert_eq!(s.height(), 160);
        let shot = s.into_shot(RectI { left: 10, top: 20, right: 10 + W as i32, bottom: 0 });
        assert_eq!(shot.at.bottom, 180, "the region grows downwards");
        assert_eq!(shot.px, doc[..160 * W * 4], "one straight page, no seams");
    }

    #[test]
    fn a_click_without_scrolling_adds_nothing() {
        let doc = page(60);
        let mut s = Stitcher::new(W as i32);
        let first = frame_of(&doc, 0, 40);
        assert_eq!(s.feed(&first, 40), Step::Added(40));
        assert_eq!(s.feed(&first, 40), Step::Still);
        assert_eq!(s.height(), 40);
    }

    #[test]
    fn a_frame_of_another_page_is_no_scroll() {
        let mut s = Stitcher::new(W as i32);
        assert_eq!(s.feed(&page(40), 40), Step::Added(40));
        let mut other = page(40);
        for p in other.chunks_exact_mut(4) {
            p[0] = p[0].wrapping_mul(7);
        }
        assert_eq!(s.feed(&other, 40), Step::Lost);
        assert_eq!(s.height(), 40);
    }

    #[test]
    fn furniture_wider_than_tall_does_not_confuse_the_seam() {
        // A sticky footer row repeats on every frame; the page still moves.
        let doc = page(220);
        let mut s = Stitcher::new(W as i32);
        let mut top = frame_of(&doc, 0, 100);
        top.extend_from_slice(&doc[0..W * 4]); // footer mimicking row 0
        assert_eq!(s.feed(&top, 101), Step::Added(101));
        let mut next = frame_of(&doc, 55, 100);
        next.extend_from_slice(&doc[0..W * 4]);
        assert_eq!(s.feed(&next, 101), Step::Added(55));
    }

    #[test]
    fn a_sticky_header_is_ignored_and_the_page_still_joins() {
        // Six fixed header rows on top of a page that scrolls down by 30.
        let doc = page(220);
        let header = frame_of(&doc, 0, 6);
        let frame = |from: usize| {
            let mut f = header.clone();
            f.extend_from_slice(&frame_of(&doc, from, 94));
            f
        };
        let mut s = Stitcher::new(W as i32);
        assert_eq!(s.feed(&frame(0), 100), Step::Added(100));
        assert_eq!(s.feed(&frame(30), 100), Step::Added(30));
        assert_eq!(s.feed(&frame(60), 100), Step::Added(30));
        assert_eq!(s.height(), 160);
        // The header once at the top, then the page without holes.
        let mut whole = header.clone();
        whole.extend_from_slice(&doc[..154 * W * 4]);
        assert_eq!(s.canvas, whole);
    }

    #[test]
    fn a_small_caret_blink_does_not_look_like_scrolling() {
        let doc = page(80);
        let mut s = Stitcher::new(W as i32);
        let first = frame_of(&doc, 0, 40);
        assert_eq!(s.feed(&first, 40), Step::Added(40));
        let mut second = first.clone();
        // One pixel changes (a caret or a tiny animation).
        second[3] ^= 0xFF;
        assert_eq!(s.feed(&second, 40), Step::Still);
        assert_eq!(s.height(), 40);
    }

    #[test]
    fn a_frame_redrawn_with_slightly_different_shades_still_joins() {
        // Rows far apart in colour, like text lines on a page.
        let w = 40usize;
        let doc: Vec<u8> = (0..220)
            .flat_map(|y| {
                (0..w).flat_map(move |x| [((y * 13) % 251) as u8, ((y * 7 + x * 3) % 251) as u8, ((y * 5) % 251) as u8, 0xFF])
            })
            .collect();
        let frame = |from: usize| doc[from * w * 4..(from + 100) * w * 4].to_vec();
        let mut s = Stitcher::new(w as i32);
        assert_eq!(s.feed(&frame(0), 100), Step::Added(100));
        // Scrolled 40 rows, every pixel nudged a shade or two as a fresh paint would.
        let mut next = frame(40);
        for (i, p) in next.chunks_exact_mut(4).enumerate() {
            p[0] = p[0].wrapping_add((i % 3) as u8 + 1);
            p[1] = p[1].wrapping_add(((i / 7) % 3) as u8 + 1);
        }
        assert_eq!(s.feed(&next, 100), Step::Added(40));
        assert_eq!(s.height(), 140);
    }

    #[test]
    fn the_picture_stops_before_it_does_not_fit() {
        // A page that scrolls two rows under each eight-row frame.
        let w = 400usize;
        let make = |top: usize| {
            let mut f = Vec::with_capacity(w * 8 * 4);
            for i in 0..8 {
                let y = ((top + i) * 4 % 251) as u8;
                for p in 0..w {
                    f.extend([y, (p % 13) as u8 * 15, 0x40, 0xFF]);
                }
            }
            f
        };
        let mut s = Stitcher::new(w as i32);
        let mut fed = 0;
        loop {
            let expected = if fed == 0 { 8 } else { 2 };
            match s.feed(&make(fed * 2), 8) {
                Step::Full => break,
                Step::Added(n) => assert_eq!(n, expected, "one frame, then two rows a step"),
                Step::Still | Step::Lost => panic!("the test page moves every round"),
            }
            fed += 1;
            assert!(fed < 100_000, "the cap was never reached");
        }
        assert!(s.canvas.len() <= MAX_BYTES);
    }
}
