use picagil::{
    editor::Editor,
    model::{Point, Rect, Style, TextAlign, TextStyle, Tool},
};
use picagil::{i18n, tr, trf};
use windows_numerics::Matrix3x2;

use crate::{
    render::{BoxF, Canvas, Graphics, area},
    text_box::{MAX_FONT, MIN_FONT},
};

const WIDTH: f32 = 184.0;
const HEIGHT: f32 = 562.0;
const CAPTION_HEIGHT: f32 = 28.0;
const TEXT_EXTRA: f32 = 128.0;
const UPDATE_HINT_WIDTH: f32 = 216.0;
const UPDATE_HINT_MIN_WIDTH: f32 = 124.0;
pub(crate) const PANEL: u32 = 0x191f2a;
pub(crate) const SURFACE: u32 = 0x252e3b;
pub(crate) const HOVER: u32 = 0x354152;
pub(crate) const TEXT: u32 = 0xf5f7fa;
pub(crate) const SUBTLE: u32 = 0xadb9ca;
pub(crate) const MINT: u32 = 0x65e8cc;
pub(crate) const ACTIVE: u32 = 0x193e3e;
pub(crate) const INK: u32 = 0x0d2524;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    MoveToolbar,
    ResetZoom,
    Shortcuts,
    Update,
    Language,
    Tool(Tool),
    Color(u32),
    PickColor,
    Font,
    Size(i32),
    Bold,
    Italic,
    Underline,
    Align(TextAlign),
    FinishText,
    DeleteText,
    Width(u8),
    Undo,
    Redo,
    Copy,
    CopyFullScreen,
    SelectionCopyAndExit,
    CopyOnly,
    Live,
    Record,
    Close,
}

impl Action {
    pub fn enabled(self, editor: &Editor) -> bool {
        match self {
            Self::Undo => editor.can_undo(),
            Self::Redo => editor.can_redo(),
            Self::Copy | Self::SelectionCopyAndExit | Self::CopyOnly => {
                editor.copy_rect().is_some()
            }
            _ => true,
        }
    }
}

struct MoveState {
    bounds: Rect,
    dpi: f32,
    origin: Point,
    scale: f32,
    moved: bool,
    grab: Point,
}

pub struct Toolbar {
    origin: Point,
    scale: f32,
    dpi: f32,
    height: f32,
    text_mode: bool,
    editing: bool,
    moved: bool,
    move_state: Option<MoveState>,
    buttons: Vec<(Action, BoxF)>,
    pub bounds: Rect,
    pub visible: bool,
    pub hover: Option<Action>,
    pub pressed: Option<Action>,
    pub edit_history: (bool, bool),
}

impl Toolbar {
    pub fn new(bounds: Rect, dpi: f32) -> Self {
        Self::layout(bounds, dpi, false, false)
    }

    pub fn update(
        &mut self,
        bounds: Rect,
        dpi: f32,
        text_mode: bool,
        editing: bool,
    ) {
        if (self.text_mode, self.editing) != (text_mode, editing) {
            let visible = self.visible;
            let origin = self.origin;
            let moved = self.moved;
            let move_state = self.move_state.take();
            *self = Self::layout(bounds, dpi, text_mode, editing);
            self.visible = visible;
            self.moved = moved;
            self.move_state = move_state;
            if moved {
                self.origin = self.clamp_origin(origin);
            }
        }
    }

    pub fn begin_move(&mut self, p: Point) {
        if self.move_state.is_some() {
            return;
        }
        self.move_state = Some(MoveState {
            bounds: self.bounds,
            dpi: self.dpi,
            origin: self.origin,
            scale: self.scale,
            moved: self.moved,
            grab: Point::new(
                (p.x - self.origin.x) / self.scale as f64,
                (p.y - self.origin.y) / self.scale as f64,
            ),
        });
    }

    pub fn move_to(&mut self, p: Point, bounds: Rect, dpi: f32) {
        let Some(state) = &self.move_state else {
            return;
        };
        let grab = state.grab;
        self.bounds = bounds;
        self.dpi = dpi;
        self.scale = Self::fit_scale(bounds, dpi, self.height);
        self.origin = self.clamp_origin(Point::new(
            p.x - grab.x * self.scale as f64,
            p.y - grab.y * self.scale as f64,
        ));
        self.moved = state.moved
            || self.bounds != state.bounds
            || self.origin != state.origin;
    }

    pub fn end_move(&mut self) {
        self.move_state = None;
    }

    pub fn cancel_move(&mut self) {
        if let Some(state) = self.move_state.take() {
            self.bounds = state.bounds;
            self.dpi = state.dpi;
            self.origin = state.origin;
            self.scale = state.scale;
            self.moved = state.moved;
            self.hover = None;
        }
    }

    fn fit_scale(bounds: Rect, dpi: f32, height: f32) -> f32 {
        dpi.min(bounds.height() as f32 / (height + 24.0))
            .min(bounds.width() as f32 / (WIDTH + 32.0))
    }

    fn clamp_origin(&self, origin: Point) -> Point {
        Point::new(
            origin.x.clamp(
                self.bounds.left as f64,
                self.bounds.right as f64 - WIDTH as f64 * self.scale as f64,
            ),
            origin.y.clamp(
                self.bounds.top as f64,
                self.bounds.bottom as f64
                    - self.height as f64 * self.scale as f64,
            ),
        )
    }

    pub fn enabled(&self, action: Action, editor: &Editor) -> bool {
        match action {
            Action::Undo if self.editing => self.edit_history.0,
            Action::Redo if self.editing => self.edit_history.1,
            _ => action.enabled(editor),
        }
    }

    fn layout(bounds: Rect, dpi: f32, text_mode: bool, editing: bool) -> Self {
        let extra = if text_mode { TEXT_EXTRA } else { 0.0 };
        let height = HEIGHT + extra + CAPTION_HEIGHT;
        let scale = Self::fit_scale(bounds, dpi, height);
        let origin = Point::new(
            (bounds.right as f64 - (WIDTH + 16.0) as f64 * scale as f64)
                .round(),
            (bounds.top as f64
                + (bounds.height() as f64 - height as f64 * scale as f64)
                    / 2.0)
                .round(),
        );
        // 그리기와 입력 판정이 동일한 사각형 목록을 사용한다.
        let mut buttons =
            vec![(Action::ResetZoom, area(116.0, 13.0, 54.0, 27.0))];
        for (i, tool) in
            [Tool::Rectangle, Tool::Ellipse, Tool::Arrow, Tool::Pen]
                .into_iter()
                .enumerate()
        {
            buttons.push((
                Action::Tool(tool),
                area(
                    14.0 + (i % 2) as f32 * 81.0,
                    63.0 + (i / 2) as f32 * 60.0,
                    75.0,
                    54.0,
                ),
            ));
        }
        buttons.extend([
            (Action::Tool(Tool::Text), area(14.0, 183.0, 75.0, 34.0)),
            (Action::Tool(Tool::Line), area(95.0, 183.0, 75.0, 34.0)),
        ]);
        buttons.push((Action::PickColor, area(89.0, 221.0, 81.0, 22.0)));
        for (i, rgb) in [
            Style::default().color,
            0x3986ff,
            0x24c879,
            0xffce43,
            0x000000,
            0xffffff,
        ]
        .into_iter()
        .enumerate()
        {
            buttons.push((
                Action::Color(rgb),
                area(11.5 + i as f32 * 27.0, 245.0, 26.0, 27.0),
            ));
        }
        if text_mode {
            buttons.extend([
                (Action::Font, area(14.0, 300.0, 156.0, 32.0)),
                (Action::Size(-1), area(14.0, 338.0, 36.0, 32.0)),
                (Action::Size(0), area(56.0, 338.0, 72.0, 32.0)),
                (Action::Size(1), area(134.0, 338.0, 36.0, 32.0)),
            ]);
            for (i, (style, align)) in [
                (Action::Bold, TextAlign::Left),
                (Action::Italic, TextAlign::Center),
                (Action::Underline, TextAlign::Right),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 14.0 + i as f32 * 54.0;
                buttons.push((style, area(x, 376.0, 48.0, 32.0)));
                buttons
                    .push((Action::Align(align), area(x, 414.0, 48.0, 32.0)));
            }
        } else {
            for (i, width) in [2, 4, 8].into_iter().enumerate() {
                buttons.push((
                    Action::Width(width),
                    area(14.0 + i as f32 * 54.0, 301.0, 48.0, 32.0),
                ));
            }
        }
        buttons.extend([
            (Action::Undo, area(14.0, 344.0 + extra, 75.0, 34.0)),
            (Action::Redo, area(95.0, 344.0 + extra, 75.0, 34.0)),
            (
                Action::Tool(Tool::Select),
                area(14.0, 385.0 + extra, 156.0, 40.0),
            ),
        ]);
        if editing {
            buttons.push((
                Action::FinishText,
                area(14.0, 433.0 + extra, 102.0, 34.0),
            ));
            buttons.push((
                Action::DeleteText,
                area(122.0, 433.0 + extra, 48.0, 34.0),
            ));
        } else {
            buttons.push((Action::Copy, area(14.0, 433.0 + extra, 75.0, 44.0)));
            buttons.push((
                Action::CopyFullScreen,
                area(95.0, 433.0 + extra, 75.0, 44.0),
            ));
        }
        buttons.push((
            Action::Update,
            area(14.0, height - CAPTION_HEIGHT - 35.0, 54.0, 27.0),
        ));
        buttons.push((
            Action::Language,
            area(72.0, height - CAPTION_HEIGHT - 35.0, 28.0, 27.0),
        ));
        buttons.push((
            Action::Shortcuts,
            area(104.0, height - CAPTION_HEIGHT - 35.0, 66.0, 27.0),
        ));
        buttons.push((Action::Live, area(14.0, 485.0 + extra, 54.0, 36.0)));
        buttons.push((Action::Record, area(72.0, 485.0 + extra, 50.0, 36.0)));
        buttons.push((Action::Close, area(126.0, 485.0 + extra, 44.0, 36.0)));
        Self {
            origin,
            scale,
            dpi,
            height,
            text_mode,
            editing,
            moved: false,
            move_state: None,
            buttons,
            bounds,
            visible: true,
            hover: None,
            pressed: None,
            edit_history: (false, false),
        }
    }

    pub fn notice_layout(
        &self,
        bounds: Rect,
        button_top: Option<i32>,
    ) -> (f32, BoxF) {
        // 메뉴 아래 공간이 좁으면 좌우 중 넓은 쪽에 표시해 버튼을 가리지 않는다.
        let bottom = button_top.unwrap_or(bounds.bottom);
        let below =
            (bottom as f64 - self.origin.y) as f32 - self.height * self.scale;
        let (offset, available) = if self.visible && below < 72.0 * self.scale {
            let left = (self.origin.x - bounds.left as f64).max(0.0) as f32;
            let menu_right = self.origin.x + WIDTH as f64 * self.scale as f64;
            let right = (bounds.right as f64 - menu_right).max(0.0) as f32;
            if right > left {
                ((menu_right - bounds.left as f64) as f32, right)
            } else {
                (0.0, left)
            }
        } else {
            (0.0, bounds.width() as f32)
        };
        let available = available.max(f32::EPSILON);
        let scale = self.scale.min(available / 440.0).max(f32::MIN_POSITIVE);
        let w = available / scale;
        let width = (w - 24.0).min(580.0);
        let r = area(
            offset / scale + (w - width) / 2.0,
            (bottom - bounds.top) as f32 / scale - 60.0,
            width,
            42.0,
        );
        (scale, r)
    }

    fn update_hint_layout(&self) -> Option<BoxF> {
        if !self.visible {
            return None;
        }
        let (_, button) = self
            .buttons
            .iter()
            .find(|(action, _)| *action == Action::Update)?;
        let gap = 8.0;
        let left_space =
            (self.origin.x - self.bounds.left as f64) as f32 / self.scale;
        let right_space =
            self.bounds.width() as f32 / self.scale - left_space - WIDTH;
        let center = CAPTION_HEIGHT + (button.top + button.bottom) / 2.0;
        let (width, x) = if left_space >= UPDATE_HINT_MIN_WIDTH + gap {
            let width = (left_space - gap).min(UPDATE_HINT_WIDTH);
            (width, -width - gap)
        } else if right_space >= UPDATE_HINT_MIN_WIDTH + gap {
            let width = (right_space - gap).min(UPDATE_HINT_WIDTH);
            (width, WIDTH + gap)
        } else {
            let top_space =
                (self.origin.y - self.bounds.top as f64) as f32 / self.scale;
            let bottom_space = self.bounds.height() as f32 / self.scale
                - top_space
                - self.height;
            let space = top_space.max(bottom_space);
            // 도구막대 높이 제한으로 위아래 중 한쪽에는 최소 12 논리 픽셀이 남는다.
            let gap = (space - 18.0).clamp(1.0, gap);
            let height = (space - gap).min(27.0);
            let y = if bottom_space >= top_space {
                self.height + gap
            } else {
                -height - gap
            };
            let x = button.left.min(WIDTH + right_space - UPDATE_HINT_WIDTH);
            return Some(area(x, y, UPDATE_HINT_WIDTH, height));
        };
        let height = if width < UPDATE_HINT_WIDTH {
            42.0
        } else {
            27.0
        };
        Some(area(x, center - height / 2.0, width, height))
    }

    pub fn paint_update_hint(
        &self,
        c: &Canvas,
        g: &Graphics,
        editor: &Editor,
        tag: &str,
    ) {
        if editor.active_selection().is_some() || self.editing {
            return;
        }
        let Some(r) = self.update_hint_layout() else {
            return;
        };
        let height = r.bottom - r.top;
        let layout_height = height.max(18.0);
        let y_scale = height / layout_height;
        c.transform(Matrix3x2 {
            M11: self.scale,
            M22: self.scale * y_scale,
            M31: (self.origin.x - self.bounds.left as f64) as f32,
            M32: (self.origin.y - self.bounds.top as f64) as f32
                + r.top * self.scale * (1.0 - y_scale),
            ..Default::default()
        });
        let r = area(r.left, r.top, r.right - r.left, layout_height);
        c.panel(r, 7.0, PANEL, 1.0);
        c.border(r, 7.0, MINT, 1.0);
        let width = r.right - r.left;
        if width < UPDATE_HINT_WIDTH {
            c.text(
                tr!(
                    "업데이트 가능",
                    "Update available",
                    "更新があります",
                    "有可用更新"
                ),
                area(r.left, r.top + 2.0, width, 18.0),
                &g.label,
                MINT,
            );
            c.text(
                tag,
                area(r.left, r.top + 21.0, width, 17.0),
                &g.small,
                TEXT,
            );
        } else {
            let font = if height < 27.0 { &g.small } else { &g.label };
            c.text(
                &trf!(
                    "{tag} 업데이트 가능",
                    "{tag} update available",
                    "{tag} に更新できます",
                    "{tag} 可更新"
                ),
                r,
                font,
                MINT,
            );
        }
        c.transform(Matrix3x2::identity());
    }

    pub fn selection_buttons(
        &self,
        bounds: Rect,
        corner: Point,
        dpi: f32,
    ) -> [(Action, Rect); 2] {
        // 세로 모니터에서도 메뉴 옆에 두 버튼이 모두 들어가도록 맞춘다.
        let left = self.origin.x.floor() as i32;
        let right = (self.origin.x + (WIDTH * self.scale) as f64).ceil() as i32;
        let menu = self.visible && self.bounds == bounds;
        let available = if menu {
            (left - bounds.left).max(bounds.right - right)
        } else {
            bounds.width()
        };
        let scale = dpi
            .min(available as f32 / 174.0)
            .min(bounds.height() as f32 / 48.0);
        let px = |v: f32| (v * scale).round() as i32;
        let w = px(166.0);
        let h = px(34.0);
        let gap = px(6.0);
        let mut x = (corner.x.round() as i32 - w)
            .min(bounds.right - w)
            .max(bounds.left);
        let bottom = corner.y.round() as i32;
        let y = if bottom + gap + h <= bounds.bottom {
            bottom + gap
        } else {
            (bottom - gap - h).max(bounds.top)
        };
        if menu {
            let panel_top = self.origin.y as i32;
            let bottom = panel_top + (self.height * self.scale).ceil() as i32;
            if x < right && x + w > left && y < bottom && y + h > panel_top {
                x = if left - gap - w >= bounds.left {
                    left - gap - w
                } else {
                    right + gap
                };
            }
        }
        let split = x + px(100.0);
        [
            (Action::SelectionCopyAndExit, Rect::new(x, y, split, y + h)),
            (Action::CopyOnly, Rect::new(split + gap, y, x + w, y + h)),
        ]
    }

    pub fn paint_selection_buttons(
        &self,
        c: &Canvas,
        g: &Graphics,
        bounds: Rect,
        buttons: [(Action, Rect); 2],
    ) {
        let dpi = (buttons[1].1.right - buttons[0].1.left) as f32 / 166.0;
        c.transform(Matrix3x2::scale(dpi, dpi));
        for (action, rect) in buttons {
            let r = area(
                (rect.left - bounds.left) as f32 / dpi,
                (rect.top - bounds.top) as f32 / dpi,
                rect.width() as f32 / dpi,
                rect.height() as f32 / dpi,
            );
            let (label, fill, ink) = if action == Action::SelectionCopyAndExit {
                (
                    tr!(
                        "복사 후 종료",
                        "Copy & exit",
                        "コピーして終了",
                        "复制并退出"
                    ),
                    MINT,
                    INK,
                )
            } else {
                (tr!("복사", "Copy", "コピー", "复制"), PANEL, TEXT)
            };
            c.panel(r, 7.0, fill, 1.0);
            if self.hover == Some(action) {
                c.panel(
                    r,
                    7.0,
                    if self.pressed == Some(action) {
                        0
                    } else {
                        0xffffff
                    },
                    0.18,
                );
            }
            c.border(r, 7.0, MINT, 1.0);
            c.text(label, r, &g.label, ink);
        }
        c.transform(Matrix3x2::identity());
    }

    pub fn hit(&self, screen: Point) -> Option<Action> {
        if !self.visible {
            return None;
        }
        let x = ((screen.x - self.origin.x) / self.scale as f64) as f32;
        let y = ((screen.y - self.origin.y) / self.scale as f64) as f32;
        if !(0.0..WIDTH).contains(&x) || !(0.0..self.height).contains(&y) {
            return None;
        }
        let y = y - CAPTION_HEIGHT;
        // 배율과 도구 버튼을 우선하고 제목줄과 나머지 빈 공간은 모두 이동에 쓴다.
        Some(
            self.buttons
                .iter()
                .find(|(_, r)| {
                    x >= r.left && x < r.right && y >= r.top && y < r.bottom
                })
                .map_or(Action::MoveToolbar, |(action, _)| *action),
        )
    }

    pub fn paint(
        &self,
        c: &Canvas,
        g: &Graphics,
        editor: &Editor,
        bounds: Rect,
        style: &TextStyle,
    ) {
        if !self.visible {
            return;
        }
        c.transform(Matrix3x2 {
            M11: self.scale,
            M22: self.scale,
            M31: (self.origin.x - bounds.left as f64) as f32,
            M32: (self.origin.y - bounds.top as f64) as f32,
            ..Default::default()
        });
        let panel = area(0.0, 0.0, WIDTH, self.height);
        for n in 1..=8 {
            let spread = n as f32 * 1.25;
            c.panel(
                area(
                    -spread,
                    3.0 - spread,
                    WIDTH + spread * 2.0,
                    self.height + spread * 2.0,
                ),
                18.0 + spread,
                0x050814,
                0.027,
            );
        }
        c.panel(panel, 18.0, PANEL, 1.0);
        c.border(panel, 18.0, 0x414c5e, 1.0);
        let moving = self.move_state.is_some();
        let on_grip = moving || self.hover == Some(Action::MoveToolbar);
        c.panel(
            area(1.0, 1.0, WIDTH - 2.0, CAPTION_HEIGHT - 1.0),
            13.0,
            if on_grip { ACTIVE } else { SURFACE },
            1.0,
        );
        c.text(
            if moving {
                tr!("Esc · 취소", "Esc · Cancel", "Esc · 取消", "Esc · 取消")
            } else {
                tr!("끌어 이동", "Drag to move", "ドラッグで移動", "拖动移动")
            },
            area(48.0, 1.0, 88.0, CAPTION_HEIGHT - 1.0),
            &g.label,
            MINT,
        );
        let grip_color = if on_grip { MINT } else { SUBTLE };
        for x in [38.0, 43.0, 141.0, 146.0] {
            for y in [9.0, 14.0, 19.0] {
                c.dot(x, y, 1.2, grip_color);
            }
        }
        c.fill(area(10.0, CAPTION_HEIGHT, WIDTH - 20.0, 1.0), 0x303948, 1.0);
        c.transform(Matrix3x2 {
            M11: self.scale,
            M22: self.scale,
            M31: (self.origin.x - bounds.left as f64) as f32,
            M32: (self.origin.y - bounds.top as f64) as f32
                + CAPTION_HEIGHT * self.scale,
            ..Default::default()
        });
        c.text("Picagil", area(38.0, 9.0, 63.0, 34.0), &g.heading, TEXT);
        logo(c);
        c.fill(area(14.0, 51.0, 156.0, 1.0), 0x303948, 1.0);
        let active_color = if self.text_mode {
            style.color
        } else {
            editor.style.color
        };
        c.text(
            tr!("색상", "Color", "色", "颜色"),
            area(11.0, 220.0, 35.0, 24.0),
            &g.small,
            SUBTLE,
        );
        if self.text_mode {
            c.text(
                tr!("글꼴", "Font", "書体", "字体"),
                area(11.0, 274.0, 35.0, 24.0),
                &g.small,
                SUBTLE,
            );
            c.text(
                tr!(
                    "Ctrl+Enter  ·  줄바꿈",
                    "Ctrl+Enter  ·  New line",
                    "Ctrl+Enter  ·  改行",
                    "Ctrl+Enter  ·  换行"
                ),
                area(10.0, 446.0, 164.0, 26.0),
                &g.small,
                SUBTLE,
            );
        } else {
            c.text(
                tr!("굵기", "Width", "太さ", "粗细"),
                area(11.0, 274.0, 35.0, 24.0),
                &g.small,
                SUBTLE,
            );
            c.text(
                &format!("{} px", editor.style.width),
                area(131.0, 274.0, 44.0, 24.0),
                &g.small,
                SUBTLE,
            );
        }
        for &(action, r) in &self.buttons {
            let enabled = self.enabled(action, editor)
                && match action {
                    Action::Size(-1) => style.size > MIN_FONT,
                    Action::Size(1) => style.size < MAX_FONT,
                    _ => true,
                };
            let hover = enabled && self.hover == Some(action);
            let down = hover && self.pressed == Some(action);
            let active = match action {
                Action::Tool(t) => editor.tool == t,
                Action::Width(w) => editor.style.width == w as f32,
                Action::Bold => style.bold,
                Action::Italic => style.italic,
                Action::Underline => style.underline,
                Action::Align(align) => style.align == align,
                _ => false,
            };
            let bg = if down {
                0x405164
            } else if active {
                ACTIVE
            } else if hover {
                HOVER
            } else {
                SURFACE
            };
            let fg = if !enabled {
                0x98a7b9
            } else if active {
                MINT
            } else {
                TEXT
            };
            let cx = (r.left + r.right) / 2.0;
            let cy = (r.top + r.bottom) / 2.0;
            if let Action::Color(rgb) = action {
                if active_color == rgb || hover {
                    c.dot(
                        cx,
                        cy,
                        13.0,
                        if active_color == rgb { TEXT } else { SUBTLE },
                    );
                    c.dot(cx, cy, 11.5, PANEL);
                }
                c.dot(cx, cy, 9.5, rgb);
                if active_color == rgb {
                    let check = if matches!(rgb, 0xffce43 | 0xffffff) {
                        INK
                    } else {
                        0xffffff
                    };
                    c.line((cx - 4.0, cy), (cx - 1.0, cy + 3.0), check, 1.8);
                    c.line(
                        (cx - 2.0, cy + 3.0),
                        (cx + 4.0, cy - 3.0),
                        check,
                        1.8,
                    );
                }
                continue;
            }
            if action == Action::PickColor {
                if hover {
                    c.panel(r, 5.0, bg, 1.0);
                }
                c.dot(103.0, cy, 6.5, SUBTLE);
                c.dot(103.0, cy, 5.5, active_color);
                c.text(
                    tr!("직접 선택", "Custom", "色を選択", "自定义"),
                    area(113.0, r.top, 57.0, 22.0),
                    &g.small,
                    if hover { MINT } else { SUBTLE },
                );
                continue;
            }
            c.panel(r, 8.0, bg, 1.0);
            if active {
                c.border(r, 8.0, MINT, 1.25);
            }
            match action {
                Action::Update => c.text(
                    tr!("업데이트", "Update", "更新", "更新"),
                    r,
                    &g.small,
                    MINT,
                ),
                Action::Language => c.text(
                    &i18n::current().code().to_uppercase(),
                    r,
                    &g.small,
                    if hover { MINT } else { TEXT },
                ),
                Action::Shortcuts => c.text(
                    tr!("단축키 설정", "Shortcuts", "キー設定", "快捷键"),
                    r,
                    &g.small,
                    if hover { MINT } else { TEXT },
                ),
                Action::ResetZoom => c.text(
                    &format!("{:.0}%", editor.view.zoom() * 100.0),
                    r,
                    &g.small,
                    SUBTLE,
                ),
                Action::Tool(Tool::Select) => {
                    corners(c, 34.0, cy, fg);
                    c.text(
                        tr!("영역 선택", "Select", "範囲選択", "选择区域"),
                        area(47.0, r.top, 72.0, 40.0),
                        &g.label,
                        fg,
                    );
                    c.text("S", area(132.0, r.top, 33.0, 40.0), &g.small, fg);
                }
                Action::Tool(Tool::Text) => {
                    c.line((23.0, cy - 6.0), (33.0, cy - 6.0), fg, 2.0);
                    c.line((28.0, cy - 6.0), (28.0, cy + 7.0), fg, 2.0);
                    c.text(
                        tr!("글자", "Text", "文字", "文字"),
                        area(36.0, r.top, 33.0, 34.0),
                        &g.label,
                        fg,
                    );
                    c.text(
                        "T",
                        area(69.0, r.top, 14.0, 34.0),
                        &g.small,
                        if active { fg } else { SUBTLE },
                    );
                }
                Action::Tool(Tool::Line) => {
                    let name = tool_icon(c, Tool::Line, r.left + 16.0, cy, fg);
                    c.text(
                        name,
                        area(r.left + 27.0, r.top, 41.0, 34.0),
                        &g.label,
                        fg,
                    );
                }
                Action::Tool(tool) => {
                    let name = tool_icon(c, tool, cx, r.top + 17.5, fg);
                    c.text(
                        name,
                        area(r.left, r.top + 29.0, 75.0, 20.0),
                        &g.label,
                        fg,
                    );
                }
                Action::Width(w) => c.panel(
                    area(cx - 13.0, cy - w as f32 / 2.0, 26.0, w as f32),
                    w as f32 / 2.0,
                    fg,
                    1.0,
                ),
                Action::Font => {
                    c.text(
                        &style.font,
                        area(20.0, r.top, 124.0, 32.0),
                        &g.label,
                        fg,
                    );
                    c.line((149.0, cy - 2.0), (154.0, cy + 3.0), SUBTLE, 1.7);
                    c.line((153.5, cy + 3.0), (159.0, cy - 2.0), SUBTLE, 1.7);
                }
                Action::Size(0) => {
                    c.text(&format!("{} px", style.size), r, &g.label, fg)
                }
                Action::Size(change) => {
                    c.line((cx - 5.0, cy), (cx + 5.0, cy), fg, 1.8);
                    if change > 0 {
                        c.line((cx, cy - 5.0), (cx, cy + 5.0), fg, 1.8);
                    }
                }
                Action::Bold => c.text("B", r, &g.heading, fg),
                Action::Italic => {
                    for (dx, dy) in [(2.0, -6.0), (-2.0, 6.0)] {
                        c.line(
                            (cx + dx - 4.0, cy + dy),
                            (cx + dx + 4.0, cy + dy),
                            fg,
                            1.8,
                        );
                    }
                    c.line((cx + 2.0, cy - 6.0), (cx - 2.0, cy + 6.0), fg, 2.2);
                }
                Action::Underline => {
                    c.text(
                        "U",
                        area(r.left, r.top - 2.0, 48.0, 32.0),
                        &g.label,
                        fg,
                    );
                    c.line((cx - 6.0, cy + 7.0), (cx + 6.0, cy + 7.0), fg, 1.3);
                }
                Action::Align(align) => {
                    for (i, width) in
                        [16.0, 11.0, 16.0, 9.0].into_iter().enumerate()
                    {
                        let x = match align {
                            TextAlign::Left => cx - 8.0,
                            TextAlign::Center => cx - width / 2.0,
                            TextAlign::Right => cx + 8.0 - width,
                        };
                        let y = cy - 6.0 + i as f32 * 4.0;
                        c.line((x, y), (x + width, y), fg, 1.6);
                    }
                }
                Action::FinishText => {
                    c.panel(r, 8.0, if hover { 0x285653 } else { ACTIVE }, 1.0);
                    c.text(
                        tr!("완료", "Done", "完了", "完成"),
                        area(20.0, r.top, 43.0, 34.0),
                        &g.label,
                        MINT,
                    );
                    c.text(
                        "Enter",
                        area(65.0, r.top, 42.0, 34.0),
                        &g.small,
                        MINT,
                    );
                }
                Action::DeleteText => c.text(
                    tr!("삭제", "Delete", "削除", "删除"),
                    r,
                    &g.label,
                    0xffaaa9,
                ),
                Action::Undo | Action::Redo => {
                    let direction =
                        if action == Action::Undo { 1.0 } else { -1.0 };
                    let x = r.left + 10.0;
                    let points = [
                        (-5.0, -2.0),
                        (0.0, -2.0),
                        (1.9, -1.6),
                        (3.5, -0.5),
                        (4.6, 1.1),
                        (5.0, 3.0),
                        (5.0, 5.0),
                    ];
                    for pair in points.windows(2) {
                        c.line(
                            (x + pair[0].0 * direction, cy + pair[0].1),
                            (x + pair[1].0 * direction, cy + pair[1].1),
                            fg,
                            1.5,
                        );
                    }
                    for dy in [-6.0, 2.0] {
                        c.line(
                            (x - 5.0 * direction, cy - 2.0),
                            (x - direction, cy + dy),
                            fg,
                            1.5,
                        );
                    }
                    c.text(
                        if action == Action::Undo {
                            tr!("되돌리기", "Undo", "元に戻す", "撤销")
                        } else {
                            tr!("다시 실행", "Redo", "やり直し", "重做")
                        },
                        area(r.left + 20.0, r.top, 54.0, 34.0),
                        &g.small,
                        fg,
                    );
                }
                Action::SelectionCopyAndExit | Action::CopyOnly => {
                    unreachable!()
                }
                Action::Copy => {
                    let fill = if !enabled {
                        0x2c444a
                    } else if down {
                        0x4dc4b4
                    } else if hover {
                        0x91f5df
                    } else {
                        MINT
                    };
                    let ink = if enabled { INK } else { 0xb1c8ca };
                    c.panel(r, 8.0, fill, 1.0);
                    c.text(
                        tr!(
                            "복사 후 종료",
                            "Copy & exit",
                            "コピーして終了",
                            "复制并退出"
                        ),
                        area(r.left, r.top + 4.0, r.right - r.left, 20.0),
                        &g.label,
                        ink,
                    );
                    c.text(
                        "Enter",
                        area(r.left, r.top + 23.0, r.right - r.left, 16.0),
                        &g.small,
                        ink,
                    );
                }
                Action::CopyFullScreen => c.text(
                    tr!("전체 복사", "Copy all", "全体コピー", "全屏复制"),
                    r,
                    &g.label,
                    fg,
                ),
                Action::Live => c.text(
                    tr!("실화면", "Live", "ライブ", "实时"),
                    r,
                    &g.label,
                    fg,
                ),
                Action::Record => c.text(
                    tr!("녹화", "Record", "録画", "录制"),
                    r,
                    &g.label,
                    0xff999e,
                ),
                Action::Close => c.text(
                    tr!("닫기", "Close", "閉じる", "关闭"),
                    r,
                    &g.label,
                    fg,
                ),
                Action::MoveToolbar | Action::Color(_) | Action::PickColor => {}
            }
        }
        c.transform(Matrix3x2::identity());
    }
}

fn corners(c: &Canvas, x: f32, y: f32, rgb: u32) {
    for i in [-1.0, 1.0] {
        for j in [-1.0, 1.0] {
            let corner = (x + 7.0 * i, y + 7.0 * j);
            c.line((x + 2.5 * i, corner.1), (x + 8.0 * i, corner.1), rgb, 1.8);
            c.line((corner.0, y + 2.5 * j), (corner.0, y + 8.0 * j), rgb, 1.8);
        }
    }
}

fn logo(c: &Canvas) {
    corners(c, 25.0, 26.0, MINT);
    c.line((22.0, 29.0), (28.0, 23.0), MINT, 3.0);
}

fn tool_icon(c: &Canvas, tool: Tool, x: f32, y: f32, fg: u32) -> &'static str {
    match tool {
        Tool::Rectangle => {
            c.border(area(x - 9.0, y - 6.5, 18.0, 13.0), 1.5, fg, 1.8);
            tr!("사각형", "Rectangle", "四角形", "矩形")
        }
        Tool::Ellipse => {
            c.border(area(x - 8.0, y - 8.0, 16.0, 16.0), 8.0, fg, 1.8);
            tr!("타원", "Ellipse", "楕円", "椭圆")
        }
        Tool::Arrow => {
            c.line((x - 7.0, y + 7.0), (x + 7.0, y - 7.0), fg, 2.0);
            c.line((x - 2.0, y - 7.0), (x + 8.0, y - 7.0), fg, 2.0);
            c.line((x + 7.0, y - 7.0), (x + 7.0, y + 2.0), fg, 2.0);
            tr!("화살표", "Arrow", "矢印", "箭头")
        }
        Tool::Pen => {
            let p = [
                (-9.0, 8.0),
                (-7.0, 2.0),
                (4.0, -9.0),
                (9.0, -4.0),
                (-2.0, 7.0),
                (-9.0, 8.0),
            ];
            for pair in p.windows(2) {
                c.line(
                    (x + pair[0].0, y + pair[0].1),
                    (x + pair[1].0, y + pair[1].1),
                    fg,
                    1.8,
                );
            }
            c.line((x + 1.0, y - 6.0), (x + 6.0, y - 1.0), fg, 1.6);
            tr!("자유선", "Pen", "ペン", "画笔")
        }
        Tool::Line => {
            c.line((x - 7.0, y), (x + 7.0, y), fg, 2.0);
            tr!("직선", "Line", "直線", "直线")
        }
        Tool::Select => tr!("영역 선택", "Select", "範囲選択", "选择区域"),
        Tool::Text => tr!("글자", "Text", "文字", "文字"),
    }
}
