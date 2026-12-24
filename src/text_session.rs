use super::*;
use crate::{
    native_edit::{self, NativeEdit},
    text_box::{self, Draft, Frame, Grip, TextDrag},
};
use picagil::model::{Annotation, TextBox};
use picagil::trf;
use std::time::{Duration, Instant};

// 확정 전 편집은 한 상자 안에서만 되돌린다. 원본 이미지와 다른 마킹은 복제하지 않는다.
struct Revision {
    value: TextBox,
    selection: (u32, u32),
}

#[derive(Default)]
struct TextHistory {
    undo: Vec<Revision>,
    redo: Vec<Revision>,
    before_ime: Option<Revision>,
    typing: Option<Instant>,
}

impl TextHistory {
    fn record(&mut self, previous: Revision, typing: bool) {
        const LIMIT: usize = 100;
        let merge = typing
            && self
                .typing
                .is_some_and(|last| last.elapsed() < Duration::from_secs(1));
        if !merge {
            if self.undo.len() == LIMIT {
                self.undo.remove(0);
            }
            self.undo.push(previous);
        }
        self.redo.clear();
        self.typing = typing.then(Instant::now);
    }
}

pub(super) struct ActiveText {
    pub input: NativeEdit,
    pub draft: Draft,
    history: TextHistory,
}

impl ActiveText {
    fn revision(&self) -> Revision {
        Revision {
            value: self.draft.value.clone(),
            selection: self.draft.selection,
        }
    }

    fn restore(&mut self, redo: bool) -> WinResult<()> {
        let current = self.revision();
        let h = &mut self.history;
        let (from, to) = if redo {
            (&mut h.redo, &mut h.undo)
        } else {
            (&mut h.undo, &mut h.redo)
        };
        let Some(target) = from.last() else {
            return Ok(());
        };
        self.input.restore(&target.value.text, target.selection)?;
        let restored = from.pop().unwrap();
        to.push(current);
        h.typing = None;
        self.draft.value = restored.value;
        self.draft.selection = restored.selection;
        self.draft.scroll = 0.0;
        Ok(())
    }
}

impl Session {
    pub(super) fn update_toolbar(&mut self) {
        let (bounds, dpi) = {
            let m = self.toolbar_monitor();
            (m.bounds, m.dpi)
        };
        self.toolbar.update(
            bounds,
            dpi,
            self.editor.tool == Tool::Text,
            self.active.is_some(),
        );
        self.toolbar.edit_history =
            self.active.as_ref().map_or((false, false), |a| {
                let h = &a.history;
                (
                    !h.undo.is_empty() || h.before_ime.is_some(),
                    !h.redo.is_empty() && h.before_ime.is_none(),
                )
            });
    }

    fn flush_input(&mut self) {
        if let Some(active) = &self.active {
            active.input.complete_ime();
            self.sync_text();
        }
    }

    pub(super) fn restore_draft(&mut self, redo: bool) {
        self.flush_input();
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if let Err(error) = active.restore(redo) {
            self.notice = Some(trf!(
                "편집한 글을 복원할 수 없습니다. {error}",
                "Couldn't restore the edited text. {error}",
                "編集した文字を復元できません。{error}",
                "无法恢复已编辑的文字。{error}"
            ));
            return;
        }
        self.fit_text();
        self.update_toolbar();
    }

    pub(super) fn font_style(&self) -> &TextStyle {
        self.active
            .as_ref()
            .map_or(&self.text_style, |a| &a.draft.value.style)
    }

    pub(super) fn change_font(&mut self, change: impl FnOnce(&mut TextStyle)) {
        self.flush_input();
        if let Some(active) = self.active.as_mut() {
            let before = active.revision();
            change(&mut active.draft.value.style);
            if before.value.style != active.draft.value.style {
                active.history.record(before, false);
                self.fit_text();
                self.update_toolbar();
            }
        } else {
            change(&mut self.text_style);
        }
    }

    pub(super) fn refocus_text(&self) {
        if let Some(active) = &self.active {
            active.input.focus();
            self.position_ime();
        }
    }

    pub(super) fn position_ime(&self) {
        let Some(active) = &self.active else {
            return;
        };
        let d = &active.draft;
        if let Ok(layout) = self.graphics.layout(&d.value)
            && let Ok((mut p, _)) = layout.caret(d.selection.1)
        {
            p.y -= d.scroll as f64;
            active.input.ime_position(self.editor.view.to_screen(p));
        }
    }

    // 줄바꿈이나 크기 변경 시 필요한 높이만 늘린다. 원본 밖으로 넘치면 편집 중 캐럿을 따라간다.
    fn fit_text(&mut self) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let d = &mut active.draft;
        let limits = self.editor.bounds();
        let r = &mut d.value.bounds;
        // 왼쪽·위쪽 조절점을 끌어 한계에 도달해도 반대쪽 변을 고정한다.
        let (x, y) = match self.text_drag {
            Some(TextDrag::Adjust {
                grip: Grip::Resize(x, y),
                ..
            }) => (x, y),
            _ => (1, 1),
        };
        (r.left, r.right) = text_box::resize_axis(
            (r.left, r.right),
            if x < 0 { -1 } else { 1 },
            0,
            (limits.left, limits.right),
            d.value.style.size as i32 + 2 * text_box::PAD,
        );
        let Ok(layout) = self.graphics.layout(&d.value) else {
            return;
        };
        let Ok(height) = layout.height() else {
            return;
        };
        let r = &mut d.value.bounds;
        (r.top, r.bottom) = text_box::resize_axis(
            (r.top, r.bottom),
            if y < 0 { -1 } else { 1 },
            0,
            (limits.top, limits.bottom),
            height,
        );
        if let Ok((p, h)) = layout.caret(d.selection.1) {
            let top = p.y as f32 - r.top as f32;
            let lower = top + h + text_box::PAD as f32 - r.height() as f32;
            d.scroll = d
                .scroll
                .min(top - text_box::PAD as f32)
                .max(lower)
                .clamp(0.0, (height - r.height()).max(0) as f32);
        }
        d.caret_on = true;
        self.position_ime();
    }

    pub(super) fn sync_text(&mut self) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let (text, start, end, composing) = active.input.snapshot();
        let changed = active.draft.value.text != text;
        let moved = active.draft.selection != (start, end);
        let was_composing = active.history.before_ime.is_some();
        // 초성·중성·종성 미리보기는 하나의 확정 입력으로 묶는다.
        if composing {
            if !was_composing {
                active.history.before_ime = Some(active.revision());
            }
        } else if changed || was_composing {
            let before = active
                .history
                .before_ime
                .take()
                .unwrap_or_else(|| active.revision());
            if before.value.text != text {
                let typing = before.selection.0 == before.selection.1
                    && start == end
                    && end == before.selection.1 + 1
                    && text.len() > before.value.text.len();
                active.history.record(before, typing);
            } else {
                active.draft.value.bounds = before.value.bounds;
            }
        } else if moved {
            active.history.typing = None;
        }
        if changed || moved || was_composing != composing {
            active.draft.value.text = text;
            active.draft.selection = (start, end);
            self.fit_text();
            self.update_toolbar();
            self.repaint();
        }
    }

    pub(super) fn finish_text(&mut self, save: bool) {
        if save {
            self.flush_input();
        }
        let Some(active) = self.active.take() else {
            return;
        };
        self.text_drag = None;
        unsafe {
            let _ = KillTimer(Some(self.owner()), CARET_TIMER);
        }
        let focus =
            unsafe { GetParent(active.input.hwnd()) }.unwrap_or(self.owner());
        drop(active.input);
        if save {
            let draft = active.draft;
            self.text_style = draft.value.style.clone();
            self.editor.set_text(draft.index, draft.value);
        }
        unsafe {
            let _ = SetFocus(Some(focus));
        }
        self.update_toolbar();
        self.repaint();
    }

    pub(super) fn delete_text(&mut self) {
        let previous = self.active.as_ref().and_then(|a| {
            a.draft.index.map(|index| (index, a.draft.value.clone()))
        });
        self.finish_text(false);
        if let Some((index, mut value)) = previous {
            value.text.clear();
            self.editor.set_text(Some(index), value);
        }
    }

    pub(super) fn text_event(&mut self, child: isize, command: usize) {
        if self
            .active
            .as_ref()
            .is_none_or(|a| a.input.hwnd().0 as isize != child)
        {
            return;
        }
        if command == native_edit::CHANGED {
            self.sync_text();
        } else if command == native_edit::CANCEL {
            self.key(VK_ESCAPE.0);
        } else if !self.interacting() {
            match command {
                native_edit::COMMIT => self.finish_text(true),
                native_edit::TOGGLE_PANEL => self.toggle_toolbar(),
                native_edit::BOLD => self.action(Action::Bold),
                native_edit::ITALIC => self.action(Action::Italic),
                native_edit::UNDERLINE => self.action(Action::Underline),
                native_edit::RESET_ZOOM => self.action(Action::ResetZoom),
                native_edit::UNDO => self.action(Action::Undo),
                native_edit::REDO => self.action(Action::Redo),
                _ => {}
            }
        }
    }

    pub(super) fn grip_at(&self, p: Point, dpi: f32) -> Option<Grip> {
        let d = &self.active.as_ref()?.draft;
        Frame::new(&self.editor.view, d.value.bounds).hit(p, dpi)
    }

    fn text_index(&self, p: Point) -> Option<u32> {
        let d = &self.active.as_ref()?.draft;
        let layout = self.graphics.layout(&d.value).ok()?;
        layout
            .index_at(self.editor.view.to_source(p), d.scroll)
            .ok()
    }

    fn start_text_selection(&mut self, p: Point) {
        let index = self.text_index(p).unwrap_or(0);
        if let Some(a) = &self.active {
            a.input.select(index, index);
            self.text_drag = Some(TextDrag::Select { anchor: index });
            self.sync_text();
        }
    }

    pub(super) fn text_down(&mut self, hwnd: HWND, p: Point, dpi: f32) -> bool {
        if self.editor.tool == Tool::Select {
            return false;
        }
        let source = self.editor.view.to_source(p);
        if let Some(a) = &self.active {
            a.input.complete_ime();
            self.sync_text();
            let initial = self.active.as_ref().unwrap().draft.value.bounds;
            if let Some(grip) = self.grip_at(p, dpi) {
                self.text_drag = Some(TextDrag::Adjust {
                    start: p,
                    initial,
                    grip,
                });
                return true;
            }
            if initial.contains(source) {
                self.start_text_selection(p);
                return true;
            }
            self.finish_text(true);
        }
        let index = self.editor.text_at(p);
        if (index.is_none() && self.editor.tool != Tool::Text)
            || !self.editor.on_image(source)
        {
            return false;
        }
        let value = match index.and_then(|i| self.editor.marks.get(i)) {
            Some(Annotation::Text(t)) => t.clone(),
            _ => TextBox {
                bounds: text_box::default_box(
                    source,
                    self.text_style.size,
                    self.editor.bounds(),
                ),
                text: String::new(),
                style: self.text_style.clone(),
            },
        };
        let initial = value.bounds;
        let input = match NativeEdit::new(hwnd, &value.text) {
            Ok(input) => input,
            Err(e) => {
                self.notice = Some(trf!(
                    "글자 입력을 시작할 수 없습니다. {e}",
                    "Couldn't start text input. {e}",
                    "文字入力を開始できません。{e}",
                    "无法开始输入文字。{e}"
                ));
                self.repaint();
                return true;
            }
        };
        self.editor.set_tool(Tool::Text);
        self.active = Some(ActiveText {
            input,
            draft: Draft::new(index, value),
            history: TextHistory::default(),
        });
        self.update_toolbar();
        self.refocus_text();
        if index.is_some() {
            self.start_text_selection(p);
        } else {
            self.text_drag = Some(TextDrag::Create { start: p, initial });
        }
        self.fit_text();
        let blink = unsafe { GetCaretBlinkTime() };
        if blink != u32::MAX {
            unsafe {
                SetTimer(
                    Some(self.owner()),
                    CARET_TIMER,
                    if blink == 0 { 530 } else { blink },
                    None,
                );
            }
        }
        true
    }

    pub(super) fn drag_text(&mut self, p: Point) {
        let Some(drag) = self.text_drag else {
            return;
        };
        if let TextDrag::Select { anchor } = drag {
            if let Some(index) = self.text_index(p)
                && let Some(a) = &self.active
            {
                a.input.select(anchor, index);
                self.sync_text();
            }
        } else if let Some(bounds) =
            text_box::adjusted(drag, p, &self.editor.view, self.editor.bounds())
            && let Some(a) = &mut self.active
        {
            a.draft.value.bounds = bounds;
            self.fit_text();
            self.repaint();
        }
    }

    pub(super) fn finish_text_drag(&mut self) {
        if let Some(TextDrag::Adjust { initial, .. }) = self.text_drag.take()
            && let Some(active) = self.active.as_mut()
            && active.draft.value.bounds != initial
        {
            let mut before = active.revision();
            before.value.bounds = initial;
            active.history.record(before, false);
            self.update_toolbar();
        }
    }

    pub(super) fn cancel_text_drag(&mut self) {
        match self.text_drag.take() {
            Some(TextDrag::Create { .. }) => self.finish_text(false),
            Some(TextDrag::Adjust { initial, .. }) => {
                if let Some(a) = &mut self.active {
                    a.draft.value.bounds = initial;
                    self.fit_text();
                }
            }
            _ => {}
        }
    }
}
