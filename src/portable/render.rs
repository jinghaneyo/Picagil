use std::borrow::Cow;

use eframe::egui::{self, Color32, Pos2, Shape, Stroke, epaint};
use picagil::model::{Annotation, Mark, Point, Rect, TextAlign, TextBox, Tile, Tool};

const TEXT_PAD: f32 = 6.0;

fn color(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(super) fn texture(ctx: &egui::Context, tile: &Tile) -> egui::TextureHandle {
    let image =
        tile_image(tile).unwrap_or_else(|_| egui::ColorImage::new([1, 1], vec![Color32::BLACK]));
    ctx.load_texture("capture", image, egui::TextureOptions::NEAREST)
}

fn dimensions(rect: Rect) -> Result<(usize, usize, usize), String> {
    let width = i64::from(rect.right) - i64::from(rect.left);
    let height = i64::from(rect.bottom) - i64::from(rect.top);
    if width <= 0 || height <= 0 {
        return Err("이미지 영역의 너비와 높이는 양수여야 합니다.".into());
    }
    let width = usize::try_from(width).map_err(|_| "이미지 너비가 너무 큽니다.")?;
    let height = usize::try_from(height).map_err(|_| "이미지 높이가 너무 큽니다.")?;
    let length = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n <= isize::MAX as usize)
        .ok_or("이미지 크기가 너무 큽니다.")?;
    Ok((width, height, length))
}

fn tile_image(tile: &Tile) -> Result<egui::ColorImage, String> {
    let (width, height, length) = dimensions(tile.bounds)?;
    if tile.pixels.len() != length {
        return Err("화면 이미지의 픽셀 길이가 영역과 일치하지 않습니다.".into());
    }
    let pixels = tile
        .pixels
        .chunks_exact(4)
        .map(|p| Color32::from_rgb(p[2], p[1], p[0]))
        .collect();
    Ok(egui::ColorImage::new([width, height], pixels))
}

pub(super) fn paint_mark(
    painter: &egui::Painter,
    mark: &Mark,
    map: impl Fn(Point) -> Pos2,
    scale: f32,
) {
    painter.extend(mark_shapes(mark, map, scale));
}

fn mark_shapes(mark: &Mark, map: impl Fn(Point) -> Pos2, scale: f32) -> Vec<Shape> {
    let Some(first) = mark.points.first() else {
        return vec![];
    };
    let Some(last) = mark.points.last() else {
        return vec![];
    };
    let a = map(*first);
    let b = map(*last);
    let stroke = Stroke::new(mark.style.width * scale, color(mark.style.color));
    if !stroke.width.is_finite() || stroke.width <= 0.0 {
        return vec![];
    }
    match mark.tool {
        Tool::Rectangle => vec![Shape::rect_stroke(
            egui::Rect::from_two_pos(a, b),
            0.0,
            stroke,
            egui::StrokeKind::Middle,
        )],
        Tool::Ellipse => {
            let rect = egui::Rect::from_two_pos(a, b);
            vec![epaint::EllipseShape::stroke(rect.center(), rect.size() * 0.5, stroke).into()]
        }
        Tool::Arrow => {
            let delta = b - a;
            let length = delta.length();
            if length < 0.01 * scale {
                return vec![];
            }
            let head = delta / length * (stroke.width * 3.5 + 6.0 * scale).min(length * 0.8);
            let base = b - head;
            let side = egui::vec2(-head.y, head.x) * 0.42;
            vec![
                Shape::line_segment([a, b - head * 0.8], stroke),
                Shape::convex_polygon(
                    vec![b, base + side, base - side],
                    stroke.color,
                    Stroke::NONE,
                ),
            ]
        }
        Tool::Line => vec![Shape::line_segment([a, b], stroke)],
        Tool::Pen if mark.points.len() == 1 => {
            vec![Shape::circle_filled(a, stroke.width * 0.5, stroke.color)]
        }
        Tool::Pen => vec![Shape::line(
            mark.points.iter().copied().map(map).collect(),
            stroke,
        )],
        Tool::Select | Tool::Text => vec![],
    }
}

pub(super) fn paint_text(
    painter: &egui::Painter,
    text: &TextBox,
    map: impl Fn(Point) -> Pos2,
    scale: f32,
) {
    let (clip, shapes) = text_shapes(painter.ctx(), text, map, scale);
    painter
        .with_clip_rect(painter.clip_rect().intersect(clip))
        .extend(shapes);
}

fn text_shapes(
    ctx: &egui::Context,
    text: &TextBox,
    map: impl Fn(Point) -> Pos2,
    scale: f32,
) -> (egui::Rect, Vec<Shape>) {
    let bounds = text.bounds;
    let clip = egui::Rect::from_two_pos(
        map(Point::new(bounds.left as f64, bounds.top as f64)),
        map(Point::new(bounds.right as f64, bounds.bottom as f64)),
    );
    if text.text.is_empty() || !scale.is_finite() || scale <= 0.0 || !clip.is_positive() {
        return (clip, vec![]);
    }
    let ink = color(text.style.color);
    let requested = egui::FontFamily::Name(text.style.font.clone().into());
    let family = ctx.fonts(|f| {
        if f.definitions().families.contains_key(&requested) {
            requested
        } else {
            egui::FontFamily::Proportional
        }
    });
    let format = egui::TextFormat {
        font_id: egui::FontId::new(text.style.size.max(1) as f32 * scale, family),
        color: ink,
        italics: text.style.italic,
        underline: if text.style.underline {
            Stroke::new(scale, ink)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.text.replace("\r\n", "\n").replace('\r', "\n"),
        0.0,
        format,
    );
    job.wrap.max_width = (clip.width() - 2.0 * TEXT_PAD * scale).max(scale);
    job.halign = match text.style.align {
        TextAlign::Left => egui::Align::Min,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::Max,
    };
    let origin = egui::pos2(
        match text.style.align {
            TextAlign::Left => clip.left() + TEXT_PAD * scale,
            TextAlign::Center => clip.center().x,
            TextAlign::Right => clip.right() - TEXT_PAD * scale,
        },
        clip.top() + TEXT_PAD * scale,
    );
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    let mut shapes = vec![Shape::galley(origin, galley.clone(), ink)];
    // 등록된 기본 글꼴에도 굵은 서식을 적용하며 미리보기와 복사가 같은 윤곽을 쓴다.
    if text.style.bold {
        shapes.push(Shape::galley(
            origin + egui::vec2(0.5 * scale, 0.0),
            galley,
            ink,
        ));
    }
    (clip, shapes)
}

/// 원본의 물리 픽셀 크기로 잘라낸 뒤 미리보기와 같은 egui 도형·글리프를 합성한다.
pub(super) fn compose(
    ctx: &egui::Context,
    tiles: &[Tile],
    marks: &[Annotation],
    region: Rect,
) -> Result<arboard::ImageData<'static>, String> {
    let (width, height, length) = dimensions(region)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(length)
        .map_err(|_| "복사 이미지의 메모리를 할당할 수 없습니다.")?;
    pixels.resize(length, 0);
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    for tile in tiles {
        let Some(overlap) = tile.bounds.intersection(region) else {
            continue;
        };
        let (source_width, _, source_length) = dimensions(tile.bounds)?;
        if tile.pixels.len() != source_length {
            return Err("화면 이미지의 픽셀 길이가 영역과 일치하지 않습니다.".into());
        }
        for y in overlap.top..overlap.bottom {
            for x in overlap.left..overlap.right {
                let source = ((i64::from(y) - i64::from(tile.bounds.top)) as usize * source_width
                    + (i64::from(x) - i64::from(tile.bounds.left)) as usize)
                    * 4;
                let target = ((i64::from(y) - i64::from(region.top)) as usize * width
                    + (i64::from(x) - i64::from(region.left)) as usize)
                    * 4;
                pixels[target..target + 3].copy_from_slice(&[
                    tile.pixels[source + 2],
                    tile.pixels[source + 1],
                    tile.pixels[source],
                ]);
            }
        }
    }
    if !marks.is_empty() {
        let clip = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let map = |p: Point| {
            egui::pos2(
                (p.x - region.left as f64) as f32,
                (p.y - region.top as f64) as f32,
            )
        };
        let mut shapes = vec![];
        for mark in marks {
            let (mark_clip, items) = match mark {
                Annotation::Shape(mark) => (clip, mark_shapes(mark, map, 1.0)),
                Annotation::Text(text) => text_shapes(ctx, text, map, 1.0),
            };
            shapes.extend(items.into_iter().map(|shape| epaint::ClippedShape {
                clip_rect: clip.intersect(mark_clip),
                shape,
            }));
        }
        let primitives = ctx.tessellate(shapes, 1.0);
        let atlas = ctx.fonts(|f| f.image());
        for primitive in primitives {
            if let epaint::Primitive::Mesh(mesh) = primitive.primitive {
                raster_mesh(
                    &mut pixels,
                    width,
                    height,
                    &mesh,
                    primitive.clip_rect,
                    &atlas,
                );
            }
        }
    }
    Ok(arboard::ImageData {
        width,
        height,
        bytes: Cow::Owned(pixels),
    })
}

fn edge(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

fn top_left(a: Pos2, b: Pos2) -> bool {
    b.y < a.y || (b.y == a.y && b.x > a.x)
}

fn sample(atlas: &egui::ColorImage, uv: Pos2) -> [f32; 4] {
    let x = (uv.x * atlas.size[0] as f32 - 0.5).clamp(0.0, (atlas.size[0] - 1) as f32);
    let y = (uv.y * atlas.size[1] as f32 - 0.5).clamp(0.0, (atlas.size[1] - 1) as f32);
    let (left, top) = (x.floor() as usize, y.floor() as usize);
    let right = (left + 1).min(atlas.size[0] - 1);
    let bottom = (top + 1).min(atlas.size[1] - 1);
    let (tx, ty) = (x.fract(), y.fract());
    let mut result = [0.0; 4];
    for (x, y, weight) in [
        (left, top, (1.0 - tx) * (1.0 - ty)),
        (right, top, tx * (1.0 - ty)),
        (left, bottom, (1.0 - tx) * ty),
        (right, bottom, tx * ty),
    ] {
        for (result, value) in result
            .iter_mut()
            .zip(atlas.pixels[y * atlas.size[0] + x].to_array())
        {
            *result += value as f32 / 255.0 * weight;
        }
    }
    result
}

fn raster_mesh(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    mesh: &epaint::Mesh,
    clip: egui::Rect,
    atlas: &egui::ColorImage,
) {
    for triangle in mesh.indices.chunks_exact(3) {
        let [a, mut b, mut c] = [
            mesh.vertices[triangle[0] as usize],
            mesh.vertices[triangle[1] as usize],
            mesh.vertices[triangle[2] as usize],
        ];
        let mut area = edge(a.pos, b.pos, c.pos);
        if !area.is_finite() || area == 0.0 {
            continue;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            area = -area;
        }
        let bounds = egui::Rect::from_min_max(
            egui::pos2(
                a.pos.x.min(b.pos.x).min(c.pos.x),
                a.pos.y.min(b.pos.y).min(c.pos.y),
            ),
            egui::pos2(
                a.pos.x.max(b.pos.x).max(c.pos.x),
                a.pos.y.max(b.pos.y).max(c.pos.y),
            ),
        )
        .intersect(clip)
        .intersect(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(width as f32, height as f32),
        ));
        if !bounds.is_positive() {
            continue;
        }
        for y in bounds.top().floor() as usize..(bounds.bottom().ceil() as usize).min(height) {
            for x in bounds.left().floor() as usize..(bounds.right().ceil() as usize).min(width) {
                let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                if !clip.contains(p) {
                    continue;
                }
                let weights = [
                    edge(b.pos, c.pos, p),
                    edge(c.pos, a.pos, p),
                    edge(a.pos, b.pos, p),
                ];
                let included = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
                if weights
                    .iter()
                    .zip(included)
                    .any(|(&w, (a, b))| w < 0.0 || (w == 0.0 && !top_left(a, b)))
                {
                    continue;
                }
                let weights = weights.map(|w| w / area);
                let mut uv = Pos2::ZERO;
                let mut rgba = [0.0; 4];
                for (vertex, weight) in [a, b, c].iter().zip(weights) {
                    uv.x += vertex.uv.x * weight;
                    uv.y += vertex.uv.y * weight;
                    for (out, value) in rgba.iter_mut().zip(vertex.color.to_array()) {
                        *out += value as f32 * weight;
                    }
                }
                let texel = sample(atlas, uv);
                let alpha = rgba[3] / 255.0 * texel[3];
                let target = (y * width + x) * 4;
                for channel in 0..3 {
                    pixels[target + channel] = (rgba[channel] * texel[channel]
                        + pixels[target + channel] as f32 * (1.0 - alpha))
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picagil::model::{Style, TextStyle};

    fn render(tiles: &[Tile], marks: &[Annotation], region: Rect) -> arboard::ImageData<'static> {
        let ctx = egui::Context::default();
        let mut image = None;
        let _ = ctx.run(Default::default(), |ctx| {
            image = Some(compose(ctx, tiles, marks, region).unwrap());
        });
        image.unwrap()
    }

    fn pixel<'a>(image: &'a arboard::ImageData<'_>, x: usize, y: usize) -> &'a [u8] {
        &image.bytes[(y * image.width + x) * 4..(y * image.width + x + 1) * 4]
    }

    #[test]
    fn crop_converts_bgrx_and_preserves_negative_origin_and_monitor_gaps() {
        let tiles = [
            Tile {
                bounds: Rect::new(-3, -1, -1, 0),
                pixels: vec![1, 2, 3, 0, 4, 5, 6, 7],
            },
            Tile {
                bounds: Rect::new(0, -1, 1, 0),
                pixels: vec![7, 8, 9, 0],
            },
        ];
        let image = render(&tiles, &[], Rect::new(-2, -1, 1, 1));
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!(pixel(&image, 0, 0), [6, 5, 4, 255]);
        assert_eq!(pixel(&image, 1, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(&image, 2, 0), [9, 8, 7, 255]);
        assert_eq!(pixel(&image, 2, 1), [0, 0, 0, 255]);
    }

    #[test]
    fn invalid_regions_and_tile_lengths_return_errors() {
        let ctx = egui::Context::default();
        assert!(compose(&ctx, &[], &[], Rect::new(0, 0, -1, 1)).is_err());
        assert!(
            compose(
                &ctx,
                &[],
                &[],
                Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX)
            )
            .is_err()
        );
        let tile = Tile {
            bounds: Rect::new(0, 0, 1, 1),
            pixels: vec![],
        };
        assert!(compose(&ctx, &[tile], &[], Rect::new(0, 0, 1, 1)).is_err());
    }

    #[test]
    fn every_shape_is_rasterized_at_original_coordinates() {
        for tool in [
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Arrow,
            Tool::Line,
            Tool::Pen,
        ] {
            let mark = Annotation::Shape(Mark {
                tool,
                style: Style {
                    color: 0xff0000,
                    width: 3.0,
                },
                points: vec![Point::new(-8.0, -8.0), Point::new(8.0, 8.0)],
            });
            let image = render(&[], &[mark], Rect::new(-12, -12, 12, 12));
            assert!(
                image
                    .bytes
                    .chunks_exact(4)
                    .any(|p| p[0] > 200 && p[1] == 0 && p[2] == 0),
                "{tool:?}"
            );
            assert_eq!(pixel(&image, 0, 0), [0, 0, 0, 255]);
        }
    }

    #[test]
    fn text_wrap_alignment_and_clipping_survive_image_copy() {
        let mut starts = vec![];
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            let text = TextBox {
                bounds: Rect::new(10, 10, 110, 40),
                text: "Hi\r\nwrapped words outside box".into(),
                style: TextStyle {
                    font: "fallback".into(),
                    size: 18,
                    color: 0x00ff00,
                    bold: true,
                    italic: true,
                    underline: true,
                    align,
                },
            };
            let image = render(&[], &[Annotation::Text(text)], Rect::new(0, 0, 120, 60));
            let first = (10..110)
                .find(|&x| (10..35).any(|y| pixel(&image, x, y)[1] > 20))
                .unwrap();
            starts.push(first);
            for y in 0..60 {
                for x in 0..120 {
                    if !(10..110).contains(&x) || !(10..40).contains(&y) {
                        assert_eq!(pixel(&image, x, y), [0, 0, 0, 255]);
                    }
                }
            }
        }
        assert!(starts[0] < starts[1] && starts[1] < starts[2], "{starts:?}");
    }

    #[test]
    fn shared_triangle_edge_blends_once() {
        let mut mesh = epaint::Mesh::default();
        mesh.add_colored_rect(
            egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(2.0, 2.0)),
            Color32::from_rgba_premultiplied(128, 0, 0, 128),
        );
        let atlas = egui::ColorImage::new([1, 1], vec![Color32::WHITE]);
        let mut pixels = vec![0, 0, 0, 255].repeat(4);
        raster_mesh(&mut pixels, 2, 2, &mesh, egui::Rect::EVERYTHING, &atlas);
        assert!(pixels.chunks_exact(4).all(|p| p == [128, 0, 0, 255]));
    }
}
