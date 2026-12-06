use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect};
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::text::TextDirection;
use rust_i18n::t;

use crate::fonts::Fonts;
use crate::layout::{Op, PAGE_H, PAGE_W, Rgb, lay_out};
use crate::model::Statement;

fn paint(color: Rgb) -> krilla::paint::Paint {
    rgb::Color::new(color[0], color[1], color[2]).into()
}

fn fill(color: Rgb, opacity: f32) -> Fill {
    Fill {
        paint: paint(color),
        opacity: NormalizedF32::new(opacity).unwrap_or(NormalizedF32::ONE),
        rule: Default::default(),
    }
}

fn stroke(color: Rgb, width: f32) -> Stroke {
    Stroke {
        paint: paint(color),
        width,
        ..Stroke::default()
    }
}

/// 排完版一共几页。
pub fn page_count(statement: &Statement, fonts: &Fonts) -> usize {
    lay_out(statement, fonts).len()
}

/// 把结单画成 PDF。
pub fn pdf(statement: &Statement, fonts: &Fonts) -> Result<Vec<u8>, String> {
    let pages = lay_out(statement, fonts);
    let total = pages.len();
    let mut document = Document::new();
    document.set_metadata(
        Metadata::new()
            .title(statement.title.clone())
            .creator(statement.brand.clone())
            .authors(vec![statement.brand.clone()]),
    );
    let muted: Rgb = [0x8a, 0x94, 0xa3];
    for (index, ops) in pages.iter().enumerate() {
        let settings = PageSettings::from_wh(PAGE_W, PAGE_H)
            .ok_or_else(|| t!("statement.bad_page_size").into_owned())?;
        let mut page = document.start_page_with(settings);
        let mut surface = page.surface();
        let text = |surface: &mut krilla::surface::Surface,
                    x,
                    y,
                    size,
                    content: &str,
                    color,
                    bold: bool| {
            surface.set_stroke(None);
            surface.set_fill(Some(fill(color, 1.0)));
            let offsets: &[f32] = if bold { &[0.0, 0.35] } else { &[0.0] };
            for dx in offsets {
                surface.draw_text(
                    Point::from_xy(x + dx, y),
                    fonts.font.clone(),
                    size,
                    content,
                    false,
                    TextDirection::Auto,
                );
            }
        };
        // 页眉、页脚。
        text(
            &mut surface,
            44.0,
            36.0,
            8.5,
            &statement.brand,
            muted,
            false,
        );
        let right = statement.subtitle.as_str();
        text(
            &mut surface,
            PAGE_W - 44.0 - fonts.width(right, 8.5),
            36.0,
            8.5,
            right,
            muted,
            false,
        );
        text(
            &mut surface,
            44.0,
            PAGE_H - 30.0,
            8.0,
            &statement.footer,
            muted,
            false,
        );
        let number = t!("statement.page", page = index + 1, total = total).into_owned();
        text(
            &mut surface,
            PAGE_W - 44.0 - fonts.width(&number, 8.0),
            PAGE_H - 30.0,
            8.0,
            &number,
            muted,
            false,
        );
        for op in ops {
            match op {
                Op::Text {
                    x,
                    y,
                    size,
                    text: content,
                    color,
                    bold,
                } => text(&mut surface, *x, *y, *size, content, *color, *bold),
                Op::Rect {
                    x,
                    y,
                    w,
                    h,
                    color,
                    opacity,
                } => {
                    if let Some(rect) = Rect::from_xywh(*x, *y, *w, *h) {
                        let mut builder = PathBuilder::new();
                        builder.push_rect(rect);
                        if let Some(path) = builder.finish() {
                            surface.set_stroke(None);
                            surface.set_fill(Some(fill(*color, *opacity)));
                            surface.draw_path(&path);
                        }
                    }
                }
                Op::Line {
                    from,
                    to,
                    color,
                    width,
                } => {
                    let mut builder = PathBuilder::new();
                    builder.move_to(from.0, from.1);
                    builder.line_to(to.0, to.1);
                    if let Some(path) = builder.finish() {
                        surface.set_fill(None);
                        surface.set_stroke(Some(stroke(*color, *width)));
                        surface.draw_path(&path);
                    }
                }
                Op::Poly {
                    points,
                    color,
                    width,
                    fill_to,
                } => {
                    if let (Some(base), Some(first), Some(last)) =
                        (fill_to, points.first(), points.last())
                    {
                        let mut builder = PathBuilder::new();
                        builder.move_to(first.0, *base);
                        for (x, y) in points {
                            builder.line_to(*x, *y);
                        }
                        builder.line_to(last.0, *base);
                        builder.close();
                        if let Some(path) = builder.finish() {
                            surface.set_stroke(None);
                            surface.set_fill(Some(fill(*color, 0.1)));
                            surface.draw_path(&path);
                        }
                    }
                    let mut builder = PathBuilder::new();
                    for (i, (x, y)) in points.iter().enumerate() {
                        if i == 0 {
                            builder.move_to(*x, *y);
                        } else {
                            builder.line_to(*x, *y);
                        }
                    }
                    if let Some(path) = builder.finish() {
                        surface.set_fill(None);
                        surface.set_stroke(Some(stroke(*color, *width)));
                        surface.draw_path(&path);
                    }
                }
            }
        }
        surface.finish();
        page.finish();
    }
    document
        .finish()
        .map_err(|error| t!("statement.pdf_failed", error = format!("{error:?}")).into_owned())
}
