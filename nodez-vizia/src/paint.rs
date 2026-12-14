//! A frame's drawing, recorded in the editor's own coordinates and replayed
//! onto vizia's Skia canvas.
//!
//! The editor works out a frame in points from its own top-left corner, as
//! every nodez front end does; vizia draws in physical pixels from the
//! window's. Recording first keeps the editor free of Skia, and lets the
//! replay move and scale the lot in one step.

use std::cell::RefCell;

use nodez::ecolor::Color32;
use nodez::emath::{Pos2, Rect, Vec2};
use vizia::vg;
use vizia::vg::textlayout::{
    FontCollection, ParagraphBuilder, ParagraphStyle, TextAlign, TextStyle, TypefaceFontProvider,
};

/// Each corner's radius of a rounded rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Corners {
    top_left: f32,
    top_right: f32,
    bottom_right: f32,
    bottom_left: f32,
}

impl Corners {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    pub fn top_left(mut self, radius: f32) -> Self {
        self.top_left = radius;
        self
    }

    pub fn top_right(mut self, radius: f32) -> Self {
        self.top_right = radius;
        self
    }

    pub fn bottom_left(mut self, radius: f32) -> Self {
        self.bottom_left = radius;
        self
    }
}

/// egui's colors are premultiplied; Skia's are straight.
pub(crate) fn color(c: Color32) -> vg::Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    vg::Color::from_argb(a, r, g, b)
}

/// How a text sits in the rect it is given.
#[derive(Clone, Copy)]
pub(crate) enum Anchor {
    Left,
    Center,
    Right,
}

enum Command {
    Rect {
        rect: Rect,
        fill: Color32,
        border: Option<(f32, Color32)>,
        radius: Corners,
    },
    Mesh {
        positions: Vec<vg::Point>,
        colors: Vec<vg::Color>,
        indices: Vec<u16>,
    },
    Polygon {
        points: Vec<Pos2>,
        fill: Color32,
    },
    Circle {
        center: Pos2,
        radius: f32,
        fill: Color32,
        outline: Option<(f32, Color32)>,
    },
    Text {
        rect: Rect,
        text: String,
        size: f32,
        fill: Color32,
        anchor: Anchor,
    },
}

/// One frame's drawing, in the order it is to be laid down.
#[derive(Default)]
pub(crate) struct PaintList {
    commands: Vec<Command>,
}

impl PaintList {
    pub fn rect(&mut self, rect: Rect, fill: Color32, radius: f32) {
        self.rect_with(rect, fill, None, Corners::all(radius));
    }

    pub fn rect_with(
        &mut self,
        rect: Rect,
        fill: Color32,
        border: Option<(f32, Color32)>,
        radius: Corners,
    ) {
        self.commands.push(Command::Rect {
            rect,
            fill,
            border,
            radius,
        });
    }

    /// An unfilled rectangle.
    pub fn outline(&mut self, rect: Rect, width: f32, stroke: Color32, radius: f32) {
        self.rect_with(
            rect,
            Color32::TRANSPARENT,
            Some((width, stroke)),
            Corners::all(radius),
        );
    }

    pub fn mesh(&mut self, mesh: nodez::ui::WireMesh) {
        // Skia indexes a mesh in 16 bits; a wire is far smaller than that,
        // but a long routed one is split rather than lost.
        let positions: Vec<vg::Point> = mesh
            .vertices
            .iter()
            .map(|(p, _)| vg::Point::new(p.x, p.y))
            .collect();
        let colors: Vec<vg::Color> = mesh.vertices.iter().map(|(_, c)| color(*c)).collect();
        if positions.len() <= usize::from(u16::MAX) {
            let indices = mesh.indices.iter().map(|&i| i as u16).collect();
            self.commands.push(Command::Mesh {
                positions,
                colors,
                indices,
            });
            return;
        }
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let pick = |i: u32| positions[i as usize];
            let tint = |i: u32| colors[i as usize];
            self.commands.push(Command::Mesh {
                positions: triangle.iter().map(|&i| pick(i)).collect(),
                colors: triangle.iter().map(|&i| tint(i)).collect(),
                indices: vec![0, 1, 2],
            });
        }
    }

    pub fn polygon(&mut self, points: Vec<Pos2>, fill: Color32) {
        self.commands.push(Command::Polygon { points, fill });
    }

    pub fn circle(
        &mut self,
        center: Pos2,
        radius: f32,
        fill: Color32,
        outline: Option<(f32, Color32)>,
    ) {
        self.commands.push(Command::Circle {
            center,
            radius,
            fill,
            outline,
        });
    }

    /// Text set at `size` in `rect`, vertically centered, cut short with an
    /// ellipsis if it does not fit.
    pub fn text(&mut self, rect: Rect, text: &str, size: f32, fill: Color32, anchor: Anchor) {
        if rect.width() <= 1.0 || size < 3.0 || text.is_empty() {
            return;
        }
        self.commands.push(Command::Text {
            rect,
            text: text.to_owned(),
            size,
            fill,
            anchor,
        });
    }

    /// Lay the frame down with the editor's top-left corner at `origin`,
    /// `scale` physical pixels to the point.
    pub fn replay(&self, canvas: &vg::Canvas, origin: Vec2, scale: f32) {
        canvas.save();
        canvas.translate((origin.x, origin.y));
        canvas.scale((scale, scale));
        let fill = |c: Color32| {
            let mut paint = vg::Paint::default();
            paint.set_anti_alias(true);
            paint.set_color(color(c));
            paint
        };
        let stroke = |width: f32, c: Color32| {
            let mut paint = fill(c);
            paint.set_style(vg::PaintStyle::Stroke);
            paint.set_stroke_width(width);
            paint
        };
        let skia_rect = |r: Rect| vg::Rect::from_ltrb(r.min.x, r.min.y, r.max.x, r.max.y);
        for command in &self.commands {
            match command {
                Command::Rect {
                    rect,
                    fill: c,
                    border,
                    radius,
                } => {
                    let shape = |r: Rect, inset: f32| {
                        let corner = |v: f32| {
                            let v = (v - inset).max(0.0);
                            vg::Vector::new(v, v)
                        };
                        vg::RRect::new_rect_radii(
                            skia_rect(r),
                            &[
                                corner(radius.top_left),
                                corner(radius.top_right),
                                corner(radius.bottom_right),
                                corner(radius.bottom_left),
                            ],
                        )
                    };
                    if *c != Color32::TRANSPARENT {
                        canvas.draw_rrect(shape(*rect, 0.0), &fill(*c));
                    }
                    // The border lies inside the rect, as blit's does.
                    if let Some((width, s)) = border {
                        let half = width / 2.0;
                        canvas.draw_rrect(shape(rect.shrink(half), half), &stroke(*width, *s));
                    }
                }
                Command::Mesh {
                    positions,
                    colors,
                    indices,
                } => {
                    // Skia wants texture coordinates, which a paint without
                    // a shader never reads.
                    let vertices = vg::Vertices::new_copy(
                        vg::vertices::VertexMode::Triangles,
                        positions,
                        positions,
                        colors,
                        Some(indices),
                    );
                    let mut paint = vg::Paint::default();
                    paint.set_anti_alias(true);
                    canvas.draw_vertices(&vertices, vg::BlendMode::Dst, &paint);
                }
                Command::Polygon { points, fill: c } => {
                    let mut path = vg::PathBuilder::new();
                    for (i, p) in points.iter().enumerate() {
                        if i == 0 {
                            path.move_to((p.x, p.y));
                        } else {
                            path.line_to((p.x, p.y));
                        }
                    }
                    path.close();
                    canvas.draw_path(&path.detach(), &fill(*c));
                }
                Command::Circle {
                    center,
                    radius,
                    fill: c,
                    outline,
                } => {
                    canvas.draw_circle((center.x, center.y), *radius, &fill(*c));
                    if let Some((width, s)) = outline {
                        canvas.draw_circle((center.x, center.y), *radius, &stroke(*width, *s));
                    }
                }
                Command::Text {
                    rect,
                    text,
                    size,
                    fill: c,
                    anchor,
                } => draw_text(canvas, *rect, text, *size, *c, *anchor),
            }
        }
        canvas.restore();
    }
}

thread_local! {
    /// The fonts the canvas sets its text in.
    static FONTS: RefCell<Option<FontCollection>> = const { RefCell::new(None) };
}

/// The families text on the canvas is set in, first choice first.
const FAMILIES: [&str; 3] = ["nodez-sans", "nodez-mono", "nodez-emoji"];

/// egui's fonts, so a graph reads as it does in the egui editor, with the
/// system's fonts behind them for anything they lack.
fn fonts() -> FontCollection {
    FONTS.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| {
                let manager = vg::FontMgr::default();
                let mut provider = TypefaceFontProvider::new();
                for (data, alias) in [
                    (epaint_default_fonts::UBUNTU_LIGHT, FAMILIES[0]),
                    (epaint_default_fonts::HACK_REGULAR, FAMILIES[1]),
                    (epaint_default_fonts::NOTO_EMOJI_REGULAR, FAMILIES[2]),
                ] {
                    if let Some(face) = manager.new_from_data(vg::Data::new_copy(data), None) {
                        provider.register_typeface(face, Some(alias));
                    }
                }
                let mut collection = FontCollection::new();
                collection.set_asset_font_manager(Some(provider.into()));
                collection.set_default_font_manager(manager, None);
                collection
            })
            .clone()
    })
}

fn draw_text(
    canvas: &vg::Canvas,
    rect: Rect,
    text: &str,
    size: f32,
    fill: Color32,
    anchor: Anchor,
) {
    let mut style = TextStyle::new();
    style.set_font_families(&FAMILIES);
    style.set_font_size(size);
    style.set_color(color(fill));
    let mut paragraph_style = ParagraphStyle::new();
    paragraph_style.set_text_style(&style);
    paragraph_style.set_max_lines(1);
    paragraph_style.set_ellipsis("\u{2026}");
    paragraph_style.set_text_align(match anchor {
        Anchor::Left => TextAlign::Left,
        Anchor::Center => TextAlign::Center,
        Anchor::Right => TextAlign::Right,
    });
    let mut builder = ParagraphBuilder::new(&paragraph_style, fonts());
    builder.add_text(text);
    let mut paragraph = builder.build();
    paragraph.layout(rect.width());
    let top = rect.center().y - paragraph.height() / 2.0;
    paragraph.paint(canvas, (rect.min.x, top));
}

/// How wide `text` is on one line at `size`.
pub(crate) fn text_width(text: &str, size: f32) -> f32 {
    let mut style = TextStyle::new();
    style.set_font_families(&FAMILIES);
    style.set_font_size(size);
    let mut paragraph_style = ParagraphStyle::new();
    paragraph_style.set_text_style(&style);
    let mut builder = ParagraphBuilder::new(&paragraph_style, fonts());
    builder.add_text(text);
    let mut paragraph = builder.build();
    paragraph.layout(f32::INFINITY);
    paragraph.max_intrinsic_width().ceil()
}
