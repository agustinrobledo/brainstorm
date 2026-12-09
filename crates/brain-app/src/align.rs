//! Lining nodes up. Pure geometry, no GPUI: aligning and distributing a
//! selection, and snapping a dragged selection to the edges and centers of
//! the nodes around it, with the guides that show what it snapped to.

use brain_core::Rect;

/// Which line of each rect the selection lines up on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    CenterX,
    Right,
    Top,
    Middle,
    Bottom,
}

impl Align {
    pub const ALL: [Align; 6] = [Align::Left, Align::CenterX, Align::Right, Align::Top, Align::Middle, Align::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Align::Left => "Align left edges",
            Align::CenterX => "Align centers across",
            Align::Right => "Align right edges",
            Align::Top => "Align top edges",
            Align::Middle => "Align centers down",
            Align::Bottom => "Align bottom edges",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    /// Left to right.
    X,
    /// Top to bottom.
    Y,
}

/// How far each rect moves so they all share the line `how` names. The line
/// is the selection's own: its leftmost left edge, its middle, and so on.
pub fn align(rects: &[Rect], how: Align) -> Vec<(f32, f32)> {
    let Some(all) = rects.iter().copied().reduce(crate::camera::union) else { return Vec::new() };
    rects
        .iter()
        .map(|r| match how {
            Align::Left => (all.x - r.x, 0.),
            Align::CenterX => (all.x + all.w / 2. - (r.x + r.w / 2.), 0.),
            Align::Right => (all.x + all.w - (r.x + r.w), 0.),
            Align::Top => (0., all.y - r.y),
            Align::Middle => (0., all.y + all.h / 2. - (r.y + r.h / 2.)),
            Align::Bottom => (0., all.y + all.h - (r.y + r.h)),
        })
        .collect()
}

/// How far each rect moves so the gaps between them along `axis` are equal.
/// The first and last, in order along the axis, stay where they are. Fewer
/// than three rects have nothing to even out.
pub fn distribute(rects: &[Rect], axis: Axis) -> Vec<(f32, f32)> {
    let mut moves = vec![(0., 0.); rects.len()];
    if rects.len() < 3 {
        return moves;
    }
    let start = |r: &Rect| along(r, axis).0;
    let size = |r: &Rect| along(r, axis).1;
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| start(&rects[a]).total_cmp(&start(&rects[b])));
    let (first, last) = (&rects[order[0]], &rects[order[order.len() - 1]]);
    let span = start(last) + size(last) - start(first);
    let filled: f32 = rects.iter().map(size).sum();
    let gap = (span - filled) / (rects.len() - 1) as f32;
    let mut at = start(first);
    for &i in &order {
        let shift = at - start(&rects[i]);
        moves[i] = match axis {
            Axis::X => (shift, 0.),
            Axis::Y => (0., shift),
        };
        at += size(&rects[i]) + gap;
    }
    moves
}

/// Where `r` starts along `axis`, and how long it is.
fn along(r: &Rect, axis: Axis) -> (f32, f32) {
    match axis {
        Axis::X => (r.x, r.w),
        Axis::Y => (r.y, r.h),
    }
}

/// A line a dragged selection snapped to, in world units: vertical at `x =
/// at` or horizontal at `y = at`, running from `from` to `to` across the
/// selection and every node that shares the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f32,
    pub from: f32,
    pub to: f32,
}

/// The nudge that lines `moving` up with the nearest edge or center of
/// `others`, on each axis on its own, when one is within `reach`, and the
/// guides to draw for it.
pub fn snap(moving: Rect, others: &[Rect], reach: f32) -> (f32, f32, Vec<Guide>) {
    let xs = |r: &Rect| [r.x, r.x + r.w / 2., r.x + r.w];
    let ys = |r: &Rect| [r.y, r.y + r.h / 2., r.y + r.h];
    let dx = nearest(&xs(&moving), others.iter().flat_map(xs), reach);
    let dy = nearest(&ys(&moving), others.iter().flat_map(ys), reach);
    let snapped = Rect { x: moving.x + dx.unwrap_or(0.), y: moving.y + dy.unwrap_or(0.), ..moving };
    let mut guides = Vec::new();
    if dx.is_some() {
        guides.extend(lines(&xs(&snapped), others, xs, |r| (r.y, r.y + r.h), snapped, true));
    }
    if dy.is_some() {
        guides.extend(lines(&ys(&snapped), others, ys, |r| (r.x, r.x + r.w), snapped, false));
    }
    (dx.unwrap_or(0.), dy.unwrap_or(0.), guides)
}

/// How close two lines must be to count as one once snapped.
const SAME_LINE: f32 = 0.01;

/// The smallest shift that puts one of `lines` on one of `targets`, if any is within `reach`.
fn nearest(lines: &[f32; 3], targets: impl Iterator<Item = f32>, reach: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for t in targets {
        for l in lines {
            let d = t - l;
            if d.abs() <= reach && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

/// One guide per line of `snapped` that some of `others` share, spanning them all.
fn lines(
    at: &[f32; 3],
    others: &[Rect],
    of: impl Fn(&Rect) -> [f32; 3],
    span: impl Fn(&Rect) -> (f32, f32),
    snapped: Rect,
    vertical: bool,
) -> Vec<Guide> {
    let mut guides: Vec<Guide> = Vec::new();
    for &line in at {
        let sharing: Vec<&Rect> = others.iter().filter(|r| of(r).iter().any(|l| (l - line).abs() < SAME_LINE)).collect();
        if sharing.is_empty() || guides.iter().any(|g| (g.at - line).abs() < SAME_LINE) {
            continue;
        }
        let (from, to) = sharing.iter().map(|r| span(r)).fold(span(&snapped), |(a, b), (c, d)| (a.min(c), b.max(d)));
        guides.push(Guide { vertical, at: line, from, to });
    }
    guides
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn moved(rects: &[Rect], moves: &[(f32, f32)]) -> Vec<Rect> {
        rects.iter().zip(moves).map(|(r, (dx, dy))| Rect { x: r.x + dx, y: r.y + dy, ..*r }).collect()
    }

    #[test]
    fn aligning_lines_every_rect_up_on_the_selections_own_edge_or_center() {
        let rects = [r(100., 0., 200., 80.), r(40., 300., 100., 120.), r(260., 600., 300., 80.)];
        let left = moved(&rects, &align(&rects, Align::Left));
        assert!(left.iter().all(|r| r.x == 40.), "{left:?}");
        assert_eq!(left.iter().map(|r| r.y).collect::<Vec<_>>(), [0., 300., 600.], "it moves only across");

        let right = moved(&rects, &align(&rects, Align::Right));
        assert!(right.iter().all(|r| r.x + r.w == 560.), "{right:?}");

        let centers = moved(&rects, &align(&rects, Align::CenterX));
        assert!(centers.iter().all(|r| r.x + r.w / 2. == 300.), "{centers:?}");

        let bottoms = moved(&rects, &align(&rects, Align::Bottom));
        assert!(bottoms.iter().all(|r| r.y + r.h == 680.), "{bottoms:?}");
    }

    #[test]
    fn distributing_evens_the_gaps_and_keeps_the_ends_in_place() {
        let rects = [r(0., 0., 100., 50.), r(700., 0., 100., 50.), r(150., 40., 200., 50.)];
        let spread = moved(&rects, &distribute(&rects, Axis::X));
        assert_eq!(spread[0].x, 0.);
        assert_eq!(spread[1].x, 700.);
        assert_eq!(spread[2].x, 300., "the middle one sits with 200 either side");
        assert_eq!(spread[2].y, 40., "it moves only along the axis");
        assert_eq!(distribute(&rects[..2], Axis::X), vec![(0., 0.); 2]);
    }

    #[test]
    fn a_drag_near_an_edge_snaps_onto_it_and_shows_a_guide_across_both() {
        let others = [r(0., 0., 200., 100.)];
        let (dx, dy, guides) = snap(r(4., 300., 120., 60.), &others, 6.);
        assert_eq!((dx, dy), (-4., 0.), "left edges meet; nothing lines up down the page");
        assert_eq!(guides, vec![Guide { vertical: true, at: 0., from: 0., to: 360. }]);
    }

    #[test]
    fn centers_snap_too_and_the_nearest_line_wins() {
        let others = [r(0., 0., 200., 100.), r(400., 0., 100., 100.)];
        let (dx, _, _) = snap(r(43., 300., 120., 60.), &others, 6.);
        assert_eq!(dx, -3., "the center at 103 goes to 100, nearer than the left edge's 43 to 40-odd");
        let (dx, dy, guides) = snap(r(300., 300., 120., 60.), &others, 6.);
        assert_eq!((dx, dy), (0., 0.));
        assert!(guides.is_empty());
    }
}
