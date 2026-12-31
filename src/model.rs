#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// 원본의 물리 픽셀 경계. 오른쪽과 아래쪽 끝은 포함하지 않는다.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= self.left as f64
            && point.x < self.right as f64
            && point.y >= self.top as f64
            && point.y < self.bottom as f64
    }

    pub fn intersection(self, other: Rect) -> Option<Rect> {
        let overlap = Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        );
        (overlap.left < overlap.right && overlap.top < overlap.bottom)
            .then_some(overlap)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    Rectangle,
    Ellipse,
    Arrow,
    Pen,
    Line,
    Text,
    Select,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub color: u32,
    pub width: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: 0xf43f46,
            width: 4.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub tool: Tool,
    pub style: Style,
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Shape(Mark),
    Text(TextBox),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    pub bounds: Rect,
    /// 편집기에 확정할 때 줄 구분을 CRLF로 통일한다.
    pub text: String,
    pub style: TextStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub font: String,
    pub size: u32,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: TextAlign,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font: crate::i18n::current().font().to_owned(),
            size: 24,
            color: Style::default().color,
            bold: false,
            italic: false,
            underline: false,
            align: TextAlign::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// 한 모니터의 위에서 아래 순서 BGRX 원본. 한 행은 너비 × 4바이트다.
pub struct Tile {
    pub bounds: Rect,
    pub pixels: Vec<u8>,
}

/// 원본과 동일한 메모리 배치로 합성한 선택 영역.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
