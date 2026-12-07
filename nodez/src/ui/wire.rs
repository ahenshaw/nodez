//! A wire as triangles: the shape every front end fills in, so a noodle looks
//! the same whatever draws it.

use ecolor::Color32;
use emath::{Pos2, Vec2, vec2};

use super::geometry::{bezier_point, wire_path};
use super::style::EditorStyle;

/// A screen-space triangle mesh with a color at each corner.
///
/// Colors are premultiplied, as [`Color32`] always is; a toolkit that wants
/// them straight can take them apart with [`Color32::to_srgba_unmultiplied`].
#[derive(Clone, Debug, Default)]
pub struct WireMesh {
    pub vertices: Vec<(Pos2, Color32)>,
    /// Three to a triangle, indexing into `vertices`.
    pub indices: Vec<u32>,
}

impl WireMesh {
    /// The screen-space box the mesh covers, if it has any vertices.
    pub fn bounds(&self) -> Option<emath::Rect> {
        let mut points = self.vertices.iter().map(|(p, _)| *p);
        let first = points.next()?;
        Some(
            points.fold(emath::Rect::from_min_max(first, first), |r, p| {
                r.union(emath::Rect::from_min_max(p, p))
            }),
        )
    }
}

/// Mix two colors, `t` of the way from `a` to `b`.
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// One noodle, fading from the source socket's color to the target's and
/// narrowing as it goes, laid on a dark backing ribbon.
///
/// `from`, `to` and `waypoints` are in screen space; `zoom` is the editor's.
#[allow(clippy::too_many_arguments)] // each argument is a distinct visual input
pub fn wire_mesh(
    from: Pos2,
    to: Pos2,
    waypoints: &[Pos2],
    from_color: Color32,
    to_color: Color32,
    style: &EditorStyle,
    zoom: f32,
    highlighted: bool,
) -> WireMesh {
    let mut mesh = WireMesh::default();
    let points = flatten(&wire_path(from, to, waypoints, style, zoom));
    if points.len() < 2 {
        return mesh;
    }
    let width = (style.wire_width * zoom).max(1.0);

    let (a, b) = if highlighted {
        (
            lerp_color(from_color, style.wire_highlight, 0.65),
            lerp_color(to_color, style.wire_highlight, 0.65),
        )
    } else {
        (from_color, to_color)
    };

    // The gradient is placed along the straight run from socket to socket, so
    // it stays put as a wire is rerouted.
    let direction = to - from;
    let length_sq = direction.length_sq().max(1.0);
    let shade = move |p: Pos2| {
        if a == b {
            a
        } else {
            let t = ((p - from).dot(direction) / length_sq).clamp(0.0, 1.0);
            lerp_color(a, b, t)
        }
    };

    // Widest where it leaves the output, narrowest where it arrives, which is
    // the whole point: which way a wire flows can be seen without following
    // it to either end.
    //
    // The swing is either side of the width asked for rather than all of it
    // below: a wire is two pixels across and taking a fraction off that is a
    // difference nobody can see. Fattening the near end as much as the far
    // end is thinned buys twice the contrast and leaves the graph weighing
    // the same, since the width asked for is still the average.
    let taper = style.wire_taper.clamp(0.0, 1.0);
    let narrowing = move |full: f32| move |along: f32| full * (1.0 + taper - 2.0 * taper * along);

    // A dark backing ribbon reads as an outline against both nodes and
    // canvas. One ribbon for the whole wire rather than one per curve, so a
    // bend cannot lay its outline over the stretch before it.
    let outline = width + style.wire_outline_extra_width * zoom.max(0.5);
    add_ribbon(&mut mesh, &points, narrowing(outline), |_| {
        style.wire_outline
    });
    add_ribbon(&mut mesh, &points, narrowing(width), shade);
    mesh
}

/// A wire's curves as one run of points, close enough together to read as a
/// curve.
///
/// Steps to suit each curve's size: the fillet at a corner needs a handful
/// where a sweep across the canvas needs plenty.
fn flatten(path: &[[Pos2; 4]]) -> Vec<Pos2> {
    let mut points: Vec<Pos2> = Vec::new();
    for curve in path {
        let rough =
            curve[0].distance(curve[1]) + curve[1].distance(curve[2]) + curve[2].distance(curve[3]);
        let steps = ((rough / 5.0).ceil() as usize).clamp(2, 32);
        for step in 0..=steps {
            let p = bezier_point(curve, step as f32 / steps as f32);
            if points.last().is_none_or(|last| last.distance(p) > 0.05) {
                points.push(p);
            }
        }
    }
    points
}

/// Add a run of points to `mesh` as a ribbon whose width may change along it.
///
/// A stroke has one width for its whole length, so a wire that narrows cannot
/// be one. This lays down three quads per step instead: a core at full color,
/// and a band either side fading to nothing, which is the same way egui's own
/// tessellator keeps an edge from looking like stairs.
///
/// `width` is given how far along the wire a point is, from 0 at the output
/// to 1 at the input, and answers with how wide to draw it there.
fn add_ribbon(
    mesh: &mut WireMesh,
    points: &[Pos2],
    width: impl Fn(f32) -> f32,
    color: impl Fn(Pos2) -> Color32,
) {
    /// How wide the soft edge is. One pixel, the same as egui's own.
    const FEATHER: f32 = 1.0;

    // How far along each point is by distance rather than by index, so a
    // crowd of short steps around a corner does not spend more of the taper
    // than one long straight run.
    let mut along = Vec::with_capacity(points.len());
    let mut run = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            run += points[i - 1].distance(*p);
        }
        along.push(run);
    }
    let total = run.max(0.001);

    for (i, p) in points.iter().enumerate() {
        // Square to the way the wire is going, averaged across a corner so
        // the two sides of it meet.
        let back = if i > 0 {
            *p - points[i - 1]
        } else {
            Vec2::ZERO
        };
        let on = if i + 1 < points.len() {
            points[i + 1] - *p
        } else {
            Vec2::ZERO
        };
        let heading = back + on;
        let heading = if heading.length_sq() > f32::EPSILON {
            heading.normalized()
        } else {
            vec2(1.0, 0.0)
        };
        let out = vec2(-heading.y, heading.x);

        // Thinner than a pixel is drawn as a pixel that is barely there,
        // rather than as geometry too small to land on one. Without this the
        // thin end of a wire stops getting thinner and starts getting
        // blurrier, which is the opposite of the point.
        let w = width(along[i] / total).max(0.0);
        let (h, fade) = if w < 1.0 { (0.5, w) } else { (w * 0.5, 1.0) };
        let shade = color(*p).gamma_multiply(fade);
        let base = mesh.vertices.len() as u32;
        // Premultiplied, so a transparent edge is transparent black and
        // cannot leave a halo of the wire's own color.
        mesh.vertices.extend([
            (*p - out * (h + FEATHER), Color32::TRANSPARENT),
            (*p - out * h, shade),
            (*p + out * h, shade),
            (*p + out * (h + FEATHER), Color32::TRANSPARENT),
        ]);

        if i > 0 {
            let previous = base - 4;
            for band in 0..3 {
                mesh.indices.extend([
                    previous + band,
                    previous + band + 1,
                    base + band,
                    previous + band + 1,
                    base + band + 1,
                    base + band,
                ]);
            }
        }
    }
}
