use super::*;
use crate::toolbar::{Action, Toolbar};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
};

struct Apartment;
impl Apartment {
    fn new() -> Self {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        Self
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn solid(bounds: Rect, color: [u8; 4]) -> Tile {
    Tile {
        bounds,
        pixels: color.repeat((bounds.width() * bounds.height()) as usize),
    }
}

fn at(image: &Image, x: u32, y: u32) -> &[u8] {
    let i = ((y * image.width + x) * 4) as usize;
    &image.pixels[i..i + 4]
}

#[test]
fn crop_preserves_negative_origins_and_black_gaps() {
    let left = solid(Rect::new(-192, 120, 0, 500), [2, 4, 6, 0]);
    let right = solid(Rect::new(0, 290, 320, 520), [9, 8, 7, 0]);
    let image = crop(&[left, right], Rect::new(-160, 240, 240, 480)).unwrap();
    assert_eq!((image.width, image.height), (400, 240));
    assert_eq!(at(&image, 0, 0), [2, 4, 6, 255]);
    assert_eq!(at(&image, 159, 80), [2, 4, 6, 255]);
    assert_eq!(at(&image, 160, 49), [0, 0, 0, 255]);
    assert_eq!(at(&image, 160, 50), [9, 8, 7, 255]);
    assert_eq!(at(&image, 399, 239), [9, 8, 7, 255]);
}

#[test]
fn wic_output_is_pixel_identical_when_drawing_zoomed_and_selecting_backwards() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 900, 600);
    let mut tile = solid(bounds, [252, 251, 250, 0]);
    for (x, y, color) in
        [(100, 60, 1), (400, 60, 2), (100, 236, 3), (400, 236, 4)]
    {
        tile.pixels[(y * 900 + x) * 4] = color;
    }
    let tiles = [tile];
    let frame = |zoomed| {
        let mut editor = Editor::new(vec![bounds]);
        let start = Point::new(100.0, 60.0);
        if zoomed {
            editor.wheel(start, 360);
        }
        for (tool, a, b) in [
            (Tool::Rectangle, (130, 90), (230, 190)),
            (Tool::Ellipse, (240, 120), (300, 160)),
            (Tool::Arrow, (380, 190), (330, 110)),
            (Tool::Pen, (90, 210), (410, 210)),
            (Tool::Line, (130, 75), (215, 80)),
            (Tool::Line, (330, 150), (325, 195)),
        ] {
            editor.set_tool(tool);
            let screen = |(x, y): (i32, i32)| {
                let scale = if zoomed { 2.0 } else { 1.0 };
                Point::new(
                    100.0 + (x - 100) as f64 * scale,
                    60.0 + (y - 60) as f64 * scale,
                )
            };
            assert!(editor.begin(screen(a)));
            editor.finish(screen(b));
        }
        editor.set_tool(Tool::Select);
        if zoomed {
            assert!(editor.begin(Point::new(700.0, 412.0)));
            editor.finish(start);
            editor.wheel(start, 240);
            assert_eq!(editor.view.zoom(), 4.0);
        } else {
            assert!(editor.begin(start));
            editor.finish(Point::new(400.0, 236.0));
        }
        g.compose(&tiles, &editor.marks, editor.copy_rect().unwrap())
            .unwrap()
    };
    let normal = frame(false);
    let zoomed = frame(true);
    assert_eq!((normal.width, normal.height), (301, 177));
    assert_eq!((zoomed.width, zoomed.height), (301, 177));
    assert!(normal.pixels == zoomed.pixels);
    for (x, y, blue) in [(0, 0, 1), (300, 0, 2), (0, 176, 3), (300, 176, 4)] {
        assert_eq!(at(&normal, x, y), [blue, 251, 250, 255]);
    }
    for (x, y) in [(30, 50), (170, 60), (235, 58), (0, 150), (300, 150)] {
        assert_eq!(at(&normal, x, y), [0x46, 0x3f, 0xf4, 255], "{x}, {y}");
    }
    let thickness = (20..40).filter(|&x| at(&normal, x, 50)[1] < 100).count();
    assert_eq!(thickness, 4);
    assert_eq!(at(&normal, 75, 15), [0x46, 0x3f, 0xf4, 255]);
    assert_eq!(at(&normal, 230, 120), [0x46, 0x3f, 0xf4, 255]);
}

#[test]
fn right_menu_scales_and_top_center_stays_available_for_drawing() {
    for (bounds, dpi) in [
        (Rect::new(0, 0, 1920, 1080), 1.0),
        (Rect::new(-1920, -200, 0, 880), 1.5),
        (Rect::new(0, 0, 1024, 600), 2.0),
    ] {
        let top = Point::new(
            (bounds.left + bounds.width() / 2) as f64,
            bounds.top as f64,
        );
        for (text_mode, editing) in
            [(false, false), (true, false), (true, true)]
        {
            let mut toolbar = Toolbar::new(bounds, dpi);
            toolbar.update(bounds, dpi, text_mode, editing);
            for i in 0..84 {
                assert_eq!(
                    toolbar.hit(Point::new(top.x, top.y + i as f64)),
                    None
                );
            }
            let mut live = None;
            let mut record = None;
            let mut close = None;
            let mut copy = None;
            for y in bounds.top..bounds.bottom {
                for x in (bounds.left..bounds.right).step_by(4) {
                    let p = Point::new(x as f64, y as f64);
                    match toolbar.hit(p) {
                        Some(Action::Live) => live = Some(p),
                        Some(Action::Record) => record = Some(p),
                        Some(Action::Close) => close = Some(p),
                        Some(Action::Copy | Action::FinishText) => {
                            copy = Some(p)
                        }
                        _ => {}
                    }
                }
            }
            let (live, close, copy) =
                (live.unwrap(), close.unwrap(), copy.unwrap());
            let record = record.unwrap();
            assert!(live.x < record.x && record.x < close.x);
            assert_eq!(live.y, close.y);
            assert!(live.y > copy.y);
            let editor = Editor::new(vec![bounds]);
            assert!(toolbar.enabled(Action::Live, &editor));
            assert!(toolbar.enabled(Action::Close, &editor));
            toolbar.visible = false;
            assert_eq!(toolbar.hit(live), None);
            assert_eq!(toolbar.hit(close), None);
        }
    }
}

#[test]
fn menu_background_drags_and_buttons_keep_their_actions() {
    let bounds = Rect::new(0, 0, 1280, 800);
    let mut menu = Toolbar::new(bounds, 1.0);
    // 제목, 배율 버튼, 사각형 버튼, 메뉴 안쪽의 왼쪽 여백.
    for x in [1081.0, 1172.0, 1263.0] {
        assert_eq!(menu.hit(Point::new(x, 119.0)), Some(Action::MoveToolbar));
    }
    let title = Point::new(1145.0, 158.0);
    let margin = Point::new(1087.0, 224.0);
    assert_eq!(menu.hit(title), Some(Action::MoveToolbar));
    assert_eq!(menu.hit(margin), Some(Action::MoveToolbar));
    assert_eq!(menu.hit(Point::new(1223., 158.)), Some(Action::ResetZoom));
    assert_eq!(
        menu.hit(Point::new(1130., 224.)),
        Some(Action::Tool(Tool::Rectangle))
    );
    assert_eq!(
        menu.hit(Point::new(1130., 333.)),
        Some(Action::Tool(Tool::Text))
    );
    assert_eq!(
        menu.hit(Point::new(1211., 333.)),
        Some(Action::Tool(Tool::Line))
    );
    menu.begin_move(margin);
    menu.move_to(Point::new(30., 224.), bounds, 1.);
    menu.end_move();
    assert_eq!(menu.hit(title), None);
    for x in [24.0, 115.0, 206.0] {
        assert_eq!(menu.hit(Point::new(x, 119.0)), Some(Action::MoveToolbar));
    }
    assert_eq!(menu.hit(Point::new(88., 158.)), Some(Action::MoveToolbar));
    assert_eq!(menu.hit(Point::new(166., 158.)), Some(Action::ResetZoom));
    assert_eq!(
        menu.hit(Point::new(73., 224.)),
        Some(Action::Tool(Tool::Rectangle))
    );
}

#[test]
fn moving_menu_between_displays_keeps_it_reachable_and_allows_cancel() {
    let first = Rect::new(0, 0, 1280, 800);
    let second = Rect::new(-960, -80, 0, 520);
    let mut menu = Toolbar::new(first, 1.);
    let start = Point::new(1145., 158.);
    menu.begin_move(start);
    menu.move_to(Point::new(-959., -79.), second, 2.);
    assert_eq!(menu.bounds, second);
    assert_eq!(menu.hit(Point::new(-940., -60.)), Some(Action::MoveToolbar));
    menu.cancel_move();
    assert_eq!(menu.bounds, first);
    assert_eq!(menu.hit(start), Some(Action::MoveToolbar));
    menu.begin_move(start);
    menu.move_to(Point::new(-1., 519.), second, 2.);
    menu.end_move();
    menu.update(second, 2., true, true);
    let mut found = (false, false, false);
    for y in second.top..second.bottom {
        for x in (second.left..second.right).step_by(6) {
            match menu.hit(Point::new(x as f64, y as f64)) {
                Some(Action::MoveToolbar) => found.0 = true,
                Some(Action::Live) => found.1 = true,
                Some(Action::Close) => found.2 = true,
                _ => {}
            }
        }
    }
    assert_eq!(found, (true, true, true));
}

#[test]
fn selection_buttons_fit_beside_portrait_toolbar() {
    let bounds = Rect::new(0, 0, 720, 1280);
    let toolbar = Toolbar::new(bounds, 2.0);
    for (_, r) in
        toolbar.selection_buttons(bounds, Point::new(300.0, 400.0), 2.0)
    {
        assert_eq!(r.intersection(bounds), Some(r));
        assert_eq!(
            toolbar.hit(Point::new((r.right - 1) as f64, r.top as f64)),
            None
        );
    }
}

#[test]
fn selection_buttons_sit_below_and_leave_room_for_size_badge() {
    let bounds = Rect::new(0, 0, 1280, 800);
    let mut toolbar = Toolbar::new(bounds, 1.0);
    toolbar.visible = false;
    let pair = |bottom: i32| {
        toolbar.selection_buttons(bounds, Point::new(500.0, bottom as f64), 1.0)
    };
    assert_eq!(pair(300)[1].1, Rect::new(440, 306, 500, 340));
    assert_eq!(pair(800)[1].1, Rect::new(440, 760, 500, 794));
    for top in 0..800 {
        for bottom in top + 1..=800 {
            let r = pair(bottom)[0].1;
            let badge =
                size_badge_top(top as f32, bottom as f32, 800.0, 1.0, false);
            assert!(badge >= 0.0 && badge + 26.0 <= 800.0);
            assert!(
                badge + 26.0 <= r.top as f32 || badge >= r.bottom as f32,
                "{top}..{bottom}: {badge} {r:?}"
            );
        }
    }
}

#[test]
fn clipboard_error_stays_above_selection_buttons() {
    let bounds = Rect::new(0, 0, 1280, 800);
    let toolbar = Toolbar::new(bounds, 1.0);
    let buttons =
        toolbar.selection_buttons(bounds, Point::new(800.0, 780.0), 1.0);
    let top = buttons[0].1.top;
    let (scale, notice) = toolbar.notice_layout(bounds, Some(top));
    assert!(notice.bottom * scale < top as f32);
}

#[test]
fn clipboard_error_does_not_cover_toolbar_or_close_button() {
    for (bounds, dpi) in [
        (Rect::new(0, 0, 1024, 600), 2.0),
        (Rect::new(-1280, -180, 0, 540), 1.5),
        (Rect::new(0, 0, 1920, 1080), 1.0),
        (Rect::new(0, 0, 1080, 1920), 2.0),
    ] {
        let toolbar = Toolbar::new(bounds, dpi);
        let (scale, r) = toolbar.notice_layout(bounds, None);
        assert!(
            r.left >= 0.0
                && r.top >= 0.0
                && r.right > r.left
                && r.bottom > r.top
        );
        assert!(r.right * scale <= bounds.width() as f32);
        assert!(r.bottom * scale <= bounds.height() as f32);
        for y in (r.top * scale) as i32..(r.bottom * scale).ceil() as i32 {
            for x in (r.left * scale) as i32..(r.right * scale).ceil() as i32 {
                let p = Point::new(
                    (bounds.left + x) as f64,
                    (bounds.top + y) as f64,
                );
                assert_eq!(toolbar.hit(p), None, "{bounds:?} {p:?}");
            }
        }
    }
}

fn offscreen(g: &Graphics, bounds: Rect, draw: impl FnOnce(Preview)) -> Image {
    let (width, height) = (bounds.width() as u32, bounds.height() as u32);
    let mut pixels = vec![0; (width * height * 4) as usize];
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(
            &CLSID_WICImagingFactory,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .unwrap();
        let bitmap = wic
            .CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .unwrap();
        let target = g
            .factory
            .CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: pixel_format(D2D1_ALPHA_MODE_PREMULTIPLIED),
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
            .unwrap();
        draw(Preview {
            canvas: Canvas::new(target).unwrap(),
            cache: vec![],
            bounds,
        });
        bitmap
            .CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .unwrap();
    }
    Image {
        width,
        height,
        pixels,
    }
}

#[test]
fn update_hint_follows_toolbar_without_intercepting_input() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 1280, 800);
    let mut toolbar = Toolbar::new(bounds, 1.0);
    let paint = |toolbar: &Toolbar, bounds: Rect, editor: &Editor| {
        offscreen(&g, bounds, |preview| {
            preview
                .canvas
                .draw(|c| {
                    c.fill(
                        area(
                            0.0,
                            0.0,
                            bounds.width() as f32,
                            bounds.height() as f32,
                        ),
                        0xffffff,
                        1.0,
                    );
                    toolbar.paint_update_hint(c, &g, editor, "v9.10.0");
                    Ok(())
                })
                .unwrap();
        })
    };
    let mut editor = Editor::new(vec![bounds]);
    assert_eq!(
        at(&paint(&toolbar, bounds, &editor), 866, 673),
        [42, 31, 25, 255]
    );
    assert_eq!(toolbar.hit(Point::new(866.0, 673.0)), None);
    editor.selection = Some(Rect::new(900, 500, 1041, 654));
    assert_eq!(at(&paint(&toolbar, bounds, &editor), 902, 670), [255; 4]);
    editor.selection = None;

    toolbar.begin_move(Point::new(1090.0, 115.0));
    toolbar.move_to(Point::new(10.0, 115.0), bounds, 1.0);
    toolbar.end_move();
    assert_eq!(
        at(&paint(&toolbar, bounds, &editor), 202, 673),
        [42, 31, 25, 255]
    );
    toolbar.visible = false;
    assert_eq!(at(&paint(&toolbar, bounds, &editor), 202, 673), [255; 4]);

    let portrait = Rect::new(0, 0, 720, 1280);
    let mut toolbar = Toolbar::new(portrait, 2.0);
    assert_eq!(
        at(&paint(&toolbar, portrait, &editor), 30, 1168),
        [42, 31, 25, 255]
    );
    toolbar.begin_move(Point::new(340.0, 70.0));
    toolbar.move_to(Point::new(196.0, 70.0), portrait, 2.0);
    toolbar.end_move();
    assert_eq!(
        at(&paint(&toolbar, portrait, &editor), 220, 1260),
        [42, 31, 25, 255]
    );

    let portrait = Rect::new(0, 0, 1080, 1920);
    let mut toolbar = Toolbar::new(portrait, 2.0);
    toolbar.begin_move(Point::new(700.0, 390.0));
    toolbar.move_to(Point::new(376.0, 390.0), portrait, 2.0);
    toolbar.end_move();
    assert_eq!(
        at(&paint(&toolbar, portrait, &editor), 20, 1507),
        [42, 31, 25, 255]
    );

    let narrow = Rect::new(0, 0, 400, 800);
    let mut toolbar = Toolbar::new(narrow, 1.0);
    toolbar.begin_move(Point::new(210.0, 115.0));
    toolbar.move_to(Point::new(118.0, 115.0), narrow, 1.0);
    toolbar.end_move();
    assert_eq!(
        at(&paint(&toolbar, narrow, &editor), 138, 715),
        [42, 31, 25, 255]
    );
}

#[test]
fn preview_shows_toolbar_but_copy_contains_original_pixels_under_it() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 1280, 800);
    let tiles = [solid(bounds, [255, 253, 252, 0])];
    let toolbar = Toolbar::new(bounds, 1.25);
    let mut editor = Editor::new(vec![bounds]);
    editor.set_tool(Tool::Rectangle);
    assert!(editor.begin(Point::new(300.0, 200.0)));
    editor.finish(Point::new(500.0, 400.0));
    editor.set_tool(Tool::Select);
    assert!(editor.begin(Point::new(0.0, 0.0)));
    editor.finish(Point::new(1279.0, 799.0));
    let preview = offscreen(&g, bounds, |mut surface| {
        surface
            .paint(&g, &tiles, &editor, None, 1.25, |c| {
                toolbar.paint(c, &g, &editor, bounds, &Default::default());
            })
            .unwrap();
    });
    let image = g
        .compose(&tiles, &editor.marks, editor.copy_rect().unwrap())
        .unwrap();
    for (x, action) in [(1090, Action::Copy), (1195, Action::CopyFullScreen)] {
        assert_eq!(toolbar.hit(Point::new(x as f64, 620.0)), Some(action));
        assert_ne!(at(&preview, x, 620), at(&image, x, 620));
        assert_eq!(at(&image, x, 620), [255, 253, 252, 255]);
    }
    assert_eq!(at(&image, 0, 0), [255, 253, 252, 255]);
    assert_eq!(at(&preview, 300, 250), at(&image, 300, 250));
    assert_eq!(at(&image, 300, 250), [70, 63, 244, 255]);
}

fn sample_text(bounds: Rect, text: &str) -> picagil::model::TextBox {
    picagil::model::TextBox {
        bounds,
        text: text.to_owned(),
        style: Default::default(),
    }
}

#[test]
fn directwrite_wraps_korean_and_maps_utf16_caret_and_alignment() {
    use picagil::model::TextAlign;
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let mut item = sample_text(Rect::new(60, 50, 450, 205), "");
    let (empty, height) = g.layout(&item).unwrap().caret(0).unwrap();
    assert_eq!(empty, Point::new(66., 56.));
    assert!(height > 0.0);
    item.text = "첫 줄\r\n다음 줄".into();
    let second = "첫 줄\r\n".encode_utf16().count() as u32;
    let layout = g.layout(&item).unwrap();
    let (pos, line) = layout.caret(second).unwrap();
    assert!(pos.y >= empty.y + height as f64 - 1.0);
    assert_eq!(
        layout
            .index_at(Point::new(pos.x + 0.1, pos.y + line as f64 / 2.), 0.)
            .unwrap(),
        second
    );
    let wide = layout.height().unwrap();
    item.bounds.right = 111;
    assert!(g.layout(&item).unwrap().height().unwrap() > wide);
    item.bounds.right = 450;
    item.text = "가나".into();
    item.style.align = TextAlign::Center;
    let center = g.layout(&item).unwrap().caret(0).unwrap().0;
    item.style.align = TextAlign::Right;
    let end = g.layout(&item).unwrap().caret(0).unwrap().0;
    assert!(empty.x < center.x && center.x < end.x);
    item.style.size = 42;
    assert!(g.layout(&item).unwrap().height().unwrap() > height as i32 + 12);
}

#[test]
fn text_copy_excludes_edit_ui_and_matches_after_pan_zoom_and_reverse_selection()
{
    use picagil::model::TextAlign;
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 1280, 800);
    let background = [255, 255, 255, 0];
    let tiles = [solid(bounds, background)];
    let mut editor = Editor::new(vec![bounds]);
    let mut first =
        sample_text(Rect::new(90, 80, 362, 174), "도움말\r\n위치 확인");
    first.style.bold = true;
    first.style.color = 0xd41622;
    let mut second = sample_text(Rect::new(103, 178, 390, 220), "다음 상자");
    second.style.italic = true;
    second.style.underline = true;
    second.style.color = 0x1347e1;
    second.style.align = TextAlign::Right;
    editor.set_text(None, first.clone());
    editor.set_text(None, second);
    let mut draft = Draft::new(Some(0), first);
    draft.selection = (0, 3);
    let active = offscreen(&g, bounds, |mut preview| {
        preview
            .paint(&g, &tiles, &editor, Some(&draft), 1.0, |_| {})
            .unwrap();
    });
    let roi = Rect::new(100, 60, 401, 237);
    let expected = g.compose(&tiles, &editor.marks, roi).unwrap();
    assert_ne!(at(&active, 362, 80), at(&expected, 262, 20));
    assert_eq!(at(&expected, 262, 20), [255; 4]);
    assert!(
        expected
            .pixels
            .chunks_exact(4)
            .any(|p| p[2] > 180 && p[0] < 90 && p[1] < 90)
    );
    assert!(
        expected
            .pixels
            .chunks_exact(4)
            .any(|p| p[0] > 190 && p[2] < 85)
    );
    let origin = Point::new(100., 60.);
    editor.wheel(origin, 360);
    assert!(editor.begin_pan(Point::new(500., 235.)));
    editor.pan_to(Point::new(475., 225.));
    editor.end_pan();
    editor.set_tool(Tool::Select);
    assert!(editor.begin(Point::new(675., 402.)));
    editor.finish(Point::new(75., 50.));
    assert_eq!(editor.copy_rect(), Some(roi));
    let output = g
        .compose(&tiles, &editor.marks, editor.copy_rect().unwrap())
        .unwrap();
    assert_eq!((output.width, output.height), (301, 177));
    assert!(output.pixels == expected.pixels);
}

#[test]
fn text_draft_replaces_existing_preview_without_duplicate_glyphs() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 700, 420);
    let tiles = [solid(bounds, [255, 255, 255, 0])];
    let mut editor = Editor::new(vec![bounds]);
    let mut initial = sample_text(Rect::new(100, 70, 400, 170), "이전 내용");
    editor.set_text(None, initial.clone());
    initial.text.clear();
    let mut draft = Draft::new(Some(0), initial);
    draft.caret_on = false;
    let active = offscreen(&g, bounds, |mut preview| {
        preview
            .paint(&g, &tiles, &editor, Some(&draft), 1.0, |_| {})
            .unwrap();
    });
    for y in 76..158 {
        for x in 106..390 {
            assert_eq!(at(&active, x, y), [255; 4]);
        }
    }
    let original = g
        .compose(&tiles, &editor.marks, Rect::new(106, 76, 390, 158))
        .unwrap();
    assert!(original.pixels.iter().any(|&p| p < 230));
}

#[test]
fn startup_guide_is_centered_in_preview_only() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(-1024, -120, 0, 600);
    let tiles = [solid(bounds, [246, 240, 235, 0])];
    let editor = Editor::new(vec![bounds]);
    let toolbar = Toolbar::new(bounds, 1.0);
    let frame = |t| {
        offscreen(&g, bounds, |mut surface| {
            surface
                .paint(&g, &tiles, &editor, None, 1.0, |c| {
                    toolbar.paint(c, &g, &editor, bounds, &Default::default());
                    paint_splash(c, &g, bounds, 1.0, t);
                })
                .unwrap();
        })
    };
    let preview = frame(0.5);
    let (rect, _) = splash_layout(bounds, 1.0);
    assert_eq!((rect.width(), rect.height()), (420, 167));
    let small = Rect::new(-240, 0, 0, 130);
    let fitted = splash_layout(small, 2.0).0;
    assert_eq!(fitted.intersection(small), Some(fitted));
    let output = g.compose(&tiles, &editor.marks, bounds).unwrap();
    assert_ne!(at(&frame(0.0), 330, 360), at(&preview, 330, 360));
    assert_eq!(at(&frame(1.0), 512, 360), at(&output, 512, 360));
    assert_eq!(at(&output, 512, 360), [246, 240, 235, 255]);
    for x in [330, 694] {
        assert_ne!(at(&preview, x, 360), at(&output, x, 360));
    }
    for (x, y) in [(275, 360), (749, 360), (512, 250), (512, 470)] {
        assert_eq!(at(&preview, x, y), at(&output, x, y));
    }
}

#[test]
fn recapture_replaces_cached_pixels_at_the_same_coordinates() {
    let _apartment = Apartment::new();
    let g = Graphics::new().unwrap();
    let bounds = Rect::new(0, 0, 128, 96);
    let editor = Editor::new(vec![bounds]);
    let output = offscreen(&g, bounds, |mut surface| {
        surface
            .paint(
                &g,
                &[solid(bounds, [12, 23, 34, 0])],
                &editor,
                None,
                1.0,
                |_| {},
            )
            .unwrap();
        surface.clear_capture();
        surface
            .paint(
                &g,
                &[solid(bounds, [76, 87, 98, 0])],
                &editor,
                None,
                1.0,
                |_| {},
            )
            .unwrap();
    });
    assert_eq!(at(&output, 64, 48), [76, 87, 98, 255]);
}

// 언어 상태는 프로세스 전체에 적용되므로 언어마다 별도 시험 프로세스를 사용한다.
#[test]
fn every_language_fits_its_buttons_and_dialogs() {
    use picagil::i18n::{self, LANGS, Lang};
    use picagil::model::{TextStyle, Tool};
    const TEST: &str =
        "render::tests::every_language_fits_its_buttons_and_dialogs";
    const PREFIX: &str = "PicagilLang-";
    let Some(code) = std::env::args()
        .find_map(|a| a.strip_prefix(PREFIX).map(str::to_owned))
    else {
        let children = LANGS.map(|lang| {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, &format!("{PREFIX}{}", lang.code())])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        });
        for child in children {
            let output = child.wait_with_output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}"
            );
        }
        return;
    };
    let lang = Lang::from_code(&code).unwrap();
    let _apartment = Apartment::new();
    // 실행 중 언어를 바꿀 때처럼 이미 만든 그래픽 자원의 글꼴을 교체한다.
    let mut g = Graphics::new().unwrap();
    i18n::set(lang);
    g.reload_fonts().unwrap();
    let bounds = Rect::new(0, 0, 1280, 800);
    let screen = |text_mode, editing, moving| {
        let mut editor = Editor::new(vec![bounds]);
        editor.set_tool(if text_mode { Tool::Text } else { Tool::Select });
        let mut toolbar = Toolbar::new(bounds, 1.0);
        toolbar.update(bounds, 1.0, text_mode, editing);
        if moving {
            toolbar.begin_move(Point::new(1090.0, 115.0));
        }
        let buttons =
            toolbar.selection_buttons(bounds, Point::new(800.0, 600.0), 1.0);
        offscreen(&g, bounds, |preview| {
            preview
                .canvas
                .draw(|c| {
                    toolbar.paint(
                        c,
                        &g,
                        &editor,
                        bounds,
                        &TextStyle::default(),
                    );
                    toolbar.paint_selection_buttons(c, &g, bounds, buttons);
                    toolbar.paint_update_hint(c, &g, &editor, "v10.10.10");
                    paint_splash(c, &g, bounds, 1.0, 0.5);
                    Ok(())
                })
                .unwrap();
        })
    };
    screen(false, false, false);
    screen(true, true, false);
    screen(true, false, true);
    // 공간이 좁을 때 두 줄로 나뉘는 업데이트 안내.
    let narrow = Rect::new(0, 0, 400, 800);
    let toolbar = Toolbar::new(narrow, 1.0);
    offscreen(&g, narrow, |preview| {
        preview
            .canvas
            .draw(|c| {
                let editor = Editor::new(vec![narrow]);
                toolbar.paint_update_hint(c, &g, &editor, "v10.10.10");
                Ok(())
            })
            .unwrap();
    });
    for id in 102..=106 {
        let (texts, _) = crate::popup::tests::draw_dialog(id);
        if lang != Lang::Ko {
            for text in texts {
                assert!(
                    !text.chars().any(|c| ('가'..='힣').contains(&c)),
                    "{id}: {text}"
                );
            }
        }
    }
    let clipped = overflow::take();
    assert!(clipped.is_empty(), "{lang:?} {clipped:#?}");
}
