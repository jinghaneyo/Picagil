use super::*;
use crate::text_box::{Draft, Frame, PAD};
use picagil::model::{TextAlign, TextBox};
use windows::core::{BOOL, HSTRING, w};

pub(crate) struct TextLayout {
    raw: IDWriteTextLayout,
    origin: Vector2,
    length: u32,
}

impl Graphics {
    pub fn layout(&self, item: &TextBox) -> Result<TextLayout> {
        let style = &item.style;
        let width = (item.bounds.width() - 2 * PAD).max(1) as f32;
        let text: Vec<u16> = item.text.encode_utf16().collect();
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                &HSTRING::from(&style.font),
                None,
                if style.bold {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                if style.italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                style.size as f32,
                w!("ko-KR"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            format.SetTextAlignment(match style.align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            // 높이는 측정 시 제한하지 않는다. 실제 표시와 복사는 같은 상자 경계에서 자른다.
            let raw = self.dwrite.CreateTextLayout(
                &text,
                &format,
                width,
                1_000_000.0,
            )?;
            if style.underline && !text.is_empty() {
                raw.SetUnderline(
                    true,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text.len() as u32,
                    },
                )?;
            }
            Ok(TextLayout {
                raw,
                length: text.len() as u32,
                origin: vec2(
                    (item.bounds.left + PAD) as f32,
                    (item.bounds.top + PAD) as f32,
                ),
            })
        }
    }
}

impl TextLayout {
    pub fn height(&self) -> Result<i32> {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.raw.GetMetrics(&mut m)? };
        Ok(m.height.ceil() as i32 + 2 * PAD)
    }

    pub fn index_at(&self, point: Point, scroll: f32) -> Result<u32> {
        let mut trailing = BOOL(0);
        let mut inside = BOOL(0);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            self.raw.HitTestPoint(
                point.x as f32 - self.origin.X,
                point.y as f32 - self.origin.Y + scroll,
                &mut trailing,
                &mut inside,
                &mut m,
            )?;
        }
        let end = if trailing.as_bool() { m.length } else { 0 };
        Ok((m.textPosition + end).min(self.length))
    }

    pub fn caret(&self, index: u32) -> Result<(Point, f32)> {
        let (mut x, mut y) = (0.0, 0.0);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            self.raw.HitTestTextPosition(
                index.min(self.length),
                false,
                &mut x,
                &mut y,
                &mut m,
            )?;
        }
        Ok((
            Point::new((self.origin.X + x) as f64, (self.origin.Y + y) as f64),
            m.height,
        ))
    }

    fn selection(
        &self,
        (start, end): (u32, u32),
        scroll: f32,
    ) -> Result<Vec<DWRITE_HIT_TEST_METRICS>> {
        let lo = start.min(end).min(self.length);
        let len = start.max(end).min(self.length) - lo;
        if len == 0 {
            return Ok(vec![]);
        }
        let mut count = 0;
        unsafe {
            let _ = self.raw.HitTestTextRange(
                lo,
                len,
                self.origin.X,
                self.origin.Y - scroll,
                None,
                &mut count,
            );
            let mut ranges =
                vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            self.raw.HitTestTextRange(
                lo,
                len,
                self.origin.X,
                self.origin.Y - scroll,
                Some(&mut ranges),
                &mut count,
            )?;
            Ok(ranges)
        }
    }
}

impl Canvas {
    pub(super) fn lettering(
        &self,
        g: &Graphics,
        item: &TextBox,
        editing: Option<&Draft>,
        screen_unit: f32,
    ) -> Result<()> {
        let layout = g.layout(item)?;
        let b = item.bounds;
        let clip = area(
            b.left as f32,
            b.top as f32,
            b.width() as f32,
            b.height() as f32,
        );
        let mut origin = layout.origin;
        let mut highlights = vec![];
        let mut caret = None;
        if let Some(draft) = editing {
            origin.Y -= draft.scroll;
            if draft.selection.0 != draft.selection.1 {
                highlights = layout.selection(draft.selection, draft.scroll)?;
            } else if draft.caret_on {
                let (p, h) = layout.caret(draft.selection.1)?;
                caret = Some((p.x as f32, p.y as f32 - draft.scroll, h));
            }
        }
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            for r in highlights {
                self.fill(
                    area(r.left, r.top, r.width, r.height),
                    0x288dff,
                    0.36,
                );
            }
            self.target.DrawTextLayout(
                origin,
                &layout.raw,
                self.ink(item.style.color, 1.0),
                D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
            );
            if let Some((x, y, h)) = caret {
                self.fill(
                    area(x - screen_unit, y, 3.5 * screen_unit, h),
                    0xffffff,
                    0.84,
                );
                self.fill(area(x, y, 1.5 * screen_unit, h), 0x122333, 1.0);
            }
            self.target.PopAxisAlignedClip();
        }
        Ok(())
    }

    pub(super) fn text_frame(
        &self,
        editor: &Editor,
        draft: &Draft,
        bounds: Rect,
        dpi: f32,
    ) {
        let frame = Frame::new(&editor.view, draft.value.bounds);
        let local = |p: Point| {
            (
                (p.x - bounds.left as f64) as f32,
                (p.y - bounds.top as f64) as f32,
            )
        };
        let (x, y) = local(frame.start);
        let (r, b) = local(frame.end);
        let rect = area(x, y, r - x, b - y);
        self.border(rect, 0.0, 0x0c3235, 3.0 * dpi);
        self.border(rect, 0.0, 0x65e8cc, 1.3 * dpi);
        for (p, _) in frame.handles() {
            let (px, py) = local(p);
            let handle =
                area(px - 3.5 * dpi, py - 3.5 * dpi, 7.0 * dpi, 7.0 * dpi);
            self.fill(handle, 0xf5fffd, 1.0);
            self.border(handle, dpi, 0x097563, 1.4 * dpi);
        }
    }
}
