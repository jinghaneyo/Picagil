use crate::text_box::Draft;
use picagil::{
    editor::Editor,
    model::{Annotation, Image, Mark, Point, Rect, Tile, Tool},
};
use picagil::{i18n, tr};
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY, HWND},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{Error, HSTRING, Interface, Result},
};
use windows_numerics::{Matrix3x2, Vector2};

#[path = "text_layout.rs"]
mod text_layout;

// 시험에서 그린 모든 문구가 지정한 칸에 들어가는지 기록한다.
#[cfg(test)]
pub(crate) mod overflow {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static CLIPPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub fn check(text: &str, bounds: BoxF, font: &IDWriteTextFormat) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let factory: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            factory
                .CreateTextLayout(&utf16, font, 1000.0, 100.0)
                .unwrap()
                .GetMetrics(&mut metrics)
                .unwrap();
        }
        let width = bounds.right - bounds.left;
        if metrics.width > width {
            CLIPPED.with(|c| {
                c.borrow_mut()
                    .push(format!("{text}: {:.1} > {width:.1}", metrics.width))
            });
        }
    }

    pub fn take() -> Vec<String> {
        CLIPPED.with(|c| c.take())
    }
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

pub type BoxF = D2D_RECT_F;

pub fn area(x: f32, y: f32, width: f32, height: f32) -> BoxF {
    BoxF {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

pub fn vec2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn vector(p: Point) -> Vector2 {
    vec2(p.x as f32, p.y as f32)
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}

fn pixel_format(alpha: D2D1_ALPHA_MODE) -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: alpha,
    }
}

fn ui_font(
    factory: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> Result<IDWriteTextFormat> {
    let lang = i18n::current();
    unsafe {
        let format = factory.CreateTextFormat(
            &HSTRING::from(lang.font()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            &HSTRING::from(match lang {
                i18n::Lang::Ko => "ko-KR",
                i18n::Lang::En => "en-US",
                i18n::Lang::Ja => "ja-JP",
                i18n::Lang::Zh => "zh-CN",
            }),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        Ok(format)
    }
}

pub struct Graphics {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    round: ID2D1StrokeStyle,
    pub heading: IDWriteTextFormat,
    pub label: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    splash_heading: IDWriteTextFormat,
    splash_title_width: f32,
}

impl Graphics {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let text: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let splash_heading = ui_font(&text, 28.0, DWRITE_FONT_WEIGHT_BOLD)?;
            let title: Vec<u16> = "Picagil".encode_utf16().collect();
            let layout =
                text.CreateTextLayout(&title, &splash_heading, 292.0, 44.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Self {
                round: factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        ..Default::default()
                    },
                    None,
                )?,
                factory,
                heading: ui_font(&text, 16.0, DWRITE_FONT_WEIGHT_BOLD)?,
                label: ui_font(&text, 13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                small: ui_font(&text, 11.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                splash_heading,
                splash_title_width: metrics.width.ceil(),
                dwrite: text,
            })
        }
    }

    /// 창과 비트맵은 유지하고 현재 언어의 화면 글꼴만 다시 만든다.
    pub fn reload_fonts(&mut self) -> Result<()> {
        let heading = ui_font(&self.dwrite, 16.0, DWRITE_FONT_WEIGHT_BOLD)?;
        let label = ui_font(&self.dwrite, 13.0, DWRITE_FONT_WEIGHT_BOLD)?;
        self.small = ui_font(&self.dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL)?;
        self.heading = heading;
        self.label = label;
        Ok(())
    }

    pub fn compose(
        &self,
        tiles: &[Tile],
        marks: &[Annotation],
        selection: Rect,
    ) -> Result<Image> {
        let mut image = crop(tiles, selection)?;
        if marks.is_empty() {
            return Ok(image);
        }
        // 복사는 선택 크기의 메모리 위에 확정된 도형만 원본 배율로 다시 그린다.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )?;
            let bitmap = wic.CreateBitmapFromMemory(
                image.width,
                image.height,
                &GUID_WICPixelFormat32bppPBGRA,
                image.width * 4,
                &image.pixels,
            )?;
            let target = self.factory.CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: pixel_format(D2D1_ALPHA_MODE_PREMULTIPLIED),
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )?;
            let canvas = Canvas::new(target)?;
            canvas.draw(|c| {
                c.transform(Matrix3x2::translation(
                    -(selection.left as f32),
                    -(selection.top as f32),
                ));
                for mark in marks {
                    c.annotation(self, mark)?;
                }
                Ok(())
            })?;
            drop(canvas);
            bitmap.CopyPixels(
                std::ptr::null(),
                image.width * 4,
                &mut image.pixels,
            )?;
        }
        Ok(image)
    }
}

pub fn splash_layout(bounds: Rect, dpi: f32) -> (Rect, f32) {
    let scale = (dpi * 1.44)
        .min(bounds.width() as f32 / 316.0)
        .min(bounds.height() as f32 / 140.0);
    let width = (292.0 * scale).round() as i32;
    let height = (116.0 * scale).round() as i32;
    let left = bounds.left + (bounds.width() - width) / 2;
    let top = bounds.top + (bounds.height() - height) / 2;
    (Rect::new(left, top, left + width, top + height), scale)
}

pub fn paint_splash(
    c: &Canvas,
    g: &Graphics,
    bounds: Rect,
    dpi: f32,
    progress: f32,
) {
    let (rect, scale) = splash_layout(bounds, dpi);
    let ease = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let entering = 1.0 - ease(progress / 0.26);
    let leaving = ease((progress - 0.82) / 0.18);
    let zoom = 1.0 - 0.065 * entering - 0.025 * leaving;
    let opacity = (1.0 - 0.35 * entering) * (1.0 - leaving);
    // 공유 브러시의 색상과 별도로 시작 안내에만 투명도를 적용한다.
    unsafe {
        c.brush.SetOpacity(opacity);
    }
    let scale = scale * zoom;
    c.transform(Matrix3x2 {
        M11: scale,
        M22: scale,
        M31: (rect.left - bounds.left) as f32
            + (rect.width() as f32 - 292.0 * scale) * 0.5,
        M32: (rect.top - bounds.top) as f32
            + (rect.height() as f32 - 116.0 * scale) * 0.5,
        ..Default::default()
    });
    for n in 1..=8 {
        let spread = n as f32 * 1.25;
        c.panel(
            area(
                -spread,
                2.0 - spread,
                292.0 + spread * 2.0,
                116.0 + spread * 2.0,
            ),
            16.0 + spread,
            0x050814,
            0.027,
        );
    }
    let panel = area(0.0, 0.0, 292.0, 116.0);
    c.panel(panel, 16.0, 0x191f2a, 1.0);
    c.border(panel, 16.0, 0x414c5e, 1.0);
    let logo_x = (292.0 - 28.0 - 12.0 - g.splash_title_width) / 2.0 + 14.0;
    let logo_y = 43.0;
    let mint = 0x65e8cc;
    for i in [-1.0, 1.0] {
        for j in [-1.0, 1.0] {
            let spread = 5.0 * entering;
            let corner =
                (logo_x + (12.25 + spread) * i, logo_y + (12.25 + spread) * j);
            c.line(
                (logo_x + (4.375 + spread) * i, corner.1),
                (logo_x + (14.0 + spread) * i, corner.1),
                mint,
                2.8,
            );
            c.line(
                (corner.0, logo_y + (4.375 + spread) * j),
                (corner.0, logo_y + (14.0 + spread) * j),
                mint,
                2.8,
            );
        }
    }
    c.line(
        (logo_x - 5.25, logo_y + 5.25),
        (logo_x + 5.25, logo_y - 5.25),
        mint,
        4.0,
    );
    c.text(
        "Picagil",
        area(logo_x + 26.0, 21.0, g.splash_title_width, 44.0),
        &g.splash_heading,
        0xf5f7fa,
    );
    c.text(
        tr!(
            "드래그해서 영역을 선택하세요",
            "Drag to select an area",
            "ドラッグして範囲を選択してください",
            "拖动以选择区域"
        ),
        area(16.0, 72.0, 260.0, 24.0),
        &g.label,
        0xd5deeb,
    );
    let length = 8.0 + 42.0 * ease((progress - 0.1) / 0.36);
    c.panel(
        area((292.0 - length) * 0.5, 103.0, length, 2.5),
        1.25,
        mint,
        1.0,
    );
    unsafe {
        c.brush.SetOpacity(1.0);
    }
    c.transform(Matrix3x2::identity());
}

fn crop(tiles: &[Tile], selection: Rect) -> Result<Image> {
    let width = selection.width() as u32;
    let height = selection.height() as u32;
    let len = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0)
        .ok_or_else(|| Error::from(E_INVALIDARG))? as usize;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(len)
        .map_err(|_| Error::from(E_OUTOFMEMORY))?;
    pixels.resize(len, 0);
    for tile in tiles {
        let Some(overlap) = tile.bounds.intersection(selection) else {
            continue;
        };
        let count = overlap.width() as usize * 4;
        for y in overlap.top..overlap.bottom {
            let src = ((y - tile.bounds.top) as usize
                * tile.bounds.width() as usize
                + (overlap.left - tile.bounds.left) as usize)
                * 4;
            let dst = ((y - selection.top) as usize * width as usize
                + (overlap.left - selection.left) as usize)
                * 4;
            pixels[dst..dst + count]
                .copy_from_slice(&tile.pixels[src..src + count]);
        }
    }
    // GDI의 마지막 바이트는 알파가 아니다. 모니터 사이의 빈 구간도 불투명하다.
    for a in pixels.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Ok(Image {
        width,
        height,
        pixels,
    })
}

pub struct PopupCanvas {
    graphics: Graphics,
    dc: ID2D1DCRenderTarget,
    canvas: Canvas,
}

impl PopupCanvas {
    pub fn new() -> Result<Self> {
        let graphics = Graphics::new()?;
        // 팝업 전용 서식은 옵션과 타이머를 같은 왼쪽 기준선에 맞춘다.
        unsafe {
            graphics
                .heading
                .SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: pixel_format(D2D1_ALPHA_MODE_IGNORE),
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let dc = unsafe { graphics.factory.CreateDCRenderTarget(&props)? };
        let canvas = Canvas::new(dc.cast()?)?;
        Ok(Self {
            graphics,
            dc,
            canvas,
        })
    }

    pub fn paint(
        &self,
        hdc: windows::Win32::Graphics::Gdi::HDC,
        rect: &windows::Win32::Foundation::RECT,
        scale: f32,
        paint: impl FnOnce(&Canvas, &Graphics),
    ) -> Result<()> {
        unsafe {
            self.dc.BindDC(hdc, rect)?;
        }
        self.canvas.draw(|c| {
            c.transform(Matrix3x2 {
                M11: scale,
                M22: scale,
                ..Default::default()
            });
            paint(c, &self.graphics);
            Ok(())
        })
    }
}

pub struct Canvas {
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
}

impl Canvas {
    fn new(target: ID2D1RenderTarget) -> Result<Self> {
        let brush =
            unsafe { target.CreateSolidColorBrush(&color(0, 1.0), None)? };
        Ok(Self { target, brush })
    }

    fn draw(&self, paint: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe { self.target.BeginDraw() };
        let result = paint(self);
        let end = unsafe { self.target.EndDraw(None, None) };
        result.and(end)
    }

    pub fn transform(&self, matrix: Matrix3x2) {
        unsafe { self.target.SetTransform(&matrix) };
    }

    fn ink(&self, rgb: u32, opacity: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(rgb, opacity)) };
        &self.brush
    }

    pub fn fill(&self, rect: BoxF, rgb: u32, opacity: f32) {
        if rect.left < rect.right && rect.top < rect.bottom {
            unsafe { self.target.FillRectangle(&rect, self.ink(rgb, opacity)) };
        }
    }

    pub fn panel(&self, rect: BoxF, radius: f32, rgb: u32, opacity: f32) {
        let r = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.target.FillRoundedRectangle(&r, self.ink(rgb, opacity)) };
    }

    pub fn border(&self, rect: BoxF, radius: f32, rgb: u32, width: f32) {
        let r = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.target.DrawRoundedRectangle(
                &r,
                self.ink(rgb, 1.0),
                width,
                None,
            )
        };
    }

    pub fn dot(&self, x: f32, y: f32, r: f32, rgb: u32) {
        let circle = D2D1_ELLIPSE {
            point: vec2(x, y),
            radiusX: r,
            radiusY: r,
        };
        unsafe { self.target.FillEllipse(&circle, self.ink(rgb, 1.0)) };
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), rgb: u32, width: f32) {
        unsafe {
            self.target.DrawLine(
                vec2(a.0, a.1),
                vec2(b.0, b.1),
                self.ink(rgb, 1.0),
                width,
                None,
            )
        };
    }

    pub fn text(
        &self,
        text: &str,
        bounds: BoxF,
        font: &IDWriteTextFormat,
        rgb: u32,
    ) {
        #[cfg(test)]
        overflow::check(text, bounds, font);
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.target.DrawText(
                &utf16,
                font,
                &bounds,
                self.ink(rgb, 1.0),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn annotation(&self, g: &Graphics, item: &Annotation) -> Result<()> {
        match item {
            Annotation::Shape(mark) => self.mark(g, mark),
            Annotation::Text(text) => self.lettering(g, text, None, 1.0),
        }
    }

    fn mark(&self, g: &Graphics, mark: &Mark) -> Result<()> {
        let [first, .., last] = &mark.points[..] else {
            return Ok(());
        };
        let a = vector(*first);
        let b = vector(*last);
        let width = mark.style.width;
        let brush = self.ink(mark.style.color, 1.0);
        let dx = b.X - a.X;
        let dy = b.Y - a.Y;
        unsafe {
            match mark.tool {
                Tool::Rectangle => {
                    let r =
                        area(a.X.min(b.X), a.Y.min(b.Y), dx.abs(), dy.abs());
                    self.target.DrawRectangle(&r, brush, width, None);
                }
                Tool::Ellipse => {
                    let ellipse = D2D1_ELLIPSE {
                        point: vec2((a.X + b.X) / 2.0, (a.Y + b.Y) / 2.0),
                        radiusX: dx.abs() / 2.0,
                        radiusY: dy.abs() / 2.0,
                    };
                    self.target.DrawEllipse(&ellipse, brush, width, None);
                }
                Tool::Arrow => {
                    let len = dx.hypot(dy);
                    if len < 0.01 {
                        return Ok(());
                    }
                    let size = (width * 3.5 + 6.0).min(len * 0.8);
                    let (x, y) = (dx / len * size, dy / len * size);
                    let base = vec2(b.X - x, b.Y - y);
                    let shaft_end = vec2(b.X - x * 0.8, b.Y - y * 0.8);
                    self.target.DrawLine(a, shaft_end, brush, width, None);
                    let head = g.factory.CreatePathGeometry()?;
                    let sink = head.Open()?;
                    sink.BeginFigure(b, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&[
                        vec2(base.X - 0.42 * y, base.Y + 0.42 * x),
                        vec2(base.X + 0.42 * y, base.Y - 0.42 * x),
                    ]);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    self.target.FillGeometry(&head, brush, None);
                }
                Tool::Line => self.target.DrawLine(a, b, brush, width, None),
                Tool::Pen => {
                    let path = g.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    sink.BeginFigure(a, D2D1_FIGURE_BEGIN_HOLLOW);
                    for &p in &mark.points[1..] {
                        sink.AddLine(vector(p));
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    self.target.DrawGeometry(&path, brush, width, &g.round);
                }
                Tool::Select | Tool::Text => {}
            }
        }
        Ok(())
    }
}

/// 창마다 별도의 렌더 타깃이 필요하다. 현재 보이는 모니터 원본만 처음 한 번 업로드한다.
pub struct Preview {
    canvas: Canvas,
    cache: Vec<Option<ID2D1Bitmap>>,
    bounds: Rect,
}

impl Preview {
    pub fn new(
        g: &Graphics,
        hwnd: HWND,
        bounds: Rect,
        software: bool,
    ) -> Result<Self> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if software {
                D2D1_RENDER_TARGET_TYPE_SOFTWARE
            } else {
                D2D1_RENDER_TARGET_TYPE_DEFAULT
            },
            pixelFormat: pixel_format(D2D1_ALPHA_MODE_IGNORE),
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: bounds.width() as u32,
                height: bounds.height() as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        let target =
            unsafe { g.factory.CreateHwndRenderTarget(&props, &window)? };
        Ok(Self {
            canvas: Canvas::new(target.cast()?)?,
            cache: Vec::new(),
            bounds,
        })
    }

    pub fn clear_capture(&mut self) {
        self.cache.clear();
    }

    pub fn paint(
        &mut self,
        g: &Graphics,
        tiles: &[Tile],
        editor: &Editor,
        text: Option<&Draft>,
        dpi: f32,
        paint_ui: impl FnOnce(&Canvas),
    ) -> Result<()> {
        let bounds = self.bounds;
        let z = editor.view.zoom() as f32;
        let offset = editor.view.offset();
        let tx = (offset.x - bounds.left as f64) as f32;
        let ty = (offset.y - bounds.top as f64) as f32;
        self.cache.resize_with(tiles.len(), || None);
        self.canvas.draw(|c| {
            c.transform(Matrix3x2::identity());
            unsafe { c.target.Clear(Some(&color(0x11151d, 1.0))) };
            c.transform(Matrix3x2 {
                M11: z,
                M22: z,
                M31: tx,
                M32: ty,
                ..Default::default()
            });
            for (tile, slot) in tiles.iter().zip(&mut self.cache) {
                let r = tile.bounds;
                if r.right as f32 * z + tx <= 0.0
                    || r.bottom as f32 * z + ty <= 0.0
                    || r.left as f32 * z + tx >= bounds.width() as f32
                    || r.top as f32 * z + ty >= bounds.height() as f32
                {
                    continue;
                }
                let bitmap = match slot {
                    Some(b) => b,
                    None => {
                        let size = D2D_SIZE_U {
                            width: r.width() as u32,
                            height: r.height() as u32,
                        };
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: pixel_format(D2D1_ALPHA_MODE_IGNORE),
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        let len =
                            size.width as usize * size.height as usize * 4;
                        if tile.pixels.len() != len {
                            return Err(Error::from(E_INVALIDARG));
                        }
                        slot.insert(unsafe {
                            c.target.CreateBitmap(
                                size,
                                Some(tile.pixels.as_ptr().cast()),
                                size.width * 4,
                                &props,
                            )?
                        })
                    }
                };
                let dst = area(
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                );
                let filter = if z < 1.0 {
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
                } else {
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                };
                unsafe {
                    c.target.DrawBitmap(&*bitmap, Some(&dst), 1.0, filter, None)
                };
            }
            for (index, mark) in editor.marks.iter().enumerate() {
                if let Some(active) = text.filter(|t| t.index == Some(index)) {
                    c.lettering(g, &active.value, Some(active), dpi / z)?;
                } else {
                    c.annotation(g, mark)?;
                }
            }
            if let Some(active) = text.filter(|t| t.index.is_none()) {
                c.lettering(g, &active.value, Some(active), dpi / z)?;
            }
            if let Some(mark) = editor.draft() {
                c.mark(g, mark)?;
            }
            c.transform(Matrix3x2::identity());
            if let Some(active) = text {
                c.text_frame(editor, active, bounds, dpi);
            }
            if let Some(selection) = editor.active_selection() {
                selection_ui(c, g, editor, bounds, selection, dpi);
            }
            paint_ui(c);
            Ok(())
        })
    }
}

/// 선택을 마치면 아래쪽은 복사 버튼(높이 34, 간격 6)에 양보한다.
fn size_badge_top(
    y: f32,
    bottom: f32,
    height: f32,
    dpi: f32,
    dragging: bool,
) -> f32 {
    let end = bottom.min(height);
    if y >= 34.0 * dpi {
        let above = y - 32.0 * dpi;
        if !dragging && end + 40.0 * dpi > height {
            // 버튼이 화면 끝에 막혀 선택 안쪽으로 올라오면 그 위로 비킨다.
            above.min(end - 72.0 * dpi).max(0.0)
        } else {
            above
        }
    } else if dragging {
        if bottom + 32.0 * dpi < height {
            bottom + 6.0 * dpi
        } else {
            (bottom - 32.0 * dpi).clamp(0.0, (height - 26.0 * dpi).max(0.0))
        }
    } else if end + 72.0 * dpi <= height {
        end + 46.0 * dpi
    } else {
        y + 6.0 * dpi
    }
}

fn selection_ui(
    c: &Canvas,
    g: &Graphics,
    editor: &Editor,
    bounds: Rect,
    selection: Rect,
    dpi: f32,
) {
    let top_left = editor
        .view
        .to_screen(Point::new(selection.left as f64, selection.top as f64));
    let bottom_right = editor
        .view
        .to_screen(Point::new(selection.right as f64, selection.bottom as f64));
    let width = bounds.width() as f32;
    let height = bounds.height() as f32;
    let x = top_left.x as f32 - bounds.left as f32;
    let y = top_left.y as f32 - bounds.top as f32;
    let right = bottom_right.x as f32 - bounds.left as f32;
    let bottom = bottom_right.y as f32 - bounds.top as f32;
    for r in [
        area(0.0, 0.0, width, y),
        area(0.0, bottom, width, height - bottom),
        area(0.0, y, x, bottom - y),
        area(right, y, width - right, bottom - y),
    ] {
        c.fill(r, 0x070e1a, 0.54);
    }
    let frame = area(x, y, right - x, bottom - y);
    c.border(frame, 0.0, 0x102637, 3.0);
    c.border(frame, 0.0, 0x61f0da, 1.5);
    // 1개의 모니터에만 크기를 띄우며 가급적 선택한 이미지 바깥에 놓는다.
    if bounds.contains(top_left) {
        let bx = x.min((width - 126.0 * dpi).max(0.0));
        let by = size_badge_top(y, bottom, height, dpi, editor.dragging());
        c.transform(Matrix3x2 {
            M11: dpi,
            M22: dpi,
            M31: bx,
            M32: by,
            ..Default::default()
        });
        let badge = area(0.0, 0.0, 124.0, 26.0);
        c.panel(badge, 6.0, 0x101821, 0.98);
        c.text(
            &format!("{} × {} px", selection.width(), selection.height()),
            badge,
            &g.label,
            0xffffff,
        );
        c.transform(Matrix3x2::identity());
    }
}
