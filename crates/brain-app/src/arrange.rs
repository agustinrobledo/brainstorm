//! Where notes go when they are grouped by topic. Pure geometry, no GPUI: each
//! topic becomes a framed grid of its notes, the frames are laid out in shelf
//! rows, and the whole arrangement starts where the notes were or, when
//! something is in the way, in the nearest free spot.

use crate::interaction::intersects;
use brain_core::{GAP, GROUP_HEADER, GROUP_PAD, Rect, free_spot_near, group_rect_around};

/// Clear space between the notes of a topic.
const NOTE_GAP: f32 = GROUP_PAD;

pub struct Arrangement {
    /// The new rect of every note, in the order the topics and their notes came in.
    pub notes: Vec<Vec<Rect>>,
    /// The frame of each topic, framing exactly its notes with the group padding.
    pub groups: Vec<Rect>,
}

/// Lays out `topics`, each the current rects of its notes (their sizes are kept),
/// clear of `stationary`, the rects of every node that stays put.
pub fn arrange(topics: &[Vec<Rect>], stationary: &[Rect]) -> Arrangement {
    let blocks: Vec<Block> = topics.iter().map(|rects| block(rects)).collect();
    let Some(bounds) = topics.iter().flatten().copied().reduce(crate::camera::union) else {
        return Arrangement { notes: Vec::new(), groups: Vec::new() };
    };
    let sizes: Vec<(f32, f32)> = blocks.iter().map(|b| (b.group.w, b.group.h)).collect();
    let shelves = shelves(&sizes);
    let (width, height) = shelves
        .iter()
        .zip(&sizes)
        .fold((0.0_f32, 0.0_f32), |(w, h), (at, size)| (w.max(at.0 + size.0), h.max(at.1 + size.1)));
    let (x, y) = place((width, height), bounds, stationary);
    let moved = |r: Rect, at: (f32, f32)| Rect { x: r.x + x + at.0, y: r.y + y + at.1, ..r };
    Arrangement {
        notes: blocks.iter().zip(&shelves).map(|(b, &at)| b.notes.iter().map(|&r| moved(r, at)).collect()).collect(),
        groups: blocks.iter().zip(&shelves).map(|(b, &at)| moved(b.group, at)).collect(),
    }
}

/// One topic with its group frame at (0, 0).
struct Block {
    notes: Vec<Rect>,
    group: Rect,
}

pub fn columns(count: usize) -> usize {
    (count as f32).sqrt().ceil() as usize
}

fn block(rects: &[Rect]) -> Block {
    let cols = columns(rects.len()).max(1);
    let mut reading: Vec<usize> = (0..rects.len()).collect();
    reading.sort_by(|&a, &b| rects[a].y.total_cmp(&rects[b].y).then(rects[a].x.total_cmp(&rects[b].x)));
    let mut widths = vec![0.0_f32; cols];
    let mut heights = vec![0.0_f32; rects.len().div_ceil(cols)];
    for (slot, &i) in reading.iter().enumerate() {
        widths[slot % cols] = widths[slot % cols].max(rects[i].w);
        heights[slot / cols] = heights[slot / cols].max(rects[i].h);
    }
    let (lefts, tops) = (offsets(&widths), offsets(&heights));
    let mut notes = rects.to_vec();
    for (slot, &i) in reading.iter().enumerate() {
        notes[i] = Rect { x: GROUP_PAD + lefts[slot % cols], y: GROUP_HEADER + tops[slot / cols], ..rects[i] };
    }
    let content = Rect {
        x: GROUP_PAD,
        y: GROUP_HEADER,
        w: lefts[cols - 1] + widths[cols - 1],
        h: tops[tops.len() - 1] + heights[heights.len() - 1],
    };
    let group = group_rect_around(&[content]).expect("one rect");
    Block { notes, group }
}

/// Where each track starts when the tracks are `NOTE_GAP` apart.
fn offsets(sizes: &[f32]) -> Vec<f32> {
    let mut at = 0.0;
    sizes
        .iter()
        .map(|size| {
            let start = at;
            at += size + NOTE_GAP;
            start
        })
        .collect()
}

/// Top-left of each box when they are set left to right in rows of about the
/// width that makes the whole roughly square, `GAP` apart.
fn shelves(sizes: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let area: f32 = sizes.iter().map(|(w, h)| (w + GAP) * (h + GAP)).sum();
    let widest = sizes.iter().map(|s| s.0).fold(0.0, f32::max);
    let limit = area.sqrt().max(widest);
    let (mut x, mut y, mut row) = (0.0_f32, 0.0_f32, 0.0_f32);
    sizes
        .iter()
        .map(|&(w, h)| {
            if x > 0.0 && x + w > limit {
                (x, y, row) = (0.0, y + row + GAP, 0.0);
            }
            let at = (x, y);
            x += w + GAP;
            row = row.max(h);
            at
        })
        .collect()
}

/// Top-left for an arrangement of `size`: the top-left of `bounds` when that is
/// clear by `GAP`, else the nearest free spot, else past everything.
pub(crate) fn place(size: (f32, f32), bounds: Rect, stationary: &[Rect]) -> (f32, f32) {
    let clear = |(x, y): (f32, f32)| {
        let at = Rect { x, y, w: size.0, h: size.1 };
        stationary.iter().all(|o| {
            !intersects(at, Rect { x: o.x - GAP, y: o.y - GAP, w: o.w + 2.0 * GAP, h: o.h + 2.0 * GAP })
        })
    };
    [(bounds.x, bounds.y), free_spot_near(stationary, bounds, size)]
        .into_iter()
        .find(|&at| clear(at))
        .unwrap_or_else(|| {
            // `free_spot_near` gives up near the anchor when the grid around it is full.
            let right = stationary.iter().map(|o| o.x + o.w).fold(bounds.x, f32::max);
            (right + GAP, bounds.y)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(x: f32, y: f32) -> Rect {
        Rect { x, y, w: 280.0, h: 180.0 }
    }

    /// Notes on a loose diagonal, so reading order is easy to tell.
    fn topic(count: usize, left: f32) -> Vec<Rect> {
        (0..count).map(|i| note(left + 10.0 * i as f32, 100.0 + 200.0 * i as f32)).collect()
    }

    fn all(a: &Arrangement) -> Vec<Rect> {
        a.notes.iter().flatten().chain(&a.groups).copied().collect()
    }

    fn pad_inside(group: Rect, note: Rect) -> bool {
        note.x >= group.x + GROUP_PAD
            && note.y >= group.y + GROUP_HEADER
            && note.x + note.w <= group.x + group.w - GROUP_PAD
            && note.y + note.h <= group.y + group.h - GROUP_PAD
    }

    #[test]
    fn two_topics_get_framed_grids() {
        let topics = [topic(3, 0.0), topic(4, 600.0)];
        let a = arrange(&topics, &[]);
        assert_eq!((a.notes[0].len(), a.notes[1].len(), a.groups.len()), (3, 4, 2));
        for (notes, &group) in a.notes.iter().zip(&a.groups) {
            for &n in notes {
                assert!(pad_inside(group, n), "{n:?} in {group:?}");
            }
        }
    }

    #[test]
    fn notes_never_overlap_each_other_and_groups_never_overlap_each_other() {
        let a = arrange(&[topic(3, 0.0), topic(4, 600.0)], &[]);
        let notes: Vec<Rect> = a.notes.iter().flatten().copied().collect();
        for (i, x) in notes.iter().enumerate() {
            for y in &notes[i + 1..] {
                assert!(!intersects(*x, *y), "{x:?} overlaps {y:?}");
            }
        }
        assert!(!intersects(a.groups[0], a.groups[1]));
    }

    #[test]
    fn three_and_four_notes_use_two_columns_filled_row_by_row() {
        assert_eq!((columns(1), columns(2), columns(3), columns(4), columns(5), columns(9), columns(10)), (1, 2, 2, 2, 3, 3, 4));
        for count in [3, 4] {
            let a = arrange(&[topic(count, 0.0)], &[]);
            let mut columns: Vec<f32> = a.notes[0].iter().map(|r| r.x).collect();
            columns.sort_by(f32::total_cmp);
            columns.dedup();
            assert_eq!(columns.len(), 2, "{count} notes");
            // Reading order was top to bottom, so note i sits at slot i.
            let xs: Vec<f32> = a.notes[0].iter().map(|r| r.x).collect();
            assert_eq!(xs[0], xs[2]);
            if count == 4 {
                assert_eq!(xs[1], xs[3]);
            }
            assert!(a.notes[0][1].x > a.notes[0][0].x && a.notes[0][1].y == a.notes[0][0].y);
            assert!(a.notes[0][2].y > a.notes[0][0].y);
        }
    }

    #[test]
    fn reading_order_follows_the_original_position_not_the_input_order() {
        let a = arrange(&[vec![note(500.0, 300.0), note(0.0, 0.0), note(300.0, 0.0), note(0.0, 300.0)]], &[]);
        let r = &a.notes[0];
        assert!(r[1].x < r[2].x && r[1].y == r[2].y, "top row is the two top notes, left first");
        assert!(r[3].x < r[0].x && r[3].y == r[0].y, "bottom row follows");
        assert!(r[3].y > r[1].y);
    }

    #[test]
    fn the_arrangement_starts_at_the_original_top_left_when_nothing_is_in_the_way() {
        let topics = [topic(3, 300.0), topic(4, 900.0)];
        let far = [Rect { x: 5000.0, y: 5000.0, w: 100.0, h: 100.0 }];
        let a = arrange(&topics, &far);
        let left = a.groups.iter().map(|g| g.x).fold(f32::MAX, f32::min);
        let top = a.groups.iter().map(|g| g.y).fold(f32::MAX, f32::min);
        assert_eq!((left, top), (300.0, 100.0));
    }

    #[test]
    fn a_stationary_node_in_the_way_moves_the_arrangement_clear_of_it() {
        let topics = [topic(3, 0.0), topic(4, 600.0)];
        let blockers = [Rect { x: 100.0, y: 150.0, w: 280.0, h: 180.0 }, Rect { x: 0.0, y: 700.0, w: 900.0, h: 300.0 }];
        let a = arrange(&topics, &blockers);
        for g in &a.groups {
            for b in &blockers {
                assert!(!intersects(*g, *b), "{g:?} overlaps {b:?}");
            }
        }
        assert!(a.groups[0].x != 0.0 || a.groups[0].y != 100.0, "it moved");
        assert_eq!(all(&a).len(), 9);
    }

    #[test]
    fn a_board_with_no_free_slot_nearby_still_gets_a_clear_spot() {
        let wall: Vec<Rect> = (0..40).map(|i| Rect { x: -3000.0 + 160.0 * i as f32, y: -3000.0, w: 120.0, h: 7000.0 }).collect();
        let a = arrange(&[topic(3, 0.0), topic(4, 600.0)], &wall);
        for g in &a.groups {
            assert!(wall.iter().all(|w| !intersects(*g, *w)), "{g:?}");
        }
    }

    #[test]
    fn a_topic_of_mixed_sizes_keeps_every_size_and_stays_inside_its_frame() {
        let tall = Rect { x: 0.0, y: 0.0, w: 320.0, h: 400.0 };
        let wide = Rect { x: 400.0, y: 0.0, w: 200.0, h: 120.0 };
        let a = arrange(&[vec![tall, wide, note(0.0, 500.0)]], &[]);
        assert_eq!((a.notes[0][0].w, a.notes[0][0].h), (320.0, 400.0));
        assert_eq!((a.notes[0][1].w, a.notes[0][1].h), (200.0, 120.0));
        for &n in &a.notes[0] {
            assert!(pad_inside(a.groups[0], n));
        }
        assert!(!intersects(a.notes[0][0], a.notes[0][1]));
    }

    #[test]
    fn many_topics_wrap_into_rows_instead_of_one_long_strip() {
        let topics: Vec<Vec<Rect>> = (0..6).map(|i| topic(4, 700.0 * i as f32)).collect();
        let a = arrange(&topics, &[]);
        let right = a.groups.iter().map(|g| g.x + g.w).fold(f32::MIN, f32::max);
        let bottom = a.groups.iter().map(|g| g.y + g.h).fold(f32::MIN, f32::max);
        let (left, top) = (a.groups.iter().map(|g| g.x).fold(f32::MAX, f32::min), a.groups.iter().map(|g| g.y).fold(f32::MAX, f32::min));
        assert!((right - left) < 2.0 * (bottom - top) && (bottom - top) < 2.0 * (right - left), "{} by {}", right - left, bottom - top);
    }

    #[test]
    fn nothing_to_arrange_is_an_empty_arrangement() {
        let a = arrange(&[], &[note(0.0, 0.0)]);
        assert!(a.notes.is_empty() && a.groups.is_empty());
    }
}
