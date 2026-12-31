use crate::model::{Annotation, Mark, Point, Rect, Style, TextBox, Tool};

const ZOOMS: [f64; 11] =
    [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];
const ORIGINAL_ZOOM: usize = 3;

// 변환 계산의 미세 오차만 정수 경계로 복원하고 실제 소수 좌표는 보존한다.
fn normalize_near_integer(value: f64) -> f64 {
    let rounded = value.round();
    if (value - rounded).abs() <= 1e-9 {
        rounded
    } else {
        value
    }
}

#[derive(Clone, Debug)]
pub struct View {
    step: usize,
    offset: Point,
    wheel_remainder: i64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            step: ORIGINAL_ZOOM,
            offset: Point::new(0.0, 0.0),
            wheel_remainder: 0,
        }
    }
}

impl View {
    pub fn zoom(&self) -> f64 {
        ZOOMS[self.step]
    }

    pub fn offset(&self) -> Point {
        self.offset
    }

    pub fn to_source(&self, screen: Point) -> Point {
        Point::new(
            normalize_near_integer((screen.x - self.offset.x) / self.zoom()),
            normalize_near_integer((screen.y - self.offset.y) / self.zoom()),
        )
    }

    pub fn to_screen(&self, source: Point) -> Point {
        Point::new(
            source.x * self.zoom() + self.offset.x,
            source.y * self.zoom() + self.offset.y,
        )
    }
}

struct Drag {
    mark: Mark,
    previous_selection: Option<Rect>,
}

struct Pan {
    screen: Point,
    offset: Point,
}

enum Change {
    Remove { index: usize },
    Insert { index: usize, value: Annotation },
    ReplaceText { index: usize, value: TextBox },
}

pub struct Editor {
    pub tool: Tool,
    pub style: Style,
    pub marks: Vec<Annotation>,
    pub selection: Option<Rect>,
    pub view: View,
    monitors: Vec<Rect>,
    bounds: Option<Rect>,
    last_marking_tool: Option<Tool>,
    drag: Option<Drag>,
    pan: Option<Pan>,
    history: Vec<Change>,
    redo: Vec<Change>,
}

impl Editor {
    pub fn new(monitors: Vec<Rect>) -> Self {
        let bounds = monitors.iter().copied().reduce(|a, b| {
            Rect::new(
                a.left.min(b.left),
                a.top.min(b.top),
                a.right.max(b.right),
                a.bottom.max(b.bottom),
            )
        });
        Self {
            tool: Tool::Select,
            style: Style::default(),
            marks: Vec::new(),
            selection: None,
            view: View::default(),
            monitors,
            bounds,
            last_marking_tool: None,
            drag: None,
            pan: None,
            history: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn reset_for_capture(&mut self, monitors: Vec<Rect>) {
        let mut editor = Self::new(monitors);
        editor.style = self.style;
        editor.last_marking_tool = self.last_marking_tool;
        *self = editor;
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.clear_wheel();
        if self.tool != tool {
            self.cancel_drag();
        }
        if tool != Tool::Select {
            self.selection = None;
            self.last_marking_tool = Some(tool);
        }
        self.tool = tool;
    }

    pub fn begin(&mut self, screen: Point) -> bool {
        self.clear_wheel();
        let source = self.view.to_source(screen);
        if self.dragging()
            || self.panning()
            || self.tool == Tool::Text
            || !self.on_image(source)
        {
            return false;
        }
        let previous_selection = if self.tool == Tool::Select {
            self.selection.take()
        } else {
            self.selection
        };
        self.drag = Some(Drag {
            mark: Mark {
                tool: self.tool,
                style: self.style,
                points: if self.tool == Tool::Pen {
                    vec![source]
                } else {
                    vec![source, source]
                },
            },
            previous_selection,
        });
        true
    }

    pub fn drag(&mut self, screen: Point) {
        let source = self.view.to_source(screen);
        if let Some(drag) = self.drag.as_mut() {
            if drag.mark.tool == Tool::Pen {
                if drag.mark.points.last() != Some(&source) {
                    drag.mark.points.push(source);
                }
            } else if drag.mark.tool == Tool::Line {
                let start = drag.mark.points[0];
                let dx = (source.x - start.x).abs();
                let dy = (source.y - start.y).abs();
                drag.mark.points[1] = if dx >= dy {
                    Point::new(source.x, start.y)
                } else {
                    Point::new(start.x, source.y)
                };
            } else {
                drag.mark.points[1] = source;
            }
        }
    }

    pub fn finish(&mut self, screen: Point) {
        self.drag(screen);
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.mark.tool == Tool::Select {
            self.selection = self.selection_for(&drag.mark);
        } else if drag.mark.points.len() > 1
            && (drag.mark.tool == Tool::Pen
                || drag.mark.points[0] != drag.mark.points[1])
        {
            let index = self.marks.len();
            self.marks.push(Annotation::Shape(drag.mark));
            self.history.push(Change::Remove { index });
            self.redo.clear();
        }
    }

    pub fn cancel_drag(&mut self) {
        self.clear_wheel();
        if let Some(pan) = self.pan.take() {
            self.view.offset = pan.offset;
        }
        if let Some(drag) = self.drag.take() {
            self.selection = drag.previous_selection;
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn draft(&self) -> Option<&Mark> {
        self.drag
            .as_ref()
            .filter(|drag| drag.mark.tool != Tool::Select)
            .map(|drag| &drag.mark)
    }

    pub fn active_selection(&self) -> Option<Rect> {
        if let Some(drag) = &self.drag
            && drag.mark.tool == Tool::Select
        {
            return self.selection_for(&drag.mark);
        }
        self.selection
    }

    pub fn copy_rect(&self) -> Option<Rect> {
        if self.dragging() || self.panning() {
            return None;
        }
        self.selection
            .and_then(|selection| {
                self.bounds
                    .and_then(|bounds| selection.intersection(bounds))
            })
            .filter(|selection| {
                self.monitors
                    .iter()
                    .any(|monitor| selection.intersection(*monitor).is_some())
            })
    }

    pub fn set_text(&mut self, index: Option<usize>, mut value: TextBox) {
        value.text = value
            .text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', "\r\n");
        let empty = value.text.trim().is_empty();
        let Some(index) = index else {
            if !empty {
                let index = self.marks.len();
                self.marks.push(Annotation::Text(value));
                self.history.push(Change::Remove { index });
                self.redo.clear();
            }
            return;
        };
        let Some(Annotation::Text(previous)) = self.marks.get(index) else {
            return;
        };
        if !empty && *previous == value {
            return;
        }
        let change = if empty {
            Change::Remove { index }
        } else {
            Change::ReplaceText { index, value }
        };
        let inverse = self.apply(change);
        self.history.push(inverse);
        self.redo.clear();
    }

    pub fn text_at(&self, screen: Point) -> Option<usize> {
        let source = self.view.to_source(screen);
        self.marks.iter().rposition(|annotation| {
            matches!(annotation, Annotation::Text(text) if text.bounds.contains(source))
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.dragging() && !self.panning() && !self.history.is_empty()
    }

    pub fn undo(&mut self) {
        if self.dragging() || self.panning() {
            return;
        }
        if let Some(change) = self.history.pop() {
            let inverse = self.apply(change);
            self.redo.push(inverse);
        }
    }

    pub fn can_redo(&self) -> bool {
        !self.dragging() && !self.panning() && !self.redo.is_empty()
    }

    pub fn redo(&mut self) {
        if self.dragging() || self.panning() {
            return;
        }
        if let Some(change) = self.redo.pop() {
            let inverse = self.apply(change);
            self.history.push(inverse);
        }
    }

    // 역연산이 제거·교체한 값을 소유하므로 큰 펜 선도 복제하지 않는다.
    fn apply(&mut self, change: Change) -> Change {
        match change {
            Change::Remove { index } => Change::Insert {
                index,
                value: self.marks.remove(index),
            },
            Change::Insert { index, value } => {
                self.marks.insert(index, value);
                Change::Remove { index }
            }
            Change::ReplaceText { index, value } => {
                let Annotation::Text(previous) = &mut self.marks[index] else {
                    unreachable!("글상자 교체 이력은 글상자에만 적용한다");
                };
                Change::ReplaceText {
                    index,
                    value: std::mem::replace(previous, value),
                }
            }
        }
    }

    pub fn begin_pan(&mut self, screen: Point) -> bool {
        self.clear_wheel();
        if self.view.zoom() <= 1.0 || self.dragging() || self.panning() {
            return false;
        }
        self.pan = Some(Pan {
            screen,
            offset: self.view.offset,
        });
        true
    }

    pub fn pan_to(&mut self, screen: Point) {
        let Some(pan) = &self.pan else {
            return;
        };
        let bounds = self.bounds();
        let factor = 1.0 - self.view.zoom();
        self.view.offset = Point::new(
            (pan.offset.x + (screen.x - pan.screen.x)).clamp(
                (bounds.right as f64 * factor).min(pan.offset.x),
                (bounds.left as f64 * factor).max(pan.offset.x),
            ),
            (pan.offset.y + (screen.y - pan.screen.y)).clamp(
                (bounds.bottom as f64 * factor).min(pan.offset.y),
                (bounds.top as f64 * factor).max(pan.offset.y),
            ),
        );
    }

    pub fn end_pan(&mut self) {
        self.pan = None;
    }

    pub fn panning(&self) -> bool {
        self.pan.is_some()
    }

    /// 현재 입력 단계 하나만 취소하며, 세션 종료가 필요하면 true를 반환한다.
    pub fn esc(&mut self) -> bool {
        self.clear_wheel();
        if self.dragging() || self.panning() {
            self.cancel_drag();
            false
        } else if self.tool == Tool::Select {
            if let Some(tool) = self.last_marking_tool {
                self.set_tool(tool);
                false
            } else {
                self.selection.take().is_none()
            }
        } else {
            true
        }
    }

    pub fn wheel(&mut self, screen: Point, delta: i32) {
        let source = self.view.to_source(screen);
        if self.dragging() || self.panning() || !self.on_image(source) {
            self.clear_wheel();
            return;
        }
        let last_step = ZOOMS.len() - 1;
        if (self.view.step == 0 && delta < 0)
            || (self.view.step == last_step && delta > 0)
        {
            self.clear_wheel();
            return;
        }
        let accumulated = self.view.wheel_remainder + i64::from(delta);
        let steps = accumulated / 120;
        self.view.wheel_remainder = accumulated % 120;
        if steps == 0 {
            return;
        }
        let next_step =
            (self.view.step as i64 + steps).clamp(0, last_step as i64) as usize;
        self.view.step = next_step;
        self.view.offset = Point::new(
            screen.x - self.view.zoom() * source.x,
            screen.y - self.view.zoom() * source.y,
        );
        if next_step == 0 || next_step == last_step {
            self.clear_wheel();
        }
    }

    pub fn clear_wheel(&mut self) {
        self.view.wheel_remainder = 0;
    }

    pub fn reset_view(&mut self) {
        self.clear_wheel();
        if !self.dragging() && !self.panning() {
            self.view = View::default();
        }
    }

    pub fn on_image(&self, source: Point) -> bool {
        self.monitors.iter().any(|monitor| monitor.contains(source))
    }

    pub fn bounds(&self) -> Rect {
        self.bounds.unwrap_or_default()
    }

    fn selection_for(&self, mark: &Mark) -> Option<Rect> {
        let [start, end] = mark.points.as_slice() else {
            return None;
        };
        if start == end {
            return None;
        }
        // 각 끝의 픽셀을 포함하고 오른쪽·아래쪽은 제외 경계로 저장한다.
        let selection = Rect::new(
            start.x.min(end.x).floor() as i32,
            start.y.min(end.y).floor() as i32,
            (start.x.max(end.x).floor() as i32).saturating_add(1),
            (start.y.max(end.y).floor() as i32).saturating_add(1),
        )
        .intersection(self.bounds?)?;
        self.monitors
            .iter()
            .any(|monitor| selection.intersection(*monitor).is_some())
            .then_some(selection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TextAlign, TextStyle};

    fn shape(annotation: &Annotation) -> &Mark {
        let Annotation::Shape(mark) = annotation else {
            panic!("도형이 필요하다");
        };
        mark
    }

    fn text_box(text: &str) -> TextBox {
        TextBox {
            bounds: Rect::new(-100, 20, 100, 100),
            text: text.to_owned(),
            style: TextStyle::default(),
        }
    }

    fn editor() -> Editor {
        Editor::new(vec![
            Rect::new(-1920, 0, 0, 1080),
            Rect::new(0, 0, 1920, 1080),
        ])
    }

    fn select(editor: &mut Editor, start: Point, end: Point) {
        editor.set_tool(Tool::Select);
        assert!(editor.begin(start));
        editor.finish(end);
    }

    fn close(a: Point, b: Point) {
        assert!((a.x - b.x).abs() < 1e-9, "{a:?} != {b:?}");
        assert!((a.y - b.y).abs() < 1e-9, "{a:?} != {b:?}");
    }

    #[test]
    fn four_tools_snapshot_styles_and_undo_only_completed_mark() {
        let mut editor = editor();
        assert_eq!(editor.style, Style::default());
        for (index, tool) in
            [Tool::Rectangle, Tool::Ellipse, Tool::Arrow, Tool::Pen]
                .into_iter()
                .enumerate()
        {
            editor.set_tool(tool);
            editor.style = Style {
                color: index as u32,
                width: (index + 2) as f32,
            };
            assert!(editor.begin(Point::new(10.0, 20.0)));
            editor.finish(Point::new(30.0, 40.0));
        }
        assert!(editor.begin(Point::new(40.0, 50.0)));
        editor.drag(Point::new(60.0, 70.0));
        assert!(!editor.esc());
        assert_eq!(editor.marks.len(), 4);
        editor.undo();
        assert_eq!(editor.marks.len(), 3);
        for (index, mark) in editor.marks.iter().enumerate() {
            let mark = shape(mark);
            assert_eq!(mark.style.color, index as u32);
            assert_eq!(mark.style.width, (index + 2) as f32);
        }
    }

    #[test]
    fn draft_snapshots_tool_style_and_pen_skips_consecutive_duplicates() {
        let mut editor = editor();
        editor.set_tool(Tool::Pen);
        editor.begin(Point::new(10.0, 20.0));
        let original_style = editor.style;
        editor.style.width = 8.0;
        editor.drag(Point::new(10.0, 20.0));
        editor.drag(Point::new(30.0, 40.0));
        editor.drag(Point::new(30.0, 40.0));
        assert_eq!(editor.draft().unwrap().points.len(), 2);
        editor.finish(Point::new(10.0, 20.0));
        assert_eq!(shape(&editor.marks[0]).points.len(), 3);
        assert_eq!(shape(&editor.marks[0]).style, original_style);
        assert!(editor.draft().is_none());
    }

    #[test]
    fn line_snaps_to_dominant_axis_in_preview_and_when_finished() {
        let mut editor = editor();
        editor.set_tool(Tool::Line);
        let start = Point::new(50.0, 60.0);
        assert!(editor.begin(start));
        editor.drag(Point::new(10.0, 70.0));
        assert_eq!(
            editor.draft().unwrap().points,
            [start, Point::new(10.0, 60.0)]
        );
        editor.finish(Point::new(55.0, 20.0));
        assert_eq!(
            shape(&editor.marks[0]).points,
            [start, Point::new(50.0, 20.0)]
        );
        editor.undo();
        assert!(editor.marks.is_empty());
        editor.redo();
        assert_eq!(shape(&editor.marks[0]).tool, Tool::Line);
    }

    #[test]
    fn clicks_never_commit_marks_or_selection() {
        let mut editor = editor();
        for tool in [
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Arrow,
            Tool::Pen,
            Tool::Line,
            Tool::Select,
        ] {
            editor.set_tool(tool);
            editor.begin(Point::new(50.0, 60.0));
            editor.finish(Point::new(50.0, 60.0));
            assert!(editor.marks.is_empty());
            assert!(editor.copy_rect().is_none());
        }
    }

    #[test]
    fn reverse_negative_selection_and_last_row_column_are_inclusive() {
        let mut editor = editor();
        select(
            &mut editor,
            Point::new(239.0, 479.0),
            Point::new(-160.0, 240.0),
        );
        assert_eq!(editor.copy_rect(), Some(Rect::new(-160, 240, 240, 480)));
        select(&mut editor, Point::new(-2.1, 2.9), Point::new(-1.1, 3.1));
        assert_eq!(editor.copy_rect(), Some(Rect::new(-3, 2, -1, 4)));
        select(
            &mut editor,
            Point::new(1900.0, 1079.0),
            Point::new(1919.0, 1079.0),
        );
        assert_eq!(editor.copy_rect(), Some(Rect::new(1900, 1079, 1920, 1080)));
        select(
            &mut editor,
            Point::new(1919.0, 1000.0),
            Point::new(1919.0, 1079.0),
        );
        assert_eq!(editor.copy_rect(), Some(Rect::new(1919, 1000, 1920, 1080)));
    }

    #[test]
    fn selection_clips_to_desktop_and_rejects_monitor_gaps() {
        let mut editor = Editor::new(vec![
            Rect::new(-100, -100, 0, 100),
            Rect::new(100, 0, 200, 100),
        ]);
        assert!(!editor.begin(Point::new(50.0, 50.0)));
        editor.wheel(Point::new(50.0, 50.0), 120);
        assert_eq!(editor.view.zoom(), 1.0);
        select(
            &mut editor,
            Point::new(-50.0, -50.0),
            Point::new(300.0, 300.0),
        );
        assert_eq!(editor.copy_rect(), Some(Rect::new(-50, -50, 200, 100)));
        editor.selection = Some(Rect::new(20, 20, 80, 80));
        assert_eq!(editor.copy_rect(), None);
        let mut empty = Editor::new(Vec::new());
        assert!(!empty.begin(Point::new(0.0, 0.0)));
        empty.wheel(Point::new(0.0, 0.0), 120);
        assert_eq!(empty.view.zoom(), 1.0);
    }

    #[test]
    fn esc_restores_previous_selection_then_marking_tool_then_exits() {
        let mut editor = editor();
        editor.set_tool(Tool::Arrow);
        select(&mut editor, Point::new(10.0, 20.0), Point::new(30.0, 40.0));
        let previous = editor.selection;
        editor.begin(Point::new(100.0, 200.0));
        assert!(editor.active_selection().is_none());
        editor.drag(Point::new(300.0, 400.0));
        assert_eq!(
            editor.active_selection(),
            Some(Rect::new(100, 200, 301, 401))
        );
        assert!(editor.draft().is_none());
        assert!(editor.copy_rect().is_none());
        assert!(!editor.esc());
        assert_eq!(editor.selection, previous);
        assert_eq!(editor.tool, Tool::Select);
        assert!(!editor.esc());
        assert_eq!(editor.tool, Tool::Arrow);
        assert!(editor.selection.is_none());
        assert!(editor.esc());
    }

    #[test]
    fn invalid_replacement_clears_selection_and_switching_tools_clears_it() {
        let mut editor = editor();
        select(&mut editor, Point::new(10.0, 20.0), Point::new(30.0, 40.0));
        editor.begin(Point::new(100.0, 200.0));
        editor.finish(Point::new(100.0, 200.0));
        assert!(editor.selection.is_none());
        select(&mut editor, Point::new(10.0, 20.0), Point::new(30.0, 40.0));
        editor.set_tool(Tool::Ellipse);
        assert!(editor.selection.is_none());
    }

    #[test]
    fn wheel_accumulates_and_keeps_pointer_source_fixed() {
        let mut editor = editor();
        let pointer = Point::new(300.0, 200.0);
        for _ in 0..3 {
            editor.wheel(pointer, 30);
            assert_eq!(editor.view.zoom(), 1.0);
        }
        editor.wheel(pointer, 30);
        assert_eq!(editor.view.zoom(), 1.25);
        editor.wheel(pointer, 240);
        assert_eq!(editor.view.zoom(), 2.0);
        close(editor.view.offset(), Point::new(-300.0, -200.0));
        close(editor.view.to_source(pointer), pointer);
        close(
            editor.view.to_source(Point::new(340.0, 220.0)),
            Point::new(320.0, 210.0),
        );
        close(
            editor.view.to_screen(Point::new(320.0, 210.0)),
            Point::new(340.0, 220.0),
        );
        let next_pointer = Point::new(400.0, 300.0);
        let anchor = editor.view.to_source(next_pointer);
        editor.wheel(next_pointer, -120);
        assert_eq!(editor.view.zoom(), 1.5);
        close(editor.view.to_screen(anchor), next_pointer);
    }

    #[test]
    fn wheel_limits_discard_excess_and_outward_fractional_input() {
        let mut editor = editor();
        let pointer = Point::new(300.0, 200.0);
        for (delta, limit, inward, next) in
            [(i32::MAX, 8.0, -120, 6.0), (i32::MIN, 0.25, 120, 0.5)]
        {
            editor.wheel(pointer, delta);
            assert_eq!(editor.view.zoom(), limit);
            let offset = editor.view.offset();
            editor.wheel(pointer, delta.signum() * 30);
            assert_eq!(editor.view.zoom(), limit);
            close(editor.view.offset(), offset);
            editor.wheel(pointer, inward);
            assert_eq!(editor.view.zoom(), next);
        }
    }

    #[test]
    fn ignored_wheel_and_drag_and_ui_clear_partial_rotation() {
        let mut editor = editor();
        let pointer = Point::new(300.0, 200.0);
        editor.wheel(pointer, 90);
        editor.clear_wheel();
        editor.wheel(pointer, 30);
        assert_eq!(editor.view.zoom(), 1.0);
        editor.begin(pointer);
        editor.wheel(pointer, 120);
        editor.reset_view();
        assert_eq!(editor.view.zoom(), 1.0);
        editor.cancel_drag();
        editor.wheel(pointer, 90);
        assert_eq!(editor.view.zoom(), 1.0);
        editor.wheel(Point::new(5000.0, 5000.0), 120);
        editor.wheel(pointer, 30);
        assert_eq!(editor.view.zoom(), 1.0);
        editor.wheel(pointer, -390);
        assert_eq!(editor.view.zoom(), 0.25);
        assert!(!editor.begin(Point::new(1900.0, 1000.0)));
        editor.wheel(Point::new(1900.0, 1000.0), 120);
        assert_eq!(editor.view.zoom(), 0.25);
        editor.wheel(pointer, 90);
        assert_eq!(editor.view.zoom(), 0.25);
    }

    #[test]
    fn zoomed_marks_and_selection_stay_in_source_pixels() {
        let mut editor = editor();
        editor.set_tool(Tool::Rectangle);
        let anchor = Point::new(100.0, 60.0);
        editor.wheel(anchor, 360);
        assert_eq!(editor.view.zoom(), 2.0);
        editor.begin(anchor);
        editor.finish(Point::new(300.0, 260.0));
        assert_eq!(
            shape(&editor.marks[0]).points,
            vec![anchor, Point::new(200.0, 160.0)]
        );
        assert_eq!(shape(&editor.marks[0]).style.width, 4.0);
        select(&mut editor, Point::new(700.0, 412.0), anchor);
        let expected = Some(Rect::new(100, 60, 401, 237));
        assert_eq!(editor.copy_rect(), expected);
        editor.wheel(anchor, 240);
        assert_eq!(editor.view.zoom(), 4.0);
        assert_eq!(editor.copy_rect(), expected);
        editor.reset_view();
        assert_eq!(editor.view.zoom(), 1.0);
        close(editor.view.offset(), Point::new(0.0, 0.0));
        assert_eq!(editor.copy_rect(), expected);
        assert_eq!(editor.marks.len(), 1);
        editor.wheel(anchor, 30);
        assert_eq!(editor.view.zoom(), 1.0);
    }

    #[test]
    fn reset_is_ignored_during_drag_and_never_applied_later() {
        let mut editor = editor();
        let anchor = Point::new(100.0, 60.0);
        editor.wheel(anchor, 360);
        editor.begin(anchor);
        editor.reset_view();
        assert_eq!(editor.view.zoom(), 2.0);
        editor.finish(Point::new(300.0, 260.0));
        assert_eq!(editor.view.zoom(), 2.0);
        editor.reset_view();
        assert_eq!(editor.view.zoom(), 1.0);
    }

    #[test]
    fn wheel_round_trip_preserves_selection_columns_and_left_edge_marks() {
        let mut editor = Editor::new(vec![Rect::new(0, 0, 1920, 1080)]);
        for (x, delta) in [(40.0, 120), (46.0, 120), (46.0, -120), (40.0, -120)]
        {
            editor.wheel(Point::new(x, 60.0), delta);
        }
        assert_eq!(editor.view.zoom(), 1.0);
        let start = Point::new(100.0, 60.0);
        let end = Point::new(400.0, 236.0);
        let expected = Rect::new(100, 60, 401, 237);
        for (start, end) in [(start, end), (end, start)] {
            select(&mut editor, start, end);
            assert_eq!(editor.copy_rect(), Some(expected));
            assert_eq!(editor.copy_rect().unwrap().width(), 301);
            assert_eq!(editor.copy_rect().unwrap().height(), 177);
        }
        editor.set_tool(Tool::Rectangle);
        let left_edge = Point::new(0.0, 60.0);
        assert!(editor.begin(left_edge));
        editor.finish(end);
        assert_eq!(shape(&editor.marks[0]).points, vec![left_edge, end]);
    }

    #[test]
    fn repeated_wheel_round_trips_preserve_negative_and_both_axis_boundaries() {
        for sign in [-1.0, 1.0] {
            for swap_axes in [false, true] {
                let mut editor =
                    Editor::new(vec![Rect::new(-1920, -1080, 1920, 1080)]);
                for _ in 0..16 {
                    for (position, delta) in
                        [(40.0, 120), (46.0, 120), (46.0, -120), (40.0, -120)]
                    {
                        let pointer = if swap_axes {
                            Point::new(sign * 60.0, sign * position)
                        } else {
                            Point::new(sign * position, sign * 60.0)
                        };
                        editor.wheel(pointer, delta);
                    }
                    assert_eq!(editor.view.zoom(), 1.0);
                    let start = Point::new(-400.0, -236.0);
                    let end = Point::new(-100.0, -60.0);
                    for (start, end) in [(start, end), (end, start)] {
                        select(&mut editor, start, end);
                        assert_eq!(
                            editor.copy_rect(),
                            Some(Rect::new(-400, -236, -99, -59))
                        );
                        assert_eq!(editor.copy_rect().unwrap().width(), 301);
                        assert_eq!(editor.copy_rect().unwrap().height(), 177);
                    }
                    editor.set_tool(Tool::Arrow);
                    let corner = Point::new(-1920.0, -1080.0);
                    assert!(editor.begin(corner));
                    editor.finish(end);
                    assert_eq!(
                        shape(editor.marks.last().unwrap()).points,
                        vec![corner, end]
                    );
                }
            }
        }
    }

    #[test]
    fn source_normalization_preserves_real_fractions_and_view_translation() {
        let mut editor = Editor::new(vec![Rect::new(-1920, -1080, 1920, 1080)]);
        editor.set_tool(Tool::Rectangle);
        let fractional = Point::new(1.99, -2.01);
        assert_eq!(editor.view.to_source(fractional), fractional);
        editor.wheel(Point::new(-40.0, -60.0), 120);
        assert_eq!(editor.view.zoom(), 1.25);
        close(
            editor.view.to_source(editor.view.to_screen(fractional)),
            fractional,
        );
        let screen = editor.view.to_screen(fractional);
        assert!(editor.begin(screen));
        editor.finish(editor.view.to_screen(Point::new(-2.01, 1.99)));
        close(shape(&editor.marks[0]).points[0], fractional);
        close(shape(&editor.marks[0]).points[1], Point::new(-2.01, 1.99));
        let end = editor.view.to_screen(Point::new(-2.01, 1.99));
        select(&mut editor, screen, end);
        assert_eq!(editor.copy_rect(), Some(Rect::new(-3, -3, 2, 2)));
        editor.wheel(Point::new(-46.0, -66.0), -120);
        assert_eq!(editor.view.zoom(), 1.0);
        close(editor.view.offset(), Point::new(-1.2, -1.2));
        assert_ne!(editor.view.offset(), Point::new(0.0, 0.0));
        close(
            editor.view.to_source(Point::new(0.0, 0.0)),
            Point::new(1.2, 1.2),
        );
        close(
            editor.view.to_source(editor.view.to_screen(fractional)),
            fractional,
        );
    }

    #[test]
    fn text_defaults_newlines_and_ignored_changes_preserve_history() {
        let mut editor = editor();
        let style = TextStyle::default();
        assert_eq!(style.font, "맑은 고딕");
        assert_eq!(style.size, 24);
        assert_eq!(style.color, Style::default().color);
        assert!(!style.bold && !style.italic && !style.underline);
        assert_eq!(style.align, TextAlign::Left);
        editor.set_text(None, text_box(" \r\n\t"));
        editor.set_text(Some(8), text_box("없는 항목"));
        assert!(!editor.can_undo());
        editor.set_text(None, text_box("첫째\n둘째\r셋째\r\n넷째"));
        let expected = text_box("첫째\r\n둘째\r\n셋째\r\n넷째");
        assert_eq!(editor.marks, vec![Annotation::Text(expected.clone())]);
        editor.set_text(Some(0), text_box("첫째\n둘째\n셋째\n넷째"));
        editor.set_text(Some(99), expected);
        editor.undo();
        assert!(editor.marks.is_empty());
        assert!(!editor.can_undo());
        editor.undo();
    }

    #[test]
    fn mixed_annotation_history_restores_edited_and_deleted_text_at_its_index()
    {
        let mut editor = editor();
        editor.set_tool(Tool::Rectangle);
        editor.begin(Point::new(10.0, 20.0));
        editor.finish(Point::new(30.0, 40.0));
        let original = text_box("원문");
        editor.set_text(None, original.clone());
        editor.begin(Point::new(50.0, 60.0));
        editor.finish(Point::new(70.0, 80.0));
        let original_marks = editor.marks.clone();
        assert!(matches!(original_marks[0], Annotation::Shape(_)));
        assert!(matches!(original_marks[1], Annotation::Text(_)));
        assert!(matches!(original_marks[2], Annotation::Shape(_)));
        let mut edited = text_box("수정\n본문");
        edited.bounds = Rect::new(-200, 10, 200, 200);
        edited.style = TextStyle {
            font: "굴림".to_owned(),
            size: 32,
            color: 0x123456,
            bold: true,
            italic: true,
            underline: true,
            align: TextAlign::Right,
        };
        editor.set_text(Some(1), edited.clone());
        edited.text = "수정\r\n본문".to_owned();
        assert_eq!(editor.marks[1], Annotation::Text(edited.clone()));
        editor.set_text(Some(0), text_box("도형은 수정하지 않음"));
        editor.set_text(Some(1), text_box(" \t\r\n"));
        assert_eq!(
            editor.marks,
            vec![original_marks[0].clone(), original_marks[2].clone()]
        );
        editor.set_text(None, text_box("뒤에 추가"));
        editor.undo();
        editor.undo();
        assert_eq!(editor.marks[1], Annotation::Text(edited));
        assert_eq!(editor.marks[2], original_marks[2]);
        editor.undo();
        assert_eq!(editor.marks, original_marks);
        editor.undo();
        assert_eq!(editor.marks.len(), 2);
        editor.undo();
        assert_eq!(editor.marks.len(), 1);
        editor.undo();
        assert!(editor.marks.is_empty());
        assert!(!editor.can_undo());
    }

    #[test]
    fn mixed_history_round_trips_preserve_order_text_format_and_pen_storage() {
        let mut editor = editor();
        editor.set_tool(Tool::Rectangle);
        let mut states = vec![editor.marks.clone()];
        editor.begin(Point::new(10.0, 20.0));
        editor.finish(Point::new(30.0, 40.0));
        states.push(editor.marks.clone());
        editor.set_text(None, text_box("원문"));
        states.push(editor.marks.clone());
        editor.set_tool(Tool::Pen);
        editor.begin(Point::new(50.0, 60.0));
        editor.drag(Point::new(60.0, 70.0));
        editor.finish(Point::new(70.0, 80.0));
        let pen_storage = shape(&editor.marks[2]).points.as_ptr();
        states.push(editor.marks.clone());
        let mut edited = text_box("수정\n본문");
        edited.bounds = Rect::new(-200, 10, 200, 200);
        edited.style = TextStyle {
            font: "굴림".to_owned(),
            size: 32,
            color: 0x123456,
            bold: true,
            italic: true,
            underline: true,
            align: TextAlign::Right,
        };
        editor.set_text(Some(1), edited);
        states.push(editor.marks.clone());
        editor.set_text(Some(1), text_box(" \t\r\n"));
        states.push(editor.marks.clone());
        editor.set_text(None, text_box("마지막 글상자"));
        states.push(editor.marks.clone());

        for _ in 0..3 {
            for expected in states[..states.len() - 1].iter().rev() {
                assert!(editor.can_undo());
                editor.undo();
                assert_eq!(&editor.marks, expected);
            }
            assert!(!editor.can_undo());
            editor.undo();
            assert!(editor.marks.is_empty());
            for expected in &states[1..] {
                assert!(editor.can_redo());
                editor.redo();
                assert_eq!(&editor.marks, expected);
            }
            assert!(!editor.can_redo());
            editor.redo();
            assert_eq!(&editor.marks, states.last().unwrap());
            assert_eq!(shape(&editor.marks[1]).points.as_ptr(), pen_storage);
        }
    }

    #[test]
    fn committed_shape_text_add_edit_and_delete_each_discard_redo_branch() {
        for branch in 0..4 {
            let mut editor = editor();
            editor.set_tool(Tool::Rectangle);
            editor.set_text(None, text_box("원문"));
            editor.set_text(Some(0), text_box("이전 분기"));
            editor.undo();
            assert!(editor.can_redo());
            let original = editor.marks.clone();
            match branch {
                0 => {
                    editor.begin(Point::new(10.0, 20.0));
                    editor.finish(Point::new(30.0, 40.0));
                }
                1 => editor.set_text(None, text_box("새 글상자")),
                2 => editor.set_text(Some(0), text_box("새 수정")),
                _ => editor.set_text(Some(0), text_box(" \t")),
            }
            let committed = editor.marks.clone();
            assert!(!editor.can_redo());
            editor.redo();
            assert_eq!(editor.marks, committed);
            editor.undo();
            assert_eq!(editor.marks, original);
            editor.redo();
            assert_eq!(editor.marks, committed);
            assert!(!editor.can_redo());
        }
    }

    #[test]
    fn unchanged_text_empty_drafts_selection_and_view_changes_preserve_redo() {
        let mut editor = editor();
        editor.begin(Point::new(10.0, 20.0));
        editor.finish(Point::new(30.0, 40.0));
        editor.set_text(None, text_box("첫째\n둘째"));
        editor.set_text(Some(1), text_box("나중 수정"));
        let redone = editor.marks.clone();
        editor.undo();
        let unchanged = editor.marks.clone();

        editor.set_text(Some(1), text_box("첫째\n둘째"));
        editor.set_text(Some(0), text_box("도형은 수정하지 않음"));
        editor.set_text(Some(99), text_box("없는 항목"));
        editor.set_text(None, text_box(" \r\n\t"));
        for tool in [Tool::Rectangle, Tool::Ellipse, Tool::Arrow, Tool::Pen] {
            editor.set_tool(tool);
            editor.begin(Point::new(50.0, 60.0));
            editor.finish(Point::new(50.0, 60.0));
        }
        editor.begin(Point::new(50.0, 60.0));
        editor.drag(Point::new(70.0, 80.0));
        editor.cancel_drag();
        select(&mut editor, Point::new(10.0, 20.0), Point::new(30.0, 40.0));
        editor.wheel(Point::new(100.0, 100.0), 360);
        assert!(editor.begin_pan(Point::new(100.0, 100.0)));
        editor.pan_to(Point::new(120.0, 130.0));
        editor.end_pan();
        editor.reset_view();
        editor.set_tool(Tool::Text);
        assert_eq!(editor.marks, unchanged);
        assert!(editor.can_redo());
        editor.redo();
        assert_eq!(editor.marks, redone);
    }

    #[test]
    fn undo_redo_ignore_active_marking_selection_and_pan_without_consuming_history()
     {
        let mut editor = editor();
        editor.set_text(None, text_box("먼저"));
        editor.set_text(None, text_box("나중"));
        let redone = editor.marks.clone();
        editor.undo();
        let unchanged = editor.marks.clone();

        for tool in [Tool::Pen, Tool::Select] {
            editor.set_tool(tool);
            assert!(editor.begin(Point::new(10.0, 20.0)));
            editor.drag(Point::new(30.0, 40.0));
            assert!(!editor.can_undo());
            assert!(!editor.can_redo());
            editor.undo();
            editor.redo();
            assert!(editor.dragging());
            assert_eq!(editor.marks, unchanged);
            editor.cancel_drag();
            assert!(editor.can_undo());
            assert!(editor.can_redo());
        }
        let pointer = Point::new(100.0, 100.0);
        editor.wheel(pointer, 360);
        assert!(editor.begin_pan(pointer));
        editor.pan_to(Point::new(120.0, 130.0));
        let offset = editor.view.offset();
        assert!(!editor.can_undo());
        assert!(!editor.can_redo());
        editor.undo();
        editor.redo();
        assert!(editor.panning());
        assert_eq!(editor.view.offset(), offset);
        assert_eq!(editor.marks, unchanged);
        editor.end_pan();
        editor.redo();
        assert_eq!(editor.marks, redone);
        editor.undo();
        assert_eq!(editor.marks, unchanged);
    }

    #[test]
    fn text_hit_testing_uses_topmost_box_and_source_coordinates() {
        let mut editor = editor();
        editor.set_tool(Tool::Rectangle);
        editor.set_text(None, text_box("아래"));
        let mut top = text_box("위");
        top.bounds = Rect::new(-50, 40, 50, 80);
        top.style.align = TextAlign::Center;
        editor.set_text(None, top);
        editor.begin(Point::new(10.0, 20.0));
        editor.finish(Point::new(30.0, 40.0));
        editor.wheel(Point::new(-40.0, 60.0), 360);
        assert_eq!(
            editor.text_at(editor.view.to_screen(Point::new(-20.0, 60.0))),
            Some(1)
        );
        assert_eq!(
            editor.text_at(editor.view.to_screen(Point::new(-100.0, 20.0))),
            Some(0)
        );
        assert_eq!(
            editor.text_at(editor.view.to_screen(Point::new(50.0, 80.0))),
            Some(0)
        );
        assert_eq!(
            editor.text_at(editor.view.to_screen(Point::new(100.0, 100.0))),
            None
        );
        editor.set_tool(Tool::Text);
        assert!(!editor.begin(Point::new(10.0, 20.0)));
        assert!(!editor.dragging());
        assert!(editor.draft().is_none());
        assert_eq!(editor.marks.len(), 3);
    }

    #[test]
    fn pan_uses_screen_displacement_and_clamps_both_negative_axes() {
        let mut editor = Editor::new(vec![Rect::new(-1920, -1080, 1920, 1080)]);
        assert_eq!(editor.bounds(), Rect::new(-1920, -1080, 1920, 1080));
        assert!(editor.on_image(Point::new(-1920.0, -1080.0)));
        assert!(!editor.on_image(Point::new(1920.0, 1080.0)));
        assert!(!editor.begin_pan(Point::new(0.0, 0.0)));
        editor.wheel(Point::new(0.0, 0.0), -120);
        assert!(!editor.begin_pan(Point::new(0.0, 0.0)));
        editor.reset_view();
        editor.wheel(Point::new(0.0, 0.0), 360);
        assert!(editor.begin_pan(Point::new(100.0, 100.0)));
        assert!(!editor.begin_pan(Point::new(200.0, 200.0)));
        assert!(!editor.dragging());
        editor.pan_to(Point::new(120.0, 130.0));
        assert_eq!(editor.view.offset(), Point::new(20.0, 30.0));
        editor.pan_to(Point::new(10000.0, 10000.0));
        assert_eq!(editor.view.offset(), Point::new(1920.0, 1080.0));
        editor.pan_to(Point::new(-10000.0, -10000.0));
        assert_eq!(editor.view.offset(), Point::new(-1920.0, -1080.0));
        editor.end_pan();
        assert!(!editor.panning());
        editor.pan_to(Point::new(0.0, 0.0));
        assert_eq!(editor.view.offset(), Point::new(-1920.0, -1080.0));
        assert!(!editor.can_undo());
        assert_eq!(Editor::new(Vec::new()).bounds(), Rect::default());
    }

    #[test]
    fn pan_clamps_nonzero_positive_desktop_origin() {
        let mut editor = Editor::new(vec![Rect::new(100, 50, 1100, 650)]);
        editor.wheel(Point::new(200.0, 100.0), 360);
        assert!(editor.begin_pan(Point::new(200.0, 100.0)));
        editor.pan_to(Point::new(10000.0, 10000.0));
        assert_eq!(editor.view.offset(), Point::new(-100.0, -50.0));
        editor.pan_to(Point::new(-10000.0, -10000.0));
        assert_eq!(editor.view.offset(), Point::new(-1100.0, -650.0));
        editor.cancel_drag();
        assert_eq!(editor.view.offset(), Point::new(-200.0, -100.0));
        assert!(!editor.panning());
    }

    #[test]
    fn pan_blocks_conflicting_input_and_esc_restores_offset_without_losing_state()
     {
        let mut editor = editor();
        editor.set_tool(Tool::Rectangle);
        editor.begin(Point::new(10.0, 20.0));
        editor.finish(Point::new(30.0, 40.0));
        editor.set_text(None, text_box("보존"));
        select(&mut editor, Point::new(10.0, 20.0), Point::new(30.0, 40.0));
        let selection = editor.selection;
        let marks = editor.marks.clone();
        let pointer = Point::new(300.0, 200.0);
        editor.wheel(pointer, 360);
        let offset = editor.view.offset();
        editor.wheel(pointer, 90);
        assert!(editor.begin_pan(pointer));
        assert!(editor.copy_rect().is_none());
        assert!(!editor.begin(pointer));
        editor.wheel(pointer, 120);
        editor.pan_to(Point::new(320.0, 230.0));
        let moved = Point::new(offset.x + 20.0, offset.y + 30.0);
        assert_eq!(editor.view.offset(), moved);
        editor.reset_view();
        assert_eq!(editor.view.offset(), moved);
        assert_eq!(editor.view.zoom(), 2.0);
        assert!(!editor.esc());
        assert!(!editor.panning());
        assert_eq!(editor.view.offset(), offset);
        assert_eq!(editor.selection, selection);
        assert_eq!(editor.copy_rect(), selection);
        assert_eq!(editor.marks, marks);
        assert!(editor.can_undo());
        editor.wheel(pointer, 30);
        assert_eq!(editor.view.zoom(), 2.0);
        editor.undo();
        assert_eq!(editor.marks.len(), 1);
        assert_eq!(editor.selection, selection);
        assert!(editor.begin(pointer));
        assert!(!editor.begin_pan(pointer));
        editor.cancel_drag();
        assert_eq!(editor.selection, selection);
    }

    fn check_pan_preserves_starting_offset_outside_zoom_bounds(
        bounds: Rect,
        sign: f64,
    ) {
        let point = |x, y| Point::new(sign * x, sign * y);
        let mut editor = Editor::new(vec![bounds]);
        editor.wheel(point(100.0, 100.0), 360);
        assert_eq!(editor.view.zoom(), 2.0);
        editor.wheel(point(1000.0, 600.0), -120);
        assert_eq!(editor.view.zoom(), 1.5);
        let original = point(175.0, 75.0);
        assert_eq!(editor.view.offset(), original);
        let pointer = point(500.0, 300.0);

        assert!(editor.begin_pan(pointer));
        editor.pan_to(pointer);
        assert_eq!(editor.view.offset(), original);
        editor.end_pan();
        assert_eq!(editor.view.offset(), original);

        assert!(editor.begin_pan(pointer));
        editor.pan_to(point(499.0, 299.0));
        assert_eq!(editor.view.offset(), point(174.0, 74.0));
        editor.pan_to(point(501.0, 301.0));
        assert_eq!(editor.view.offset(), original);
        editor.pan_to(point(10000.0, 10000.0));
        assert_eq!(editor.view.offset(), original);
        editor.pan_to(point(-10000.0, -10000.0));
        assert_eq!(editor.view.offset(), point(-640.0, -400.0));
        assert!(!editor.esc());
        assert!(!editor.panning());
        assert_eq!(editor.view.offset(), original);

        assert!(editor.begin_pan(pointer));
        editor.pan_to(point(499.0, 299.0));
        assert_eq!(editor.view.offset(), point(174.0, 74.0));
        editor.cancel_drag();
        assert!(!editor.panning());
        assert_eq!(editor.view.offset(), original);
    }

    #[test]
    fn pan_preserves_positive_starting_offset_after_pointer_anchored_zoom_out()
    {
        check_pan_preserves_starting_offset_outside_zoom_bounds(
            Rect::new(0, 0, 1280, 800),
            1.0,
        );
    }

    #[test]
    fn pan_preserves_negative_starting_offset_after_pointer_anchored_zoom_out()
    {
        check_pan_preserves_starting_offset_outside_zoom_bounds(
            Rect::new(-1280, -800, 0, 0),
            -1.0,
        );
    }
}
