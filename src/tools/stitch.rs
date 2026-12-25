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
    /// Nothing new: a click, or the overlap could not be found.
    Still,
    /// Too tall to keep going.
    Full,
}

pub struct Stitcher {
    w: usize,
    canvas: Vec<u8>,
    h: usize,
}

impl Stitcher {
    pub fn new(width: i32) -> Stitcher {
        Stitcher { w: width.max(1) as usize, canvas: Vec::new(), h: 0 }
    }

    pub fn height(&self) -> usize {
        self.h
    }

    /// Adds a `height`-row frame of this width, and says what was new.
    pub fn feed(&mut self, frame: &[u8], height: usize) -> Step {
        debug_assert_eq!(frame.len(), self.w * height * 4);
        if self.h == 0 {
            if frame.len() > MAX_BYTES {
                return Step::Full;
            }
            self.canvas.extend_from_slice(frame);
            self.h = height;
            return Step::Added(height);
        }
        let Some(skip) = overlap(&self.canvas, self.h, frame, height, self.w) else { return Step::Still };
        if self.canvas.len() + skip * self.w * 4 > MAX_BYTES {
            return Step::Full;
        }
        // The frame's rows below the overlap are the new ones.
        let from = (height - skip) * self.w * 4;
        self.canvas.extend_from_slice(&frame[from..]);
        self.h += skip;
        if skip == 0 { Step::Still } else { Step::Added(skip) }
    }

    /// The canvas as a picture of the region it was taken from.
    pub fn into_shot(self, at: RectI) -> Shot {
        Shot { at: RectI { bottom: at.top + self.h as i32, ..at }, px: self.canvas }
    }
}

/// How many rows of `frame` are already at the bottom of the canvas.
/// `None`: nothing of the frame was there.
fn overlap(canvas: &[u8], canvas_h: usize, frame: &[u8], frame_h: usize, w: usize) -> Option<usize> {
    if frame_h <= LEAST_OVERLAP_ROWS {
        return None;
    }
    // The very same picture: a click, or a page that stopped.
    if canvas.len() >= frame.len() && canvas[canvas.len() - frame.len()..] == *frame {
        return None;
    }
    let row = w * 4;
    // A cheap signature of a row: about sixteen of its pixels.
    let sign = |px: &[u8]| -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let step = (row / 4).div_ceil(16).max(1) * 4;
        let mut i = 0;
        while i < row {
            h ^= u64::from(px[i]);
            h = h.wrapping_mul(0x100_0000_01b3);
            i += step;
        }
        h
    };
    let frame_signs: Vec<u64> = (0..frame_h).map(|y| sign(&frame[y * row..(y + 1) * row])).collect();
    let tail_h = frame_h.saturating_sub(1).min(canvas_h);
    let tail: Vec<u64> = (0..tail_h).map(|y| sign(&canvas[(canvas_h - tail_h + y) * row..][..row])).collect();

    // `skip` rows of the frame are new; the rest should match the canvas' end.
    let mut best: Option<(usize, usize, usize)> = None;
    for skip in 1..=frame_h - LEAST_OVERLAP_ROWS {
        let shared = frame_h - skip;
        if shared > tail_h {
            continue;
        }
        let same = (0..shared).filter(|i| frame_signs[*i] == tail[tail_h - shared + i]).count();
        // Nearly every row: a scroll; a few: a coincidence. The best
        // share of a candidate wins: a true seam matches all its rows.
        if same >= LEAST_OVERLAP_ROWS.min(shared) && same + 1 >= shared * 9 / 10 + 1 {
            let better = best.is_none_or(|(_, s, sh)| same * sh > s * shared || (same * sh == s * shared && skip < sh));
            if better {
                best = Some((skip, same, shared));
            }
        }
    }
    let (skip, _, shared) = best?;
    // The rows themselves, not just their signatures, where the seam is
    // (the last row may be a footer that never moves).
    let checks: Vec<usize> = if shared <= 2 { (0..shared).collect() } else { vec![0, shared / 2, shared - 2] };
    for i in checks {
        let a = &frame[i * row..][..row];
        let b = &canvas[(canvas_h - shared + i) * row..][..row];
        if !rows_agree(a, b) {
            return None;
        }
    }
    Some(skip)
}

/// The same picture within a few shades (scrolling captions come and go).
fn rows_agree(a: &[u8], b: &[u8]) -> bool {
    let mut bad = 0;
    let mut total = 0;
    for (x, y) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        total += 1;
        if (0..3).any(|k| x[k].abs_diff(y[k]) > 2) {
            bad += 1;
        }
    }
    bad * 20 <= total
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
        assert_eq!(s.feed(&other, 40), Step::Still);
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
                Step::Still => panic!("the test page moves every round"),
            }
            fed += 1;
            assert!(fed < 100_000, "the cap was never reached");
        }
        assert!(s.canvas.len() <= MAX_BYTES);
    }
}