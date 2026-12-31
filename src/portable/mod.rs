mod capture;
mod record;
mod render;
mod settings;

use std::{
    process::ExitCode,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, Key, Pos2, Rect as UiRect, Sense, Vec2};
use picagil::{
    editor::Editor,
    i18n::{self, LANGS},
    model::{Annotation, Point, Rect, TextAlign, TextBox, TextStyle, Tile, Tool},
    tr,
};

use self::settings::{Action, Settings};

pub fn run() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--clipboard-image")) {
        return match settings::hold_clipboard() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let settings = Settings::load();
    i18n::set(settings.language());
    let captured = capture::capture_desktop();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([560.0, 400.0]),
        ..Default::default()
    };
    match eframe::run_native(
        "Picagil",
        options,
        Box::new(|cc| {
            let fonts = settings::load_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx, settings, captured, fonts)))
        }),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

type CaptureResult = Result<capture::Desktop, String>;

struct Draft {
    index: Option<usize>,
    value: TextBox,
    focus: bool,
    composing: bool,
}

struct App {
    editor: Editor,
    tiles: Vec<Tile>,
    monitor_ids: Vec<u32>,
    textures: Vec<egui::TextureHandle>,
    draft: Option<Draft>,
    text_start: Option<Point>,
    text_style: TextStyle,
    fonts: Vec<String>,
    clipboard: Option<arboard::Clipboard>,
    pending_capture: Option<Receiver<CaptureResult>>,
    live: bool,
    status: String,
    settings: Settings,
    show_settings: bool,
    shortcut_action: Option<Action>,
    show_panel: bool,
    update: Option<Receiver<Result<Option<String>, String>>>,
    update_version: Option<String>,
    show_record: bool,
    record_selection: bool,
    record_monitor: usize,
    record_split: bool,
    record_minutes: u32,
    record_countdown: bool,
    record_pointer: bool,
    record_system: bool,
    record_mic: bool,
    record_pending: Option<(Instant, record::Settings)>,
    record_starting: Option<Receiver<Result<record::Recording, String>>>,
    recording: Option<record::Recording>,
}

impl App {
    fn new(
        ctx: &egui::Context,
        settings: Settings,
        captured: CaptureResult,
        fonts: Vec<String>,
    ) -> Self {
        let (desktop, status) = match captured {
            Ok(desktop) => (desktop, String::new()),
            Err(error) => (capture::Desktop::default(), error),
        };
        let capture::Desktop { tiles, monitor_ids } = desktop;
        let textures = tiles
            .iter()
            .map(|tile| render::texture(ctx, tile))
            .collect();
        let editor = Editor::new(tiles.iter().map(|tile| tile.bounds).collect());
        Self {
            editor,
            tiles,
            monitor_ids,
            textures,
            settings,
            status,
            draft: None,
            text_start: None,
            text_style: TextStyle {
                font: String::new(),
                ..TextStyle::default()
            },
            fonts,
            clipboard: None,
            pending_capture: None,
            live: false,
            show_settings: false,
            shortcut_action: None,
            show_panel: true,
            update: Some(settings::check_update(ctx)),
            update_version: None,
            show_record: false,
            record_selection: false,
            record_monitor: 0,
            record_split: false,
            record_minutes: 5,
            record_countdown: true,
            record_pointer: cfg!(target_os = "macos"),
            record_system: false,
            record_mic: false,
            record_pending: None,
            record_starting: None,
            recording: None,
        }
    }

    fn put_status<T>(&mut self, result: Result<T, String>) {
        self.status = result.err().unwrap_or_default();
    }

    fn copy(&mut self, ctx: &egui::Context, all: bool, close: bool) -> Result<(), String> {
        self.finish_text(true);
        let area = if all {
            Some(self.editor.bounds())
        } else {
            self.editor.copy_rect()
        }
        .filter(|r| r.width() > 0 && r.height() > 0)
        .ok_or_else(|| {
            tr!(
                "복사할 영역을 선택하세요.",
                "Select an area to copy.",
                "コピー範囲を選択してください。",
                "请选择要复制的区域。"
            )
            .to_owned()
        })?;
        let image = render::compose(ctx, &self.tiles, &self.editor.marks, area)?;
        #[cfg(target_os = "linux")]
        if close {
            settings::copy_and_hold(&image)?;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return Ok(());
        }
        let clipboard = match self.clipboard.as_mut() {
            Some(clipboard) => clipboard,
            None => self
                .clipboard
                .insert(arboard::Clipboard::new().map_err(|e| e.to_string())?),
        };
        clipboard.set_image(image).map_err(|e| e.to_string())?;
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        Ok(())
    }

    fn select_tool(&mut self, tool: Tool) {
        self.finish_text(true);
        self.editor.set_tool(tool);
    }

    fn finish_text(&mut self, save: bool) {
        if let Some(draft) = self.draft.take() {
            if save {
                self.editor.set_text(draft.index, draft.value);
            }
        }
        self.text_start = None;
    }

    fn open_text(&mut self, index: Option<usize>, rect: Rect) {
        let value = if let Some(index) = index {
            let Some(Annotation::Text(value)) = self.editor.marks.get(index) else {
                return;
            };
            let mut value = value.clone();
            value.text = value.text.replace("\r\n", "\n");
            value
        } else {
            TextBox {
                bounds: rect,
                text: String::new(),
                style: self.text_style.clone(),
            }
        };
        self.editor.set_tool(Tool::Text);
        self.draft = Some(Draft {
            index,
            value,
            focus: true,
            composing: false,
        });
    }

    fn recapture(&mut self, ctx: &egui::Context) {
        if self.pending_capture.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending_capture = Some(rx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(350));
            let _ = tx.send(capture::capture_desktop());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(result) = receive(&mut self.pending_capture) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            match result {
                Ok(capture::Desktop { tiles, monitor_ids }) => {
                    self.finish_text(false);
                    self.textures = tiles
                        .iter()
                        .map(|tile| render::texture(ctx, tile))
                        .collect();
                    self.editor
                        .reset_for_capture(tiles.iter().map(|tile| tile.bounds).collect());
                    self.tiles = tiles;
                    self.monitor_ids = monitor_ids;
                    if self.live {
                        self.live = false;
                        self.restore_size(ctx);
                    }
                    self.record_monitor = 0;
                    self.status.clear();
                }
                Err(error) => self.status = error,
            }
        }
        if let Some(result) = receive(&mut self.update) {
            match result {
                Ok(version) => self.update_version = version,
                Err(error) if self.show_settings => self.status = error,
                Err(_) => {}
            }
        }
        if let Some((when, _)) = &self.record_pending {
            ctx.request_repaint_after(Duration::from_millis(125));
            if Instant::now() >= *when {
                let (_, options) = self.record_pending.take().unwrap();
                let (tx, rx) = mpsc::channel();
                self.record_starting = Some(rx);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(record::Recording::start(options));
                    ctx.request_repaint();
                });
            }
        }
        if let Some(result) = receive(&mut self.record_starting) {
            match result {
                Ok(recording) => self.recording = Some(recording),
                Err(error) => {
                    self.status = error;
                    self.restore_size(ctx);
                }
            }
        }
        if let Some(recording) = self.recording.as_mut() {
            ctx.request_repaint_after(Duration::from_millis(250));
            if let Some(result) = recording.poll() {
                self.recording = None;
                self.restore_size(ctx);
                self.record_result(result);
            }
        }
    }

    fn record_result(&mut self, result: Result<Vec<std::path::PathBuf>, String>) {
        self.status = match result {
            Ok(paths) => paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            Err(error) => error,
        };
    }

    fn small_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(280.0, 100.0)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(330.0, 140.0)));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::AlwaysOnTop,
        ));
    }

    fn restore_size(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(560.0, 400.0)));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(1120.0, 740.0)));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::Normal,
        ));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.show_settings
            || self.show_record
            || self.live
            || self.recording.is_some()
            || self.record_pending.is_some()
            || self.record_starting.is_some()
        {
            return;
        }
        if self.draft.is_some() {
            return;
        }
        let plain = egui::Modifiers::NONE;
        let command = settings::command_modifier();
        if settings::consume_key(ctx, plain, Key::Escape) {
            if self.editor.esc() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if settings::consume_key(ctx, plain, Key::Tab) {
            self.show_panel = !self.show_panel;
        }
        if settings::consume_key(ctx, command | egui::Modifiers::SHIFT, Key::Z)
            || settings::consume_key(ctx, command, Key::Y)
        {
            self.editor.redo();
        }
        if settings::consume_key(ctx, command, Key::Z) {
            self.editor.undo();
        }
        let fixed = [
            (Key::S, Action::Select),
            (Key::T, Action::Text),
            (Key::Enter, Action::CopyClose),
        ]
        .into_iter()
        .find_map(|(key, action)| settings::consume_key(ctx, plain, key).then_some(action));
        if let Some(action) = fixed.or_else(|| self.settings.matched(ctx)) {
            if let Some(tool) = action.tool() {
                self.select_tool(tool);
            } else {
                let result = self.copy(ctx, false, action == Action::CopyClose);
                self.put_status(result);
            }
        }
    }

    fn controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.heading("Picagil");
        ui.horizontal(|ui| {
            if ui
                .button(format!("{:.0}%", self.editor.view.zoom() * 100.0))
                .clicked()
            {
                self.editor.reset_view();
            }
            if ui.button(tr!("설정", "Settings", "設定", "设置")).clicked() {
                self.show_settings = true;
            }
        });
        ui.separator();
        for group in Action::TOOLS.chunks(2) {
            ui.horizontal(|ui| {
                for &action in group {
                    let tool = action.tool().unwrap();
                    if ui
                        .selectable_label(self.editor.tool == tool, action.label())
                        .clicked()
                    {
                        self.select_tool(tool);
                    }
                }
            });
        }
        let style = self.draft.as_mut().map(|draft| &mut draft.value.style);
        let color = if let Some(style) = style {
            &mut style.color
        } else if self.editor.tool == Tool::Text {
            &mut self.text_style.color
        } else {
            &mut self.editor.style.color
        };
        let mut rgb = [(*color >> 16) as u8, (*color >> 8) as u8, *color as u8];
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            *color = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
        }
        if self.editor.tool == Tool::Text {
            self.text_controls(ui);
        } else {
            ui.horizontal(|ui| {
                ui.label(tr!("굵기", "Width", "太さ", "线宽"));
                for width in [2.0, 4.0, 8.0] {
                    if ui
                        .selectable_label(self.editor.style.width == width, format!("{width}"))
                        .clicked()
                    {
                        self.editor.style.width = width;
                    }
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.editor.can_undo(),
                    egui::Button::new(tr!("되돌리기", "Undo", "元に戻す", "撤销")),
                )
                .clicked()
            {
                self.finish_text(true);
                self.editor.undo();
            }
            if ui
                .add_enabled(
                    self.editor.can_redo(),
                    egui::Button::new(tr!("다시 실행", "Redo", "やり直す", "重做")),
                )
                .clicked()
            {
                self.finish_text(true);
                self.editor.redo();
            }
        });
        for (label, all, close) in [
            (tr!("복사", "Copy", "コピー", "复制"), false, false),
            (
                tr!(
                    "복사 후 종료",
                    "Copy and close",
                    "コピーして終了",
                    "复制并关闭"
                ),
                false,
                true,
            ),
            (
                tr!("전체 복사", "Copy all", "全体をコピー", "复制全部"),
                true,
                true,
            ),
        ] {
            if ui
                .add_enabled(
                    if all {
                        !self.tiles.is_empty()
                    } else {
                        self.editor.copy_rect().is_some()
                    },
                    egui::Button::new(label),
                )
                .clicked()
            {
                let result = self.copy(ctx, all, close);
                self.put_status(result);
            }
        }
        ui.separator();
        if ui
            .button(tr!("실화면", "Live", "ライブ", "实时画面"))
            .clicked()
        {
            self.finish_text(true);
            self.live = true;
            self.small_window(ctx);
        }
        if ui.button(tr!("녹화", "Record", "録画", "录制")).clicked() {
            self.show_record = true;
        }
        if ui.button(tr!("닫기", "Close", "閉じる", "关闭")).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !self.status.is_empty() {
            ui.separator();
            ui.label(&self.status);
        }
    }

    fn text_controls(&mut self, ui: &mut egui::Ui) {
        let style = self
            .draft
            .as_mut()
            .map_or(&mut self.text_style, |draft| &mut draft.value.style);
        let default = tr!("기본 글꼴", "Default font", "既定のフォント", "默认字体");
        egui::ComboBox::from_id_salt("text-font")
            .selected_text(if style.font.is_empty() {
                default
            } else {
                &style.font
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut style.font, String::new(), default);
                for font in &self.fonts {
                    ui.selectable_value(&mut style.font, font.clone(), font);
                }
            });
        ui.add(
            egui::DragValue::new(&mut style.size)
                .range(8..=144)
                .suffix(" px"),
        );
        ui.horizontal(|ui| {
            ui.toggle_value(&mut style.bold, "B");
            ui.toggle_value(&mut style.italic, "I");
            ui.toggle_value(&mut style.underline, "U");
        });
        ui.horizontal(|ui| {
            for (align, label) in [
                (TextAlign::Left, tr!("왼쪽", "Left", "左", "左")),
                (TextAlign::Center, tr!("가운데", "Center", "中央", "居中")),
                (TextAlign::Right, tr!("오른쪽", "Right", "右", "右")),
            ] {
                ui.selectable_value(&mut style.align, align, label);
            }
        });
        if self.draft.is_some() {
            ui.horizontal(|ui| {
                if ui.button(tr!("완료", "Done", "完了", "完成")).clicked() {
                    self.finish_text(true);
                }
                if ui.button(tr!("삭제", "Delete", "削除", "删除")).clicked() {
                    if let Some(draft) = self.draft.as_mut() {
                        draft.value.text.clear();
                    }
                    self.finish_text(true);
                }
            });
        }
    }

    fn canvas(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        if self.tiles.is_empty() {
            ui.label(&self.status);
            if ui
                .button(tr!(
                    "다시 캡처",
                    "Capture again",
                    "再キャプチャ",
                    "重新截图"
                ))
                .clicked()
            {
                self.recapture(ctx);
            }
            return;
        }
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let canvas = Canvas::new(response.rect, self.editor.bounds());
        let pointer = || ctx.input(|i| i.pointer.interact_pos());
        if response.hovered() && self.draft.is_none() {
            let scroll = ctx.input(|i| i.raw_scroll_delta.y);
            if let Some(p) = pointer() {
                self.editor.wheel(canvas.screen(p), (scroll * 2.0) as i32);
            }
        }
        if response.drag_started_by(egui::PointerButton::Secondary) {
            if let Some(p) = response.interact_pointer_pos() {
                self.editor
                    .begin_pan(canvas.screen(p - response.drag_delta()));
            }
        }
        if self.editor.panning() {
            if let Some(p) = pointer() {
                self.editor.pan_to(canvas.screen(p));
            }
            if response.drag_stopped_by(egui::PointerButton::Secondary) {
                self.editor.end_pan();
            }
        }
        let pressed = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
        let released = ctx.input(|i| i.pointer.button_released(egui::PointerButton::Primary));
        if response.contains_pointer() && pressed && !self.show_settings && !self.show_record {
            if let Some(p) = pointer() {
                let p = canvas.screen(p);
                self.finish_text(true);
                let index = if self.editor.tool != Tool::Select {
                    self.editor.text_at(p)
                } else {
                    None
                };
                if let Some(index) = index {
                    self.open_text(Some(index), Rect::default());
                } else if self.editor.tool == Tool::Text {
                    self.text_start = Some(p);
                } else {
                    self.editor.begin(p);
                }
            }
        }
        if let Some(p) = pointer() {
            let p = canvas.screen(p);
            if released {
                if let Some(start) = self.text_start.take() {
                    let from = self.editor.view.to_source(start);
                    let to = self.editor.view.to_source(p);
                    let left = from.x.min(to.x).floor() as i32;
                    let top = from.y.min(to.y).floor() as i32;
                    let width = (from.x - to.x).abs().ceil() as i32;
                    let height = (from.y - to.y).abs().ceil() as i32;
                    let rect = Rect::new(left, top, left + width.max(220), top + height.max(60));
                    if let Some(rect) = rect.intersection(self.editor.bounds()) {
                        self.open_text(None, rect);
                    }
                } else if self.editor.dragging() {
                    self.editor.finish(p);
                }
            } else if self.editor.dragging() {
                self.editor.drag(p);
            }
        }

        let map = |p| canvas.project(self.editor.view.to_screen(p));
        let scale = canvas.scale * self.editor.view.zoom() as f32;
        let map_rect = |r: Rect| {
            UiRect::from_min_max(
                map(Point::new(r.left as f64, r.top as f64)),
                map(Point::new(r.right as f64, r.bottom as f64)),
            )
        };
        painter.rect_filled(response.rect, 0.0, Color32::BLACK);
        for (tile, texture) in self.tiles.iter().zip(&self.textures) {
            painter.image(
                texture.id(),
                map_rect(tile.bounds),
                UiRect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        for (index, item) in self.editor.marks.iter().enumerate() {
            match item {
                Annotation::Shape(mark) => render::paint_mark(&painter, mark, map, scale),
                Annotation::Text(text)
                    if self.draft.as_ref().and_then(|d| d.index) != Some(index) =>
                {
                    render::paint_text(&painter, text, map, scale)
                }
                Annotation::Text(_) => {}
            }
        }
        if let Some(mark) = self.editor.draft() {
            render::paint_mark(&painter, mark, map, scale);
        }
        if let Some(selection) = self.editor.active_selection() {
            painter.rect_stroke(
                map_rect(selection),
                0.0,
                (1.5, Color32::from_rgb(101, 232, 204)),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(draft) = &self.draft {
            let rect = map_rect(draft.value.bounds);
            self.edit_text(ctx, rect, scale);
        }
    }

    fn edit_text(&mut self, ctx: &egui::Context, rect: UiRect, scale: f32) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let color = draft.value.style.color.to_be_bytes();
        let family = if self.fonts.contains(&draft.value.style.font) {
            egui::FontFamily::Name(draft.value.style.font.clone().into())
        } else {
            egui::FontFamily::Proportional
        };
        let align = match draft.value.style.align {
            TextAlign::Left => egui::Align::Min,
            TextAlign::Center => egui::Align::Center,
            TextAlign::Right => egui::Align::Max,
        };
        let finish = ctx.input_mut(|input| {
            let mut ime_in_frame = draft.composing;
            for event in &input.events {
                match event {
                    egui::Event::Ime(egui::ImeEvent::Preedit(text)) => {
                        draft.composing = !text.is_empty();
                        ime_in_frame |= draft.composing;
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(_)) => {
                        draft.composing = false;
                        ime_in_frame = true;
                    }
                    egui::Event::Ime(egui::ImeEvent::Disabled) => draft.composing = false,
                    _ => {}
                }
            }
            if ime_in_frame {
                return None;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::Escape) {
                Some(false)
            } else if input.consume_key(egui::Modifiers::NONE, Key::Enter) {
                Some(true)
            } else {
                None
            }
        });
        egui::Area::new(egui::Id::new("text-draft"))
            .fixed_pos(rect.min)
            .interactable(true)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let edit = egui::TextEdit::multiline(&mut draft.value.text)
                    .font(egui::FontId::new(
                        (draft.value.style.size as f32 * scale).max(3.0),
                        family,
                    ))
                    .text_color(Color32::from_rgb(color[1], color[2], color[3]))
                    .horizontal_align(align)
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::CTRL,
                        Key::Enter,
                    ))
                    .frame(false);
                let response = ui.add_sized(rect.size(), edit);
                if draft.focus {
                    response.request_focus();
                    draft.focus = false;
                }
            });
        if let Some(save) = finish {
            self.finish_text(save);
        }
    }
}

fn receive<T>(receiver: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = match receiver.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => Err(tr!(
            "작업이 중단됐습니다.",
            "The operation stopped.",
            "処理が中断されました。",
            "操作已中断。"
        )
        .to_owned()),
    };
    *receiver = None;
    Some(result)
}

struct Canvas {
    origin: Pos2,
    bounds: Rect,
    scale: f32,
}

impl Canvas {
    fn new(view: UiRect, bounds: Rect) -> Self {
        let scale = (view.width() / bounds.width().max(1) as f32)
            .min(view.height() / bounds.height().max(1) as f32)
            .max(0.001);
        let size = Vec2::new(bounds.width() as f32, bounds.height() as f32) * scale;
        Self {
            origin: view.center() - size / 2.0,
            bounds,
            scale,
        }
    }

    fn screen(&self, p: Pos2) -> Point {
        let offset = (p - self.origin) / self.scale;
        Point::new(
            f64::from(offset.x) + self.bounds.left as f64,
            f64::from(offset.y) + self.bounds.top as f64,
        )
    }

    fn project(&self, p: Point) -> Pos2 {
        self.origin
            + self.scale
                * Vec2::new(
                    (p.x - self.bounds.left as f64) as f32,
                    (p.y - self.bounds.top as f64) as f32,
                )
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.shortcuts(ctx);
        if self.recording.is_some()
            || self.record_pending.is_some()
            || self.record_starting.is_some()
            || self.live
        {
            egui::CentralPanel::default().show(ctx, |ui| self.mini_panel(ctx, ui));
            return;
        }
        if self.show_panel {
            egui::SidePanel::right("controls")
                .min_width(178.0)
                .resizable(true)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.controls(ctx, ui));
                });
        }
        egui::CentralPanel::default().show(ctx, |ui| self.canvas(ctx, ui));
        self.settings_window(ctx);
        self.record_window(ctx);
    }
}

impl App {
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new(tr!("설정", "Settings", "設定", "设置"))
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ComboBox::from_id_salt("language")
                    .selected_text(self.settings.language().name())
                    .show_ui(ui, |ui| {
                        for lang in LANGS {
                            if ui
                                .selectable_label(lang == self.settings.language(), lang.name())
                                .clicked()
                            {
                                self.settings.set_language(lang);
                                self.put_status(self.settings.save());
                            }
                        }
                    });
                ui.separator();
                ui.label(tr!("단축키", "Shortcuts", "ショートカット", "快捷键"));
                for action in Action::ALL {
                    ui.horizontal(|ui| {
                        ui.label(action.label());
                        let editing = self.shortcut_action == Some(action);
                        let chord = self.settings.label(action);
                        if ui.selectable_label(editing, chord).clicked() {
                            self.shortcut_action = Some(action);
                        }
                        if editing {
                            if let Some(result) = self.settings.read_key(ctx, action) {
                                self.shortcut_action = None;
                                self.put_status(result);
                            }
                        }
                    });
                }
                if ui
                    .button(tr!(
                        "기본값 복원",
                        "Restore defaults",
                        "既定値に戻す",
                        "恢复默认"
                    ))
                    .clicked()
                {
                    self.settings.reset_keys();
                    self.put_status(self.settings.save());
                }
                ui.separator();
                if self.update.is_none()
                    && ui
                        .button(tr!(
                            "업데이트 확인",
                            "Check for updates",
                            "更新を確認",
                            "检查更新"
                        ))
                        .clicked()
                {
                    self.update = Some(settings::check_update(ctx));
                    self.update_version = None;
                    self.status.clear();
                }
                if let Some(version) = &self.update_version {
                    ui.hyperlink_to(format!("Picagil {version}"), settings::RELEASES);
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
            });
        self.show_settings = open;
        if !open {
            self.shortcut_action = None;
        }
    }

    fn record_window(&mut self, ctx: &egui::Context) {
        if !self.show_record {
            return;
        }
        let mut open = true;
        let mut start = false;
        egui::Window::new(tr!("녹화", "Record", "録画", "录制"))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.checkbox(
                    &mut self.record_selection,
                    tr!("선택 영역", "Selected area", "選択範囲", "选区"),
                );
                if !self.record_selection {
                    let monitor = tr!("모니터", "Monitor", "モニター", "显示器");
                    egui::ComboBox::from_id_salt("record-monitor")
                        .selected_text(format!("{monitor} {}", self.record_monitor + 1))
                        .show_ui(ui, |ui| {
                            for (index, tile) in self.tiles.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.record_monitor,
                                    index,
                                    format!(
                                        "{monitor} {} · {} × {}",
                                        index + 1,
                                        tile.bounds.width(),
                                        tile.bounds.height()
                                    ),
                                );
                            }
                        });
                }
                ui.add_enabled(
                    cfg!(target_os = "macos"),
                    egui::Checkbox::new(
                        &mut self.record_pointer,
                        tr!(
                            "포인터 포함",
                            "Include pointer",
                            "ポインターを含む",
                            "包含指针"
                        ),
                    ),
                );
                ui.add_enabled(
                    cfg!(target_os = "linux"),
                    egui::Checkbox::new(
                        &mut self.record_system,
                        tr!("시스템 소리", "System audio", "システム音声", "系统声音"),
                    ),
                );
                ui.checkbox(
                    &mut self.record_mic,
                    tr!("마이크", "Microphone", "マイク", "麦克风"),
                );
                ui.checkbox(
                    &mut self.record_countdown,
                    tr!(
                        "3초 카운트다운",
                        "3-second countdown",
                        "3秒のカウントダウン",
                        "3 秒倒计时"
                    ),
                );
                ui.checkbox(
                    &mut self.record_split,
                    tr!("나눠 저장", "Split recording", "分割保存", "分段保存"),
                );
                if self.record_split {
                    ui.add(
                        egui::DragValue::new(&mut self.record_minutes)
                            .range(1..=180)
                            .suffix(" min"),
                    );
                }
                start = ui
                    .button(tr!(
                        "녹화 시작…",
                        "Start recording…",
                        "録画を開始…",
                        "开始录制…"
                    ))
                    .clicked();
            });
        if start {
            let target = if self.record_selection {
                self.editor.copy_rect().and_then(|area| {
                    self.tiles
                        .iter()
                        .position(|tile| tile.bounds.intersection(area) == Some(area))
                        .map(|index| (index, area))
                })
            } else {
                self.tiles
                    .get(self.record_monitor)
                    .map(|tile| (self.record_monitor, tile.bounds))
            };
            if let Some((index, area)) = target {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("MP4", &["mp4"])
                    .set_file_name("Picagil.mp4")
                    .save_file()
                {
                    let delay = if self.record_countdown { 3 } else { 0 };
                    self.record_pending = Some((
                        Instant::now() + Duration::from_secs(delay),
                        record::Settings {
                            area,
                            monitor_id: self.monitor_ids[index],
                            monitor_bounds: self.tiles[index].bounds,
                            path,
                            pointer: self.record_pointer,
                            system: self.record_system,
                            mic: self.record_mic,
                            split: self.record_split.then_some(self.record_minutes),
                        },
                    ));
                    self.status.clear();
                    self.small_window(ctx);
                    open = false;
                }
            } else {
                self.status = tr!(
                    "녹화할 모니터나 한 모니터 안의 영역을 선택하세요.",
                    "Select a monitor or an area within one monitor.",
                    "モニターまたは一台のモニター内の範囲を選んでください。",
                    "请选择一台显示器或一台显示器内的区域。"
                )
                .to_owned();
            }
        }
        self.show_record = open;
    }

    fn mini_panel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            if let Some((when, _)) = &self.record_pending {
                let left = when.saturating_duration_since(Instant::now()).as_secs_f32();
                ui.heading(format!("{:.0}", left.ceil()));
                if ui
                    .button(tr!("취소", "Cancel", "キャンセル", "取消"))
                    .clicked()
                {
                    self.record_pending = None;
                    self.restore_size(ctx);
                }
            } else if self.record_starting.is_some() {
                ui.label(tr!(
                    "녹화 준비 중",
                    "Starting recording",
                    "録画を準備中",
                    "正在准备录制"
                ));
            } else if let Some(recording) = self.recording.as_mut() {
                let seconds = recording.seconds();
                ui.heading(format!("{:02}:{:02}", seconds / 60, seconds % 60));
                if ui
                    .button(tr!("녹화 중지", "Stop recording", "録画を停止", "停止录制"))
                    .clicked()
                {
                    recording.request_stop();
                }
            } else {
                ui.heading(tr!("실화면", "Live", "ライブ", "实时画面"));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.pending_capture.is_none(),
                            egui::Button::new(tr!("순간캡처", "Snapshot", "キャプチャ", "截图")),
                        )
                        .clicked()
                    {
                        self.recapture(ctx);
                    }
                    if ui
                        .button(tr!(
                            "편집 복귀",
                            "Back to editing",
                            "編集に戻る",
                            "返回编辑"
                        ))
                        .clicked()
                    {
                        self.live = false;
                        self.restore_size(ctx);
                    }
                });
                ui.label(&self.status);
            }
        });
    }
}
