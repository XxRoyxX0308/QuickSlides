//! The geometry of dragging: resizing, turning, and lining things up with each other.
//! All places are in points on the slide.

use crate::scene::Frame;
use crate::shapes::Geometry;
use tiny_skia::PathSegment;

pub type Point = (f64, f64);

/// The eight places around a frame to pull it by: -1, 0 and 1 for left, middle and right, and
/// the same from top to bottom.
pub const HANDLES: [(i8, i8); 8] =
    [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

const SMALLEST: f64 = 2.0;

fn turned_by((x, y): Point, degrees: f64) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

/// Where a handle is on the slide.
pub fn handle_place(frame: &Frame, (hx, hy): (i8, i8)) -> Point {
    let (cx, cy) = frame.center();
    let (dx, dy) = turned_by((hx as f64 * frame.w / 2.0, hy as f64 * frame.h / 2.0), frame.turn);
    (cx + dx, cy + dy)
}

/// The frame after a handle has been pulled to a point. The opposite side stays where it is.
pub fn resized(frame: &Frame, handle: (i8, i8), to: Point, keeps_shape: bool) -> Frame {
    let (hx, hy) = (handle.0 as f64, handle.1 as f64);
    let fixed = handle_place(frame, (-handle.0, -handle.1));
    let pull = turned_by((to.0 - fixed.0, to.1 - fixed.1), -frame.turn);
    let mut w = if hx == 0.0 { frame.w } else { (pull.0 * hx).max(SMALLEST) };
    let mut h = if hy == 0.0 { frame.h } else { (pull.1 * hy).max(SMALLEST) };
    if keeps_shape && hx != 0.0 && hy != 0.0 && frame.w > 0.0 && frame.h > 0.0 {
        let scale = (w / frame.w).max(h / frame.h);
        (w, h) = (frame.w * scale, frame.h * scale);
    }
    let (dx, dy) = turned_by((hx * w / 2.0, hy * h / 2.0), frame.turn);
    Frame { x: fixed.0 + dx - w / 2.0, y: fixed.1 + dy - h / 2.0, w, h, ..*frame }
}

/// The frame turned so that its top points to a place. Close to a multiple of 15 degrees, it
/// snaps there.
pub fn turned(frame: &Frame, to: Point, snaps: bool) -> Frame {
    let (cx, cy) = frame.center();
    let mut turn = (to.1 - cy).atan2(to.0 - cx).to_degrees() + 90.0;
    let step = (turn / 15.0).round() * 15.0;
    if snaps && (turn - step).abs() < 3.0 {
        turn = step;
    }
    Frame { turn: (turn.rem_euclid(360.0) * 10.0).round() / 10.0, ..*frame }
}

/// Where a line starts and ends.
pub fn line_ends(frame: &Frame) -> (Point, Point) {
    let (cx, cy) = frame.center();
    let dx = if frame.flip_h { -frame.w } else { frame.w } / 2.0;
    let dy = if frame.flip_v { -frame.h } else { frame.h } / 2.0;
    let (dx, dy) = turned_by((dx, dy), frame.turn);
    ((cx - dx, cy - dy), (cx + dx, cy + dy))
}

pub fn line_between(start: Point, end: Point) -> Frame {
    Frame {
        x: start.0.min(end.0),
        y: start.1.min(end.1),
        w: (end.0 - start.0).abs(),
        h: (end.1 - start.1).abs(),
        turn: 0.0,
        flip_h: end.0 < start.0,
        flip_v: end.1 < start.1,
    }
}

/// The point at the same distance, but with the line at a multiple of 15 degrees.
pub fn straightened(from: Point, to: Point) -> Point {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let angle = (dy.atan2(dx).to_degrees() / 15.0).round() * 15.0;
    let (dx, dy) = turned_by((dx.hypot(dy), 0.0), angle);
    (from.0 + dx, from.1 + dy)
}

/// The frame of a picture after its edges are cut off differently: what stays visible stays where
/// it is. Crops are left, top, right and bottom, as shares of the whole picture.
pub fn cropped(frame: &Frame, old: [f64; 4], new: [f64; 4]) -> Frame {
    let whole_w = frame.w / (1.0 - old[0] - old[2]).max(0.01);
    let whole_h = frame.h / (1.0 - old[1] - old[3]).max(0.01);
    let mut moved = [0, 1, 2, 3].map(|side| new[side] - old[side]);
    if frame.flip_h {
        moved.swap(0, 2);
    }
    if frame.flip_v {
        moved.swap(1, 3);
    }
    let middle = ((moved[0] - moved[2]) * whole_w / 2.0, (moved[1] - moved[3]) * whole_h / 2.0);
    let (dx, dy) = turned_by(middle, frame.turn);
    let w = frame.w - (moved[0] + moved[2]) * whole_w;
    let h = frame.h - (moved[1] + moved[3]) * whole_h;
    let (cx, cy) = frame.center();
    Frame { x: cx + dx - w / 2.0, y: cy + dy - h / 2.0, w, h, ..*frame }
}

/// Always leaves a bit of the picture: the side that has changed gives way.
pub fn limited_crop(mut new: [f64; 4], old: [f64; 4]) -> [f64; 4] {
    for side in 0..4 {
        let other = new[(side + 2) % 4];
        if new[side] != old[side] {
            new[side] = new[side].min(0.95 - other);
        }
    }
    new
}

/// A line that shows what something is lined up with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub is_upright: bool,
    pub at: f64,
}

/// What things can be lined up with: the edges and the middle of the slide and of other things.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    x: Vec<f64>,
    y: Vec<f64>,
}

impl Marks {
    pub fn new(size: (f64, f64), others: impl Iterator<Item = Frame>) -> Marks {
        let mut marks = Marks {
            x: vec![0.0, size.0 / 2.0, size.0],
            y: vec![0.0, size.1 / 2.0, size.1],
        };
        for frame in others {
            let [left, top, right, bottom] = frame.bounds();
            marks.x.extend([left, (left + right) / 2.0, right]);
            marks.y.extend([top, (top + bottom) / 2.0, bottom]);
        }
        marks
    }

    pub fn add(&mut self, point: Point) {
        self.x.push(point.0);
        self.y.push(point.1);
    }

    /// How far to move so that one of the places meets a mark within reach.
    fn nearest(marks: &[f64], places: &[f64], reach: f64) -> Option<(f64, f64)> {
        let pairs = places.iter().flat_map(|p| marks.iter().map(move |m| (m - p, *m)));
        pairs
            .filter(|(off, _)| off.abs() <= reach)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    }

    /// Finds the small move that lines up a box or a point, and the guides to show.
    pub fn snap(&self, x: &[f64], y: &[f64], reach: f64) -> (Point, Vec<Guide>) {
        let mut guides = Vec::new();
        let mut find = |marks: &[f64], places: &[f64], is_upright: bool| {
            let Some((off, at)) = Marks::nearest(marks, places, reach) else { return 0.0 };
            guides.push(Guide { is_upright, at });
            off
        };
        ((find(&self.x, x, true), find(&self.y, y, false)), guides)
    }
}

/// The outline of a shape as straight pieces, which is close enough for a mouse and for icons.
pub fn pieces(geometry: &Geometry) -> Vec<Vec<Point>> {
    let at = |p: tiny_skia::Point| (p.x as f64, p.y as f64);
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let curve = |lines: &mut Vec<Vec<Point>>, points: [Point; 3]| {
        let Some(line) = lines.last_mut() else { return };
        let Some(&start) = line.last() else { return };
        for i in 1..=8 {
            let t = i as f64 / 8.0;
            let s = 1.0 - t;
            let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let all = [start, points[0], points[1], points[2]];
            let sum = |pick: fn(&Point) -> f64| all.iter().zip(weights).map(|(p, w)| pick(p) * w).sum();
            line.push((sum(|p| p.0), sum(|p| p.1)));
        }
    };
    for segment in geometry.outlines.iter().flat_map(|outline| outline.path.segments()) {
        match segment {
            PathSegment::MoveTo(p) => lines.push(vec![at(p)]),
            PathSegment::LineTo(p) => lines.last_mut().into_iter().for_each(|line| line.push(at(p))),
            PathSegment::QuadTo(a, p) => {
                let last = lines.last().and_then(|line| line.last()).copied().unwrap_or(at(a));
                let near = |b: Point| {
                    let a = at(a);
                    (b.0 + (a.0 - b.0) * 2.0 / 3.0, b.1 + (a.1 - b.1) * 2.0 / 3.0)
                };
                curve(&mut lines, [near(last), near(at(p)), at(p)]);
            }
            PathSegment::CubicTo(a, b, p) => curve(&mut lines, [at(a), at(b), at(p)]),
            PathSegment::Close => {
                if let Some(line) = lines.last_mut() {
                    line.push(line[0]);
                }
            }
        }
    }
    lines
}

/// How far a point is from the outline of a shape. Both are in the space of the shape.
pub fn distance(geometry: &Geometry, point: Point) -> f64 {
    let to_piece = |a: Point, b: Point| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx * dx + dy * dy;
        let t = if length == 0.0 { 0.0 } else { ((point.0 - a.0) * dx + (point.1 - a.1) * dy) / length };
        let t = t.clamp(0.0, 1.0);
        (a.0 + dx * t - point.0).hypot(a.1 + dy * t - point.1)
    };
    let lines = pieces(geometry);
    let pairs = lines.iter().flat_map(|line| line.windows(2));
    pairs.map(|pair| to_piece(pair[0], pair[1])).fold(f64::MAX, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(a: Point, b: Point) -> bool {
        (a.0 - b.0).hypot(a.1 - b.1) < 1e-6
    }

    #[test]
    fn the_opposite_side_stays_in_place() {
        let frame = Frame { x: 100.0, y: 50.0, w: 200.0, h: 80.0, turn: 30.0, ..Frame::default() };
        for handle in HANDLES {
            let fixed = (-handle.0, -handle.1);
            let new = resized(&frame, handle, (420.0, 300.0), false);
            assert!(is_near(handle_place(&frame, fixed), handle_place(&new, fixed)), "{handle:?}");
        }
        // Pulled to where it is already, nothing changes.
        let same = resized(&frame, (1, 1), handle_place(&frame, (1, 1)), true);
        assert!((same.w - 200.0).abs() < 1e-6 && (same.x - 100.0).abs() < 1e-6);
    }

    #[test]
    fn corners_can_keep_the_shape() {
        let frame = Frame { w: 200.0, h: 100.0, ..Frame::default() };
        let new = resized(&frame, (1, 1), (300.0, 110.0), true);
        assert_eq!((new.w, new.h), (300.0, 150.0));
    }

    #[test]
    fn cropping_does_not_move_the_picture() {
        let frame = Frame { x: 100.0, y: 100.0, w: 200.0, h: 100.0, ..Frame::default() };
        let left = cropped(&frame, [0.0; 4], [0.25, 0.0, 0.0, 0.0]);
        assert_eq!((left.x, left.y, left.w, left.h), (150.0, 100.0, 150.0, 100.0));
        let back = cropped(&left, [0.25, 0.0, 0.0, 0.0], [0.0; 4]);
        assert_eq!((back.x, back.w), (100.0, 200.0));
        let limited = limited_crop([0.9, 0.0, 0.5, 0.0], [0.2, 0.0, 0.5, 0.0]);
        assert!((limited[0] - 0.45).abs() < 1e-9 && limited[2] == 0.5);
    }

    #[test]
    fn lines_go_where_their_ends_are() {
        for (start, end) in [((10.0, 20.0), (110.0, 70.0)), ((90.0, 80.0), (10.0, 100.0))] {
            let ends = line_ends(&line_between(start, end));
            assert!(is_near(ends.0, start) && is_near(ends.1, end));
        }
        let level = straightened((0.0, 0.0), (100.0, 4.0));
        assert!(level.0 > 99.0 && level.1.abs() < 1e-9);
    }

    #[test]
    fn things_snap_to_each_other() {
        let other = Frame { x: 300.0, y: 200.0, w: 100.0, h: 100.0, ..Frame::default() };
        let marks = Marks::new((960.0, 540.0), [other].into_iter());
        let ((dx, dy), guides) = marks.snap(&[303.0, 353.0, 403.0], &[20.0], 5.0);
        assert_eq!((dx, dy), (-3.0, 0.0));
        assert_eq!(guides, [Guide { is_upright: true, at: 300.0 }]);
    }
}
