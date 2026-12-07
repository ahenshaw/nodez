//! Drawing a frame, and noting what in it can be clicked.

use std::time::Duration;

use blit::Corners;
use nodez::ecolor::Color32;
use nodez::emath::{Pos2, Rect, Vec2, pos2, vec2};
use nodez::ui::{NodeGeometry, RowKind, SocketGeometry, Viewport, lerp_color, wire_mesh};
use nodez::{
    ConnectError, Graph, NodeData, NodeId, NodeLibrary, SocketKind, SocketRef, SocketShape, Widget,
};

use super::handle::{find_socket, link_ends};
use super::input::TOOLTIP_DELAY;
use super::{EditTarget, Field, Interaction, NodeEditor, Slot, Target};
use crate::paint::{Anchor, Canvas, PaintList};

impl NodeEditor {
    pub(super) fn draw<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        now: Duration,
    ) {
        self.hits.clear();
        self.edit_rect = None;
        let viewport = self.viewport();
        self.draw_grid(list, &viewport);

        let geoms = self.geometries(library, graph);
        let pointer = self.state.pointer.filter(|_| self.state.popup.is_none());
        let hovered_socket = match self.state.interaction {
            Interaction::Idle | Interaction::DragLink { .. } => {
                pointer.and_then(|p| self.socket_at(&geoms, p))
            }
            _ => None,
        };
        // A wire under the pointer lights up, to say a double-click there
        // would cut it.
        let hovered_wire = match self.state.interaction {
            Interaction::Idle if hovered_socket.is_none() => pointer
                .filter(|p| !geoms.iter().any(|g| g.rect.contains(*p)))
                .and_then(|p| self.wire_at(graph, &geoms, p)),
            _ => None,
        };

        // Wires first, so nodes sit on top of them.
        for conn in graph.connections() {
            let (Some(from), Some(to)) = (
                find_socket(&geoms, &conn.from, SocketKind::Output, None),
                find_socket(&geoms, &conn.to, SocketKind::Input, Some(conn.order)),
            ) else {
                continue;
            };
            let waypoints: Vec<Pos2> = conn
                .waypoints
                .iter()
                .map(|p| viewport.to_screen(*p))
                .collect();
            let highlighted = hovered_wire == Some(conn.id)
                || self.state.selection.contains(&conn.from.node)
                || self.state.selection.contains(&conn.to.node);
            list.mesh(wire_mesh(
                from.center,
                to.center,
                &waypoints,
                library.types.color(from.ty),
                library.types.color(to.ty),
                &self.style,
                self.state.zoom,
                highlighted,
            ));
        }

        for geom in geoms.iter().filter(|g| g.rect.intersects(viewport.screen)) {
            self.draw_node(list, context, library, graph, geom, hovered_socket.as_ref());
        }

        // Overlays: the wire being dragged, the selection box, the cut stroke.
        match &self.state.interaction {
            Interaction::DragLink {
                anchor,
                anchor_is_output,
                cursor,
                ..
            } => {
                let kind = if *anchor_is_output {
                    SocketKind::Output
                } else {
                    SocketKind::Input
                };
                if let Some(socket) = find_socket(&geoms, anchor, kind, None) {
                    // Snap to a socket that would take the wire; over one
                    // that would refuse it, say so in red.
                    let target = hovered_socket
                        .as_ref()
                        .filter(|(node, s)| !(*node == anchor.node && s.name == anchor.socket));
                    let (end, end_color) = match target {
                        Some((node, s))
                            if link_ends(anchor, *anchor_is_output, *node, s).is_some_and(
                                |(from, to)| would_connect(graph, library, &from, &to),
                            ) =>
                        {
                            (s.center, library.types.color(s.ty))
                        }
                        Some(_) => (*cursor, self.style.wire_invalid),
                        None => (*cursor, self.style.wire_dragging),
                    };
                    let color = library.types.color(socket.ty);
                    let (from, to, a, b) = if *anchor_is_output {
                        (socket.center, end, color, end_color)
                    } else {
                        (end, socket.center, end_color, color)
                    };
                    list.mesh(wire_mesh(
                        from,
                        to,
                        &[],
                        a,
                        b,
                        &self.style,
                        self.state.zoom,
                        false,
                    ));
                }
            }
            Interaction::BoxSelect { start, cursor, .. } => {
                let rect = Rect::from_two_pos(*start, *cursor);
                list.rect(rect, self.style.box_select_fill, 0.0);
                list.outline(
                    rect,
                    self.style.box_select_outline_width,
                    self.style.box_select_outline,
                    0.0,
                );
            }
            Interaction::CutLinks { start, cursor } => {
                dashed_line(list, *start, *cursor, self.style.wire_invalid);
            }
            _ => {}
        }

        if let Some((node, socket)) = &hovered_socket
            && matches!(self.state.interaction, Interaction::Idle)
            && now.saturating_sub(self.state.moved_at) >= TOOLTIP_DELAY
        {
            self.draw_tooltip(list, context, library, graph, *node, socket);
        }

        self.draw_popup(list, context, library, graph);
    }

    /// Blender's endless grid: fine lines, every Nth one brighter.
    fn draw_grid(&self, list: &mut PaintList, viewport: &Viewport) {
        let style = &self.style;
        list.rect(viewport.screen, style.background, 0.0);
        if !style.show_grid {
            return;
        }
        let spacing = viewport.scale(style.grid_spacing);
        let subdivisions = style.grid_subdivisions.max(1);
        // Drop a level of detail rather than draw a solid wall of lines.
        let (grid, step) = if spacing < 4.0 {
            (
                style.grid_spacing * subdivisions as f32,
                subdivisions * subdivisions,
            )
        } else {
            (style.grid_spacing, subdivisions)
        };
        if viewport.scale(grid) < 3.0 {
            return;
        }
        let step = i64::from(step);
        let visible = viewport.visible_graph_rect();
        let screen = viewport.screen;
        let line = |i: i64| {
            if i.rem_euclid(step) == 0 {
                style.grid_major
            } else {
                style.grid_minor
            }
        };
        for i in (visible.left() / grid).floor() as i64..=(visible.right() / grid).ceil() as i64 {
            let x = viewport.to_screen(pos2(i as f32 * grid, 0.0)).x.round();
            list.rect(
                Rect::from_min_max(pos2(x, screen.top()), pos2(x + 1.0, screen.bottom())),
                line(i),
                0.0,
            );
        }
        for i in (visible.top() / grid).floor() as i64..=(visible.bottom() / grid).ceil() as i64 {
            let y = viewport.to_screen(pos2(0.0, i as f32 * grid)).y.round();
            list.rect(
                Rect::from_min_max(pos2(screen.left(), y), pos2(screen.right(), y + 1.0)),
                line(i),
                0.0,
            );
        }
    }

    fn draw_node<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        geom: &NodeGeometry,
        hovered: Option<&(NodeId, SocketGeometry)>,
    ) {
        let style = self.style.clone();
        let zoom = self.state.zoom;
        let (Some(node), Some(template)) =
            (graph.node(geom.id), graph.template_of(library, geom.id))
        else {
            return;
        };
        // The body blocks what is under it from the pointer.
        self.hits.push((geom.rect, Target::Node(geom.id)));
        let missing_row = |kind: RowKind, linked: bool| {
            let RowKind::Input(index) = kind else {
                return false;
            };
            style.show_missing_inputs
                && !node.muted
                && !linked
                && template.inputs.get(index).is_some_and(|s| s.required())
        };

        // Chrome: shadow, body, header, outline.
        let radius = style.node_corner_radius * zoom;
        let rect = geom.rect;
        list.rect(
            rect.translate(style.node_shadow_offset * zoom),
            style.node_shadow,
            radius,
        );
        list.rect(rect, style.node_fill, radius);
        let header_radius = if geom.header.height() >= rect.height() - 0.5 {
            Corners::all(radius)
        } else {
            Corners::new().top_left(radius).top_right(radius)
        };
        list.rect_with(
            geom.header,
            library.header_color(template),
            None,
            header_radius,
        );
        if node.muted {
            list.rect(rect, style.muted_tint, radius);
        }
        let (outline, width) = if self.state.active == Some(geom.id) {
            (style.node_active_outline, style.node_selected_outline_width)
        } else if self.state.selection.contains(&geom.id) {
            (
                style.node_selected_outline,
                style.node_selected_outline_width,
            )
        } else {
            (style.node_outline, style.node_outline_width)
        };
        list.outline(rect, (width * zoom).max(1.0), outline, radius);
        if geom
            .rows
            .iter()
            .any(|row| missing_row(row.kind, row.linked))
        {
            let width = (style.node_selected_outline_width * zoom).max(1.0);
            list.outline(rect.expand(width), width, style.missing_input, radius);
        }

        // Header: collapse arrow and title.
        let arrow = collapse_arrow(geom);
        self.hits.push((arrow, Target::Arrow(geom.id)));
        let c = arrow.center();
        let r = arrow.height() * 0.28;
        list.polygon(
            if geom.collapsed {
                vec![
                    pos2(c.x - r * 0.7, c.y - r),
                    pos2(c.x + r * 0.8, c.y),
                    pos2(c.x - r * 0.7, c.y + r),
                ]
            } else {
                vec![
                    pos2(c.x - r, c.y - r * 0.7),
                    pos2(c.x + r, c.y - r * 0.7),
                    pos2(c.x, c.y + r * 0.8),
                ]
            },
            style.header_text,
        );
        let title = Rect::from_min_max(
            pos2(arrow.right() + 2.0 * zoom, geom.header.top()),
            pos2(geom.header.right() - 4.0 * zoom, geom.header.bottom()),
        );
        if self.editing(EditTarget::Rename(geom.id)) {
            list.rect(title.shrink(1.0), field_fill(&style), 2.0 * zoom);
            self.edit_rect = Some(title);
        } else {
            let font = (style.header_font_size * zoom).max(4.0);
            list.text(
                context,
                title,
                &node.title,
                font,
                style.header_text,
                Anchor::Left,
            );
        }

        // One rail per multi-input, behind its links, so a column of slots
        // reads as one socket. Stubs past the ends say there is room for
        // another link.
        let stub = style.multi_slot_height * zoom * 0.5;
        let mut indices: Vec<usize> = geom
            .sockets
            .iter()
            .filter(|s| s.slot.is_some())
            .map(|s| s.index)
            .collect();
        indices.dedup();
        for index in indices {
            let slots = geom
                .sockets
                .iter()
                .filter(|s| s.slot.is_some() && s.index == index);
            let (mut top, mut last, mut free, mut ty) = (f32::INFINITY, None::<f32>, 0.0, None);
            for s in slots {
                top = top.min(s.center.y);
                ty = Some(s.ty);
                if s.is_free_slot {
                    free = s.center.y;
                } else {
                    last = Some(last.unwrap_or(s.center.y).max(s.center.y));
                }
            }
            let (top, bottom) = match last {
                Some(last) => (top - stub, last + stub),
                None => (free - stub * 0.5, free + stub * 0.5),
            };
            let half = (style.socket_radius * zoom).max(2.0) * 0.55;
            let rail = Rect::from_min_max(
                pos2(geom.body.left() - half, top),
                pos2(geom.body.left() + half, bottom),
            );
            let color = ty.map_or(style.node_fill, |ty| library.types.color(ty));
            list.rect(
                rail,
                lerp_color(style.node_fill, color, style.multi_slot_track),
                half,
            );
        }

        // Sockets.
        let dragging = match &self.state.interaction {
            Interaction::DragLink {
                anchor,
                anchor_is_output,
                ..
            } => Some((anchor, *anchor_is_output)),
            _ => None,
        };
        for socket in &geom.sockets {
            let candidate = dragging.map(|(anchor, is_output)| {
                (anchor.node == geom.id && anchor.socket == socket.name)
                    || link_ends(anchor, is_output, geom.id, socket)
                        .is_some_and(|(from, to)| would_connect(graph, library, &from, &to))
            });
            if socket.is_free_slot {
                // An empty slot at the end of a multi-input is only worth
                // drawing when a wire could land there.
                if candidate == Some(true) {
                    let r = (style.socket_radius * zoom).max(2.0) * 0.9;
                    let stroke = ((1.6 * zoom).max(1.5), style.socket_candidate_outline);
                    list.circle(socket.center, r, style.background, Some(stroke));
                }
                continue;
            }
            let hovered = hovered.is_some_and(|(n, s)| {
                *n == geom.id
                    && s.kind == socket.kind
                    && s.name == socket.name
                    && s.slot == socket.slot
            });
            let missing =
                socket.kind.is_input() && missing_row(RowKind::Input(socket.index), socket.linked);
            self.draw_socket(list, socket, library, candidate, hovered, missing);
        }

        if geom.collapsed || zoom < style.detail_cutoff {
            return;
        }

        // Body rows: labels, and the values of unwired inputs and params.
        let font = (style.body_font_size * zoom).max(4.0);
        for row in &geom.rows {
            match row.kind {
                RowKind::Output(index) => {
                    if let Some(spec) = template.outputs.get(index) {
                        list.text(
                            context,
                            row.rect,
                            spec.display(),
                            font,
                            style.body_text,
                            Anchor::Right,
                        );
                    }
                }
                RowKind::Input(index) => {
                    let Some(spec) = template.inputs.get(index) else {
                        continue;
                    };
                    if row.linked || spec.multi || spec.widget == Widget::None {
                        let rect = if spec.multi {
                            Rect::from_min_size(
                                row.rect.min,
                                vec2(row.rect.width(), style.multi_slot_height * zoom),
                            )
                        } else {
                            row.rect
                        };
                        let color = if missing_row(row.kind, row.linked) {
                            style.missing_input
                        } else {
                            style.body_text
                        };
                        list.text(context, rect, spec.display(), font, color, Anchor::Left);
                        continue;
                    }
                    self.draw_field(
                        list,
                        context,
                        library,
                        graph,
                        row.rect,
                        geom.id,
                        Slot::Input(index),
                    );
                }
                RowKind::Param(index) => {
                    self.draw_field(
                        list,
                        context,
                        library,
                        graph,
                        row.rect,
                        geom.id,
                        Slot::Param(index),
                    );
                }
            }
        }

        // The grip on the right edge that sets the node's width.
        let grip = geom.resize_handle(5.0 * zoom);
        self.hits.push((grip, Target::Grip(geom.id)));
        let hot = matches!(self.state.interaction, Interaction::Resize { node, .. } if node == geom.id)
            || (matches!(self.state.interaction, Interaction::Idle)
                && self.state.pointer.is_some_and(|p| grip.contains(p)));
        if hot {
            let bar = Rect::from_center_size(
                pos2(geom.rect.right() - 1.5 * zoom, geom.body.center().y),
                vec2((2.0 * zoom).max(1.5), (geom.body.height() * 0.5).max(6.0)),
            );
            list.rect(bar, style.node_selected_outline, zoom);
        }
    }

    fn draw_socket(
        &self,
        list: &mut PaintList,
        socket: &SocketGeometry,
        library: &NodeLibrary,
        candidate: Option<bool>,
        hovered: bool,
        missing: bool,
    ) {
        let style = &self.style;
        let zoom = self.state.zoom;
        let color = library.types.color(socket.ty);
        let mut radius = (style.socket_radius * zoom).max(2.0);
        let (fill, outline, width) = match candidate {
            Some(true) => {
                radius *= 1.25;
                (
                    lerp_color(color, Color32::WHITE, 0.2),
                    style.socket_candidate_outline,
                    (style.socket_outline_width * 1.8 * zoom).max(1.5),
                )
            }
            Some(false) => (
                lerp_color(
                    color,
                    Color32::from_rgb(0x20, 0x20, 0x20),
                    1.0 - style.socket_rejected_dim,
                ),
                style.socket_outline,
                style.socket_outline_width * zoom,
            ),
            None if hovered => (
                lerp_color(color, Color32::WHITE, 0.35),
                style.socket_outline,
                style.socket_outline_width * zoom,
            ),
            None => (
                color,
                style.socket_outline,
                style.socket_outline_width * zoom,
            ),
        };
        let width = width.max(0.75);
        // A halo behind the socket marks an input that has to be wired, so
        // the fill can go on meaning only the data type.
        if missing && candidate.is_none() {
            let halo = radius + (2.0 * zoom).max(1.5);
            self.socket_shape(
                list,
                socket.center,
                halo,
                library.types.shape(socket.ty),
                style.missing_input,
                None,
            );
        }
        self.socket_shape(
            list,
            socket.center,
            radius,
            library.types.shape(socket.ty),
            fill,
            Some((width, outline)),
        );
    }

    fn socket_shape(
        &self,
        list: &mut PaintList,
        center: Pos2,
        radius: f32,
        shape: SocketShape,
        fill: Color32,
        outline: Option<(f32, Color32)>,
    ) {
        match shape {
            SocketShape::Circle => list.circle(center, radius, fill, outline),
            SocketShape::Square => list.rect_with(
                Rect::from_center_size(center, Vec2::splat(radius * 1.9)),
                fill,
                outline,
                Corners::all(1.0),
            ),
            SocketShape::Diamond | SocketShape::DiamondDot => {
                let r = radius * 1.25;
                let points = |r: f32| {
                    vec![
                        pos2(center.x, center.y - r),
                        pos2(center.x + r, center.y),
                        pos2(center.x, center.y + r),
                        pos2(center.x - r, center.y),
                    ]
                };
                if let Some((width, color)) = outline {
                    list.polygon(points(r + width), color);
                }
                list.polygon(points(r), fill);
                if shape == SocketShape::DiamondDot {
                    list.circle(center, radius * 0.4, self.style.socket_outline, None);
                }
            }
        }
    }

    /// A socket's name and type, and its description if it has one.
    fn draw_tooltip<C: Canvas, N: NodeData>(
        &self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        node: NodeId,
        socket: &SocketGeometry,
    ) {
        let Some(template) = graph.template_of(library, node) else {
            return;
        };
        let spec = if socket.kind.is_input() {
            template.inputs.get(socket.index)
        } else {
            template.outputs.get(socket.index)
        };
        let Some(spec) = spec else {
            return;
        };
        let mut lines = vec![format!(
            "{} \u{2014} {}",
            spec.display(),
            library.types.name(socket.ty)
        )];
        lines.extend(spec.description.lines().map(str::to_owned));
        let size = 12.0;
        let line_height = size * 1.4;
        let width =
            lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * size * 0.55 + 16.0;
        let height = lines.len() as f32 * line_height + 8.0;
        let mut at = socket.center + vec2(12.0, 12.0);
        at.x = at.x.min(self.size.x - width - 4.0).max(4.0);
        at.y = at.y.min(self.size.y - height - 4.0).max(4.0);
        let rect = Rect::from_min_size(at, vec2(width, height));
        list.rect(rect.translate(vec2(2.0, 3.0)), self.style.node_shadow, 4.0);
        list.rect_with(
            rect,
            popup_fill(&self.style),
            Some((1.0, self.style.node_outline)),
            Corners::all(4.0),
        );
        for (i, line) in lines.iter().enumerate() {
            let row = Rect::from_min_size(
                pos2(rect.left() + 8.0, rect.top() + 4.0 + i as f32 * line_height),
                vec2(width - 16.0, line_height),
            );
            list.text(context, row, line, size, self.style.body_text, Anchor::Left);
        }
    }

    pub(super) fn editing(&self, target: EditTarget) -> bool {
        self.state
            .editing
            .as_ref()
            .is_some_and(|e| e.target == target)
    }

    pub(super) fn editing_field(&self, field: Field) -> bool {
        self.editing(EditTarget::Text(field)) || self.editing(EditTarget::Number(field))
    }
}

/// Whether linking `from` to `to` would be accepted.
fn would_connect<N: NodeData>(
    graph: &Graph<N>,
    library: &NodeLibrary,
    from: &SocketRef,
    to: &SocketRef,
) -> bool {
    matches!(
        graph.can_connect(library, from, to),
        Ok(()) | Err(ConnectError::AlreadyConnected)
    )
}

/// The triangle at the left of the header that folds a node away.
fn collapse_arrow(geom: &NodeGeometry) -> Rect {
    let h = geom.header.height();
    Rect::from_min_size(geom.header.min + vec2(h * 0.1, 0.0), vec2(h, h))
}

fn dashed_line(list: &mut PaintList, from: Pos2, to: Pos2, color: Color32) {
    let length = (to - from).length();
    if length < 1.0 {
        return;
    }
    let along = (to - from) / length;
    let across = along.rot90() * 1.0;
    let (dash, gap) = (6.0, 4.0);
    let mut t = 0.0;
    while t < length {
        let a = from + along * t;
        let b = from + along * (t + dash).min(length);
        list.polygon(vec![a - across, b - across, b + across, a + across], color);
        t += dash + gap;
    }
}

pub(super) fn field_fill(style: &nodez::EditorStyle) -> Color32 {
    if style.background.r() < 128 {
        Color32::from_rgb(0x36, 0x36, 0x36)
    } else {
        Color32::from_rgb(0xD8, 0xD8, 0xD8)
    }
}

pub(super) fn popup_fill(style: &nodez::EditorStyle) -> Color32 {
    if style.background.r() < 128 {
        Color32::from_rgb(0x2A, 0x2A, 0x2A)
    } else {
        Color32::from_rgb(0xF2, 0xF2, 0xF2)
    }
}

/// The blue Blender uses for what is on: a ticked box, a slider's fill.
pub(super) const ACCENT: Color32 = Color32::from_rgb(0x47, 0x72, 0xB3);
