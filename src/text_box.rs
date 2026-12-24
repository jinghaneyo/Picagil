use picagil::{
    editor::View,
    model::{Point, Rect, TextBox},
};

pub const PAD: i32 = 6;
pub const MIN_FONT: u32 = 8;
pub const MAX_FONT: u32 = 144;

pub struct Draft {
    pub index: Option<usize>,
    pub value: TextBox,
    pub selection: (u32, u32),
    pub caret_on: bool,
    pub scroll: f32,
}

impl Draft {
    pub fn new(index: Option<usize>, value: TextBox) -> Self {
        Self {
            index,
            value,
            selection: (0, 0),
            caret_on: true,
            scroll: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    Resize(i8, i8),
}

#[derive(Clone, Copy)]
pub enum TextDrag {
    Create {
        start: Point,
        initial: Rect,
    },
    Adjust {
        start: Point,
        initial: Rect,
        grip: Grip,
    },
    Select {
        anchor: u32,
    },
}

pub fn default_box(p: Point, size: u32, limits: Rect) -> Rect {
    let width = (size as i32 * 10).clamp(232, 480).min(limits.width());
    let height = (size as i32 * 3 + PAD * 2).min(limits.height());
    let left = (p.x.floor() as i32).clamp(limits.left, limits.right - width);
    let top = (p.y.floor() as i32).clamp(limits.top, limits.bottom - height);
    Rect::new(left, top, left + width, top + height)
}

pub fn adjusted(
    drag: TextDrag,
    current: Point,
    view: &View,
    limits: Rect,
) -> Option<Rect> {
    let p = view.to_source(current);
    let (mut r, grip, delta) = match drag {
        TextDrag::Select { .. } => return None,
        TextDrag::Create { start, initial } => {
            if (start.x - current.x).hypot(start.y - current.y) < 4.0 {
                return Some(initial);
            }
            let source = view.to_source(start);
            let x = source.x.floor() as i32;
            let y = source.y.floor() as i32;
            (
                Rect::new(x, y, x, y),
                Grip::Resize(
                    if p.x < source.x { -1 } else { 1 },
                    if p.y < source.y { -1 } else { 1 },
                ),
                Point::new(p.x - x as f64, p.y - y as f64),
            )
        }
        TextDrag::Adjust {
            start,
            initial,
            grip,
        } => {
            let source = view.to_source(start);
            (initial, grip, Point::new(p.x - source.x, p.y - source.y))
        }
    };
    let dx = delta.x.round() as i32;
    let dy = delta.y.round() as i32;
    match grip {
        Grip::Move => {
            let dx = dx.clamp(limits.left - r.left, limits.right - r.right);
            let dy = dy.clamp(limits.top - r.top, limits.bottom - r.bottom);
            r = Rect::new(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy);
        }
        Grip::Resize(x, y) => {
            (r.left, r.right) = resize_axis(
                (r.left, r.right),
                x,
                dx,
                (limits.left, limits.right),
                52,
            );
            (r.top, r.bottom) = resize_axis(
                (r.top, r.bottom),
                y,
                dy,
                (limits.top, limits.bottom),
                32,
            );
        }
    }
    Some(r)
}

pub fn resize_axis(
    (lo, hi): (i32, i32),
    side: i8,
    delta: i32,
    (min, max): (i32, i32),
    minimum: i32,
) -> (i32, i32) {
    let size = minimum.min(max - min);
    match side {
        -1 => {
            let hi = hi.max(min + size);
            ((lo + delta).clamp(min, hi - size), hi)
        }
        1 => {
            let lo = lo.min(max - size);
            (lo, (hi + delta).clamp(lo + size, max))
        }
        _ => (lo, hi),
    }
}

// 손잡이는 원본 배율이 변해도 화면에서 같은 크기로 보이고 같은 위치에서 잡힌다.
pub struct Frame {
    pub start: Point,
    pub end: Point,
}

impl Frame {
    pub fn new(view: &View, rect: Rect) -> Self {
        Self {
            start: view
                .to_screen(Point::new(rect.left as f64, rect.top as f64)),
            end: view
                .to_screen(Point::new(rect.right as f64, rect.bottom as f64)),
        }
    }

    pub fn handles(&self) -> [(Point, Grip); 8] {
        let (x0, y0) = (self.start.x, self.start.y);
        let (x1, y1) = (self.end.x, self.end.y);
        let (mx, my) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        [
            (Point::new(x0, y0), Grip::Resize(-1, -1)),
            (Point::new(mx, y0), Grip::Resize(0, -1)),
            (Point::new(x1, y0), Grip::Resize(1, -1)),
            (Point::new(x0, my), Grip::Resize(-1, 0)),
            (Point::new(x1, my), Grip::Resize(1, 0)),
            (Point::new(x0, y1), Grip::Resize(-1, 1)),
            (Point::new(mx, y1), Grip::Resize(0, 1)),
            (Point::new(x1, y1), Grip::Resize(1, 1)),
        ]
    }

    pub fn hit(&self, point: Point, dpi: f32) -> Option<Grip> {
        let slop = 6.0 * f64::from(dpi);
        // 작은 상자를 축소해도 인접한 손잡이와 글자를 누르는 영역을 분리한다.
        let x_slop = slop.min((self.end.x - self.start.x) * 0.2);
        let y_slop = slop.min((self.end.y - self.start.y) * 0.2);
        for (pos, grip) in self.handles() {
            if (point.x - pos.x).abs() <= x_slop
                && (point.y - pos.y).abs() <= y_slop
            {
                return Some(grip);
            }
        }
        let dx = (point.x - self.start.x).min(self.end.x - point.x);
        let dy = (point.y - self.start.y).min(self.end.y - point.y);
        (dx >= -x_slop
            && dy >= -y_slop
            && (dx <= x_slop * 0.5 || dy <= y_slop * 0.5))
            .then_some(Grip::Move)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picagil::editor::Editor;

    #[test]
    fn all_eight_handles_match_zoomed_screen_positions_and_resize_the_correct_edges()
     {
        let limits = Rect::new(-1280, -100, 1280, 800);
        let mut editor = Editor::new(vec![limits]);
        editor.wheel(Point::new(-180.0, 95.0), 360);
        assert!(editor.begin_pan(Point::new(-90.0, 140.0)));
        editor.pan_to(Point::new(-130.0, 94.0));
        editor.end_pan();
        let initial = Rect::new(-300, 40, -70, 164);
        let frame = Frame::new(&editor.view, initial);
        for (p, grip) in frame.handles() {
            assert_eq!(frame.hit(p, 1.5), Some(grip));
            let Grip::Resize(x, y) = grip else {
                unreachable!()
            };
            let drag = TextDrag::Adjust {
                start: p,
                initial,
                grip,
            };
            let result = adjusted(
                drag,
                Point::new(p.x + 12.0, p.y - 22.0),
                &editor.view,
                limits,
            )
            .unwrap();
            assert_eq!(
                result,
                Rect::new(
                    initial.left + if x == -1 { 6 } else { 0 },
                    initial.top - if y == -1 { 11 } else { 0 },
                    initial.right + if x == 1 { 6 } else { 0 },
                    initial.bottom - if y == 1 { 11 } else { 0 },
                )
            );
        }
        let mid = Point::new(frame.start.x + 40.0, frame.start.y);
        assert_eq!(frame.hit(mid, 1.5), Some(Grip::Move));
        let drag = TextDrag::Adjust {
            start: mid,
            initial,
            grip: Grip::Move,
        };
        let result =
            adjusted(drag, Point::new(9000.0, -5500.0), &editor.view, limits)
                .unwrap();
        assert_eq!(result.right, limits.right);
        assert_eq!(result.top, limits.top);
        assert_eq!(
            (result.width(), result.height()),
            (initial.width(), initial.height())
        );
    }

    #[test]
    fn small_box_handles_leave_room_to_edit_even_at_minimum_zoom() {
        let mut editor = Editor::new(vec![Rect::new(0, 0, 1280, 800)]);
        editor.wheel(Point::new(0.0, 0.0), -360);
        let frame = Frame::new(&editor.view, Rect::new(80, 80, 132, 112));
        for (p, grip) in frame.handles() {
            assert_eq!(frame.hit(p, 2.0), Some(grip));
        }
        assert_eq!(frame.hit(Point::new(26.0, 24.0), 2.0), None);
        assert_eq!(frame.hit(Point::new(23.0, 20.0), 2.0), Some(Grip::Move));
    }

    #[test]
    fn click_and_reverse_creation_stay_on_the_image() {
        let limits = Rect::new(0, 0, 900, 600);
        let p = Point::new(895.0, 598.0);
        let initial = default_box(p, 24, limits);
        assert_eq!(initial, Rect::new(660, 516, 900, 600));
        let gesture = TextDrag::Create { start: p, initial };
        let v = View::default();
        assert_eq!(adjusted(gesture, p, &v, limits), Some(initial));
        assert_eq!(
            adjusted(gesture, Point::new(540.0, 340.0), &v, limits),
            Some(Rect::new(540, 340, 895, 598))
        );
        assert_eq!(
            adjusted(gesture, Point::new(950.0, 750.0), &v, limits),
            Some(Rect::new(848, 568, 900, 600))
        );
    }
}
