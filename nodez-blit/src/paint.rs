//! A frame's drawing, recorded while the editor is built and replayed when
//! blit paints.
//!
//! blit paints after every node is built and laid out, from a closure that
//! must own what it draws. So the editor writes its frame down here, in the
//! editor's own coordinates, and the closure replays it wherever the editor
//! ended up on screen.

use blit::{Corners, LogicalPoint, LogicalRect, Paint};
use blit_gui::color::Color;
use blit_gui::mesh::{FrameMesh, Mesh, MeshVertex};
use blit_gui::path::{FramePath, PathBuilder, Stroke};
use blit_gui::rectangle::{FrameRectangle, Rectangle};
use blit_gui::style::Border;
use blit_gui::text::{
    FrameText, HorizontalAlign, TextOptions, TextOverflow, TextStyle, VerticalAlign,
};
use nodez::ecolor::Color32;
use nodez::emath::{Pos2, Rect, Vec2};

/// What a context needs to show the editor: blit's 2D commands and text,
/// and what blit's text input needs to edit a value.
pub trait Canvas:
    blit_gui::Context
    + blit_widget::Context
    + blit_widget::Clipboard
    + Paint<FrameRectangle>
    + Paint<FrameMesh>
    + Paint<FramePath>
    + Paint<FrameText>
{
}

impl<C> Canvas for C where
    C: blit_gui::Context
        + blit_widget::Context
        + blit_widget::Clipboard
        + Paint<FrameRectangle>
        + Paint<FrameMesh>
        + Paint<FramePath>
        + Paint<FrameText>
{
}

/// egui's colors are premultiplied; blit's are straight.
pub(crate) fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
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
        fill: Color,
        border: Option<(f32, Color)>,
        radius: Corners<f32>,
    },
    Mesh {
        vertices: Vec<MeshVertex>,
        indices: Vec<u32>,
        bounds: Rect,
    },
    Polygon {
        points: Vec<Pos2>,
        fill: Color,
    },
    Circle {
        center: Pos2,
        radius: f32,
        fill: Color,
        outline: Option<(f32, Color)>,
    },
    Text {
        rect: Rect,
        text: FrameText,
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
        radius: Corners<f32>,
    ) {
        self.commands.push(Command::Rect {
            rect,
            fill: color(fill),
            border: border.map(|(w, c)| (w, color(c))),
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
        let Some(bounds) = mesh.bounds() else {
            return;
        };
        let vertices = mesh
            .vertices
            .iter()
            .map(|(p, c)| MeshVertex::new(p.x, p.y, color(*c)))
            .collect();
        self.commands.push(Command::Mesh {
            vertices,
            indices: mesh.indices,
            bounds,
        });
    }

    pub fn polygon(&mut self, points: Vec<Pos2>, fill: Color32) {
        self.commands.push(Command::Polygon {
            points,
            fill: color(fill),
        });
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
            fill: color(fill),
            outline: outline.map(|(w, c)| (w, color(c))),
        });
    }

    /// Text set at `size` in `rect`, vertically centered, cut short with an
    /// ellipsis if it does not fit.
    #[allow(clippy::too_many_arguments)] // each is a distinct visual input
    pub fn text<C: Canvas>(
        &mut self,
        context: &mut C,
        rect: Rect,
        text: &str,
        size: f32,
        fill: Color32,
        anchor: Anchor,
    ) {
        if rect.width() <= 1.0 || size < 3.0 || text.is_empty() {
            return;
        }
        let run = context
            .text()
            .text_run(text, TextStyle::new().size(size).color(color(fill)));
        let colors = context.store_mut().slice_from(&[color(fill)]);
        let options = TextOptions::new()
            .overflow(TextOverflow::Ellipsis)
            .vertical_align(VerticalAlign::Center)
            .horizontal_align(match anchor {
                Anchor::Left => HorizontalAlign::Left,
                Anchor::Center => HorizontalAlign::Center,
                Anchor::Right => HorizontalAlign::Right,
            });
        self.commands.push(Command::Text {
            rect,
            text: FrameText::new(run, colors).options(options),
        });
    }

    /// Lay the frame down, with the editor's top-left corner at `origin`.
    pub fn replay<C: Canvas>(&self, context: &mut C, origin: Vec2) {
        let at = |p: Pos2| LogicalPoint::new(p.x + origin.x, p.y + origin.y);
        let area = |r: Rect| {
            LogicalRect::new(
                r.min.x + origin.x,
                r.min.y + origin.y,
                r.width(),
                r.height(),
            )
        };
        for command in &self.commands {
            match command {
                Command::Rect {
                    rect,
                    fill,
                    border,
                    radius,
                } => {
                    let mut rectangle = Rectangle::new().background(*fill).radius(*radius);
                    if let Some((width, stroke)) = border {
                        rectangle = rectangle.border(Border::solid(*width, *stroke));
                    }
                    rectangle.paint(area(*rect), context);
                }
                Command::Mesh {
                    vertices,
                    indices,
                    bounds,
                } => {
                    let moved: Vec<MeshVertex> = vertices
                        .iter()
                        .map(|v| MeshVertex {
                            position: LogicalPoint::new(
                                v.position.x + origin.x,
                                v.position.y + origin.y,
                            ),
                            color: v.color,
                        })
                        .collect();
                    Mesh {
                        vertices: &moved,
                        indices,
                    }
                    .paint(area(*bounds), context);
                }
                Command::Polygon { points, fill } => {
                    let mut path = PathBuilder::new();
                    for (i, p) in points.iter().enumerate() {
                        let p = at(*p);
                        if i == 0 {
                            path.move_to(p.x, p.y);
                        } else {
                            path.line_to(p.x, p.y);
                        }
                    }
                    path.close();
                    path.path().fill(*fill).paint(context);
                }
                Command::Circle {
                    center,
                    radius,
                    fill,
                    outline,
                } => {
                    let c = at(*center);
                    let mut path = PathBuilder::new();
                    path.circle(c.x, c.y, *radius);
                    path.path().fill(*fill).paint(context);
                    if let Some((width, stroke)) = outline {
                        path.path()
                            .fill(*stroke)
                            .stroke(Stroke::new(*width))
                            .paint(context);
                    }
                }
                Command::Text { rect, text } => context.paint(area(*rect), text),
            }
        }
    }
}
