//! The editor widget.

use std::collections::BTreeSet;

use blit::input::{Input, Key, Modifiers, MouseButton};
use blit::{Corners, Interact, InteractCx, KeyboardEvent};
use nodez::ecolor::Color32;
use nodez::emath::{Pos2, Rect, Vec2, pos2, vec2};
use nodez::ui::{
    NodeGeometry, RowKind, SocketGeometry, Viewport, lerp_color, node_geometry, node_size,
    wire_mesh,
};
use nodez::{
    ConnectError, EditorAction, EditorStyle, Graph, NodeData, NodeId, NodeLibrary, SocketKind,
    SocketRef, SocketShape, Widget,
};

use crate::paint::{Anchor, Canvas, PaintList};

/// What [`NodeEditor::show`] returns.
#[derive(Debug, Default)]
pub struct EditorResponse {
    /// The graph's contents changed this frame.
    pub changed: bool,
    /// Everything the editor did, in order.
    pub actions: Vec<EditorAction>,
}

/// A node editor for a [`Graph`], drawn with blit.
///
/// It owns the view (pan, zoom, selection, whatever drag is in flight) and
/// borrows the graph and library for each frame. Nodes are laid out by the
/// same geometry as the egui editor, so a graph looks the same in both.
///
/// | Input | Does |
/// |---|---|
/// | drag a node | move it, with the rest of the selection |
/// | click, shift-click | select, add to the selection |
/// | drag on the canvas | box select (shift adds) |
/// | drag from a socket | wire it; from a wired input, pick the wire up |
/// | middle drag, trackpad | pan |
/// | wheel | zoom about the pointer |
/// | `X`, `Delete` | delete the selection |
/// | `A` | select everything |
/// | `Home` | fit the graph in view |
/// | `Escape` | drop whatever is in flight |
#[derive(Debug)]
pub struct NodeEditor {
    pub style: EditorStyle,
    /// Graph-space offset of the view.
    pub pan: Vec2,
    pub zoom: f32,
    pub selection: BTreeSet<NodeId>,
    /// The node clicked last.
    pub active: Option<NodeId>,
    interaction: Interaction,
    pointer: Option<Pos2>,
    /// The editor's size last frame, in screen points.
    size: Vec2,
    /// Fit the graph in view as soon as there is a size to fit it in.
    fit_pending: bool,
}

#[derive(Clone, Debug, Default)]
enum Interaction {
    #[default]
    Idle,
    Pan,
    DragNodes {
        moved: bool,
    },
    DragLink {
        anchor: SocketRef,
        anchor_is_output: bool,
        cursor: Pos2,
    },
    BoxSelect {
        start: Pos2,
        cursor: Pos2,
    },
}

impl Default for NodeEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeEditor {
    pub fn new() -> Self {
        Self::with_style(EditorStyle::default())
    }

    pub fn with_style(style: EditorStyle) -> Self {
        Self {
            style,
            pan: Vec2::ZERO,
            zoom: 1.0,
            selection: BTreeSet::new(),
            active: None,
            interaction: Interaction::Idle,
            pointer: None,
            size: Vec2::ZERO,
            fit_pending: true,
        }
    }

    /// Fit the whole graph in view on the next frame.
    pub fn fit(&mut self) {
        self.fit_pending = true;
    }

    /// Build the editor into `ui`, filling it.
    pub fn show<C: Canvas, N: NodeData>(
        &mut self,
        ui: blit::Ui<'_, C>,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
    ) -> EditorResponse {
        let mut ui = ui.clip(0.0);
        let input = ui.interact(CanvasInput);
        // Where the editor was laid out last frame. Everything below is in
        // the editor's own coordinates, so the frame can be painted wherever
        // this frame's layout puts it.
        let (origin, size) = match ui.area() {
            Some(area) => (vec2(area.x, area.y), vec2(area.width, area.height)),
            None => (Vec2::ZERO, self.size),
        };
        self.size = size;
        if self.fit_pending && size.x > 0.0 && size.y > 0.0 {
            self.fit_graph(library, graph);
            self.fit_pending = false;
        }

        let mut response = EditorResponse::default();
        if let Some(event) = input.event {
            let event = event.translate(-origin);
            self.handle(event, input.hovered, library, graph, &mut response);
        }

        let mut list = PaintList::default();
        self.draw(&mut list, ui.context_mut(), library, graph);
        ui.paint(move |cx, area| list.replay(cx.context_mut(), vec2(area.x, area.y)));
        response
    }

    fn viewport(&self) -> Viewport {
        Viewport {
            screen: Rect::from_min_size(Pos2::ZERO, self.size),
            pan: self.pan,
            zoom: self.zoom,
        }
    }

    fn fit_graph<N: NodeData>(&mut self, library: &NodeLibrary, graph: &Graph<N>) {
        let style = &self.style;
        let Some(bounds) = graph.bounds(|n| node_size(graph, library, n, style).y) else {
            return;
        };
        let bounds = bounds.expand(40.0);
        let zoom = (self.size.x / bounds.width())
            .min(self.size.y / bounds.height())
            .clamp(style.min_zoom, 1.0);
        self.zoom = zoom;
        // Center the bounds: screen center = (center + pan) * zoom.
        self.pan = (self.size * 0.5) / zoom - bounds.center().to_vec2();
    }

    fn zoom_about(&mut self, anchor: Pos2, factor: f32) {
        let before = self.viewport().to_graph(anchor);
        self.zoom = (self.zoom * factor).clamp(self.style.min_zoom, self.style.max_zoom);
        self.pan = anchor.to_vec2() / self.zoom - before.to_vec2();
    }

    fn geometries<N: NodeData>(
        &self,
        library: &NodeLibrary,
        graph: &Graph<N>,
    ) -> Vec<NodeGeometry> {
        let viewport = self.viewport();
        graph
            .nodes_in_draw_order()
            .map(|node| node_geometry(graph, library, node, &self.style, &viewport))
            .collect()
    }

    // ------------------------------------------------------------- input

    fn handle<N: NodeData>(
        &mut self,
        event: Event,
        hovered: bool,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        response: &mut EditorResponse,
    ) {
        match event {
            Event::Down {
                at,
                button,
                modifiers,
            } => {
                self.pointer = Some(at);
                if !hovered || !matches!(self.interaction, Interaction::Idle) {
                    return;
                }
                match button {
                    MouseButton::Primary => self.press(at, modifiers, library, graph, response),
                    MouseButton::Middle => self.interaction = Interaction::Pan,
                    _ => {}
                }
            }
            Event::Move { at } => {
                let delta = self.pointer.map_or(Vec2::ZERO, |last| at - last);
                self.pointer = Some(at);
                self.drag(at, delta, graph);
            }
            Event::Up { at, button } => {
                self.pointer = Some(at);
                self.release(at, button, library, graph, response);
            }
            Event::Leave => self.pointer = None,
            Event::Scroll {
                at,
                delta,
                modifiers,
                continuous,
            } => {
                if !hovered {
                    return;
                }
                // A trackpad pans, as the egui editor's `ScrollMode::Auto`
                // does; a wheel zooms, as in Blender. blit reports scrolling
                // as how far the content moves, so up the wheel is negative.
                if continuous && !modifiers.control() {
                    self.pan -= delta / self.zoom;
                } else {
                    self.zoom_about(at, (-delta.y * self.style.zoom_speed).exp());
                }
            }
            Event::Key { key, modifiers } => self.key(key, modifiers, library, graph, response),
            Event::Cancel => self.interaction = Interaction::Idle,
        }
    }

    fn press<N: NodeData>(
        &mut self,
        at: Pos2,
        modifiers: Modifiers,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        response: &mut EditorResponse,
    ) {
        let geoms = self.geometries(library, graph);
        if let Some((node, socket)) = self.socket_at(&geoms, at) {
            self.start_link(graph, node, &socket, response);
            return;
        }
        let Some(geom) = geoms.iter().rev().find(|g| g.rect.contains(at)) else {
            if !modifiers.shift() && (!self.selection.is_empty() || self.active.is_some()) {
                self.selection.clear();
                self.active = None;
                response.actions.push(EditorAction::SelectionChanged);
            }
            self.interaction = Interaction::BoxSelect {
                start: at,
                cursor: at,
            };
            return;
        };
        let id = geom.id;
        if collapse_arrow(geom).contains(at)
            && let Some(node) = graph.node_mut(id)
        {
            node.collapsed = !node.collapsed;
            response.changed = true;
            return;
        }
        // Shift-clicking a selected node takes it out, and drags nothing.
        if modifiers.shift() && self.selection.remove(&id) {
            if self.active == Some(id) {
                self.active = None;
            }
            response.actions.push(EditorAction::SelectionChanged);
            return;
        }
        if modifiers.shift() {
            self.selection.insert(id);
        } else if !self.selection.contains(&id) {
            self.selection = BTreeSet::from([id]);
        }
        self.active = Some(id);
        response.actions.push(EditorAction::SelectionChanged);
        graph.raise_node(id);
        self.interaction = Interaction::DragNodes { moved: false };
    }

    fn drag<N: NodeData>(&mut self, at: Pos2, delta: Vec2, graph: &mut Graph<N>) {
        match &mut self.interaction {
            Interaction::Pan => self.pan += delta / self.zoom,
            Interaction::DragNodes { moved } => {
                if delta != Vec2::ZERO {
                    *moved = true;
                    for id in &self.selection {
                        if let Some(node) = graph.node_mut(*id) {
                            node.position += delta / self.zoom;
                        }
                    }
                }
            }
            Interaction::DragLink { cursor, .. } | Interaction::BoxSelect { cursor, .. } => {
                *cursor = at;
            }
            Interaction::Idle => {}
        }
    }

    fn release<N: NodeData>(
        &mut self,
        at: Pos2,
        button: MouseButton,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        response: &mut EditorResponse,
    ) {
        match (std::mem::take(&mut self.interaction), button) {
            (Interaction::Pan, MouseButton::Middle) => {}
            (Interaction::DragNodes { moved }, MouseButton::Primary) => {
                if moved {
                    response.actions.push(EditorAction::NodesMoved(
                        self.selection.iter().copied().collect(),
                    ));
                }
            }
            (
                Interaction::DragLink {
                    anchor,
                    anchor_is_output,
                    ..
                },
                MouseButton::Primary,
            ) => {
                let geoms = self.geometries(library, graph);
                let Some((node, socket)) = self.socket_at(&geoms, at) else {
                    return;
                };
                let Some((from, to)) = link_ends(&anchor, anchor_is_output, node, &socket) else {
                    response
                        .actions
                        .push(EditorAction::ConnectionRejected(ConnectError::SelfLink));
                    return;
                };
                let result = match socket.slot {
                    // Dropping on a slot of a multi-input says where in the
                    // order the link goes.
                    Some(slot) if anchor_is_output => graph.connect_at(library, from, to, slot),
                    _ => graph.connect(library, from, to),
                };
                match result {
                    Ok(id) => {
                        response.actions.push(EditorAction::Connected(id));
                        response.changed = true;
                    }
                    Err(ConnectError::AlreadyConnected) => {}
                    Err(e) => response.actions.push(EditorAction::ConnectionRejected(e)),
                }
            }
            (Interaction::BoxSelect { start, .. }, MouseButton::Primary) => {
                let rect = Rect::from_two_pos(start, at);
                for geom in self.geometries(library, graph) {
                    if rect.intersects(geom.rect) {
                        self.selection.insert(geom.id);
                    }
                }
                response.actions.push(EditorAction::SelectionChanged);
            }
            // A different button let go: carry on with what was in flight.
            (interaction, _) => self.interaction = interaction,
        }
    }

    fn key<N: NodeData>(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        response: &mut EditorResponse,
    ) {
        if modifiers.control() || modifiers.alt() || modifiers.super_key() {
            return;
        }
        match key {
            Key::Character('x' | 'X') | Key::Delete => {
                let removed: Vec<NodeId> =
                    std::mem::take(&mut self.selection).into_iter().collect();
                if removed.is_empty() {
                    return;
                }
                for id in &removed {
                    graph.remove_node(*id);
                }
                self.active = None;
                self.interaction = Interaction::Idle;
                response.actions.push(EditorAction::NodesRemoved(removed));
                response.changed = true;
            }
            Key::Character('a' | 'A') => {
                self.selection = graph.node_ids().collect();
                response.actions.push(EditorAction::SelectionChanged);
            }
            Key::Home => self.fit_graph(library, graph),
            Key::Escape => self.interaction = Interaction::Idle,
            _ => {}
        }
    }

    /// The socket under `at`, nearest first, topmost node winning a tie.
    fn socket_at(&self, geoms: &[NodeGeometry], at: Pos2) -> Option<(NodeId, SocketGeometry)> {
        let radius = self.style.socket_radius * self.zoom + self.style.socket_grab_padding;
        let mut best: Option<(f32, NodeId, &SocketGeometry)> = None;
        for geom in geoms.iter().rev() {
            for socket in &geom.sockets {
                let distance = (socket.center - at).length();
                if distance <= radius && best.is_none_or(|(d, ..)| distance < d) {
                    best = Some((distance, geom.id, socket));
                }
            }
        }
        best.map(|(_, node, socket)| (node, socket.clone()))
    }

    fn start_link<N: NodeData>(
        &mut self,
        graph: &mut Graph<N>,
        node: NodeId,
        socket: &SocketGeometry,
        response: &mut EditorResponse,
    ) {
        // Dragging off a wired input picks its wire up, as in Blender.
        let existing = socket.kind.is_input().then(|| match socket.slot {
            Some(slot) => graph
                .links_into(node, &socket.name)
                .find(|c| c.order == slot),
            None => graph.link_into(node, &socket.name),
        });
        if let Some(Some(conn)) = existing {
            let (id, anchor) = (conn.id, conn.from.clone());
            if let Some(conn) = graph.disconnect(id) {
                response.actions.push(EditorAction::Disconnected(conn));
                response.changed = true;
            }
            self.interaction = Interaction::DragLink {
                anchor,
                anchor_is_output: true,
                cursor: socket.center,
            };
            return;
        }
        self.interaction = Interaction::DragLink {
            anchor: SocketRef::new(node, socket.name.clone()),
            anchor_is_output: socket.kind.is_output(),
            cursor: socket.center,
        };
    }

    // ------------------------------------------------------------ drawing

    fn draw<C: Canvas, N: NodeData>(
        &self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
    ) {
        let viewport = self.viewport();
        self.draw_grid(list, &viewport);

        let geoms = self.geometries(library, graph);
        let hovered = match self.interaction {
            Interaction::Idle | Interaction::DragLink { .. } => {
                self.pointer.and_then(|p| self.socket_at(&geoms, p))
            }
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
            let highlighted =
                self.selection.contains(&conn.from.node) || self.selection.contains(&conn.to.node);
            list.mesh(wire_mesh(
                from.center,
                to.center,
                &waypoints,
                library.types.color(from.ty),
                library.types.color(to.ty),
                &self.style,
                self.zoom,
                highlighted,
            ));
        }

        for geom in geoms.iter().filter(|g| g.rect.intersects(viewport.screen)) {
            self.draw_node(list, context, library, graph, geom, hovered.as_ref());
        }

        // Overlays: the wire being dragged and the selection box.
        match &self.interaction {
            Interaction::DragLink {
                anchor,
                anchor_is_output,
                cursor,
            } => {
                let kind = if *anchor_is_output {
                    SocketKind::Output
                } else {
                    SocketKind::Input
                };
                let Some(socket) = find_socket(&geoms, anchor, kind, None) else {
                    return;
                };
                // Snap to a socket that would take the wire; over one that
                // would refuse it, say so in red.
                let target = hovered
                    .as_ref()
                    .filter(|(node, s)| !(*node == anchor.node && s.name == anchor.socket));
                let (end, end_color) = match target {
                    Some((node, s))
                        if link_ends(anchor, *anchor_is_output, *node, s).is_some_and(
                            |(from, to)| self.would_connect(graph, library, &from, &to),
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
                    self.zoom,
                    false,
                ));
            }
            Interaction::BoxSelect { start, cursor } => {
                let rect = Rect::from_two_pos(*start, *cursor);
                list.rect(rect, self.style.box_select_fill, 0.0);
                list.outline(
                    rect,
                    self.style.box_select_outline_width,
                    self.style.box_select_outline,
                    0.0,
                );
            }
            _ => {}
        }
    }

    fn would_connect<N: NodeData>(
        &self,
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
        &self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        geom: &NodeGeometry,
        hovered: Option<&(NodeId, SocketGeometry)>,
    ) {
        let style = &self.style;
        let zoom = self.zoom;
        let (Some(node), Some(template)) =
            (graph.node(geom.id), graph.template_of(library, geom.id))
        else {
            return;
        };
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
        let (outline, width) = if self.active == Some(geom.id) {
            (style.node_active_outline, style.node_selected_outline_width)
        } else if self.selection.contains(&geom.id) {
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
        let font = (style.header_font_size * zoom).max(4.0);
        list.text(
            context,
            title,
            &node.title,
            font,
            style.header_text,
            Anchor::Left,
        );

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
        let dragging = match &self.interaction {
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
                        .is_some_and(|(from, to)| self.would_connect(graph, library, &from, &to))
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
                            let h = style.multi_slot_height * zoom;
                            Rect::from_min_size(row.rect.min, vec2(row.rect.width(), h))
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
                    let value = node
                        .input_value(&spec.name)
                        .map(std::borrow::Cow::into_owned)
                        .unwrap_or_else(|| spec.default.clone());
                    self.draw_value(
                        list,
                        context,
                        row.rect,
                        spec.display(),
                        &spec.widget,
                        &value,
                        true,
                    );
                }
                RowKind::Param(index) => {
                    let Some(spec) = template.params.get(index) else {
                        continue;
                    };
                    let value = node
                        .param(&spec.name)
                        .map(std::borrow::Cow::into_owned)
                        .unwrap_or_else(|| spec.default.clone());
                    self.draw_value(
                        list,
                        context,
                        row.rect,
                        spec.display(),
                        &spec.widget,
                        &value,
                        spec.show_label,
                    );
                }
            }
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
        let zoom = self.zoom;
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

    /// An editable value, shown read-only: a label, and the value in a field.
    #[allow(clippy::too_many_arguments)] // each is a distinct visual input
    fn draw_value<C: Canvas>(
        &self,
        list: &mut PaintList,
        context: &mut C,
        row: Rect,
        label: &str,
        widget: &Widget,
        value: &nodez::Value,
        show_label: bool,
    ) {
        let style = &self.style;
        let zoom = self.zoom;
        let font = (style.body_font_size * zoom).max(4.0);
        let field_fill = if style.background.r() < 128 {
            Color32::from_rgb(0x36, 0x36, 0x36)
        } else {
            Color32::from_rgb(0xD8, 0xD8, 0xD8)
        };
        let pad = 4.0 * zoom;
        if let Widget::Checkbox = widget {
            let side = (row.height() * 0.7).min(14.0 * zoom);
            let check = Rect::from_min_size(
                pos2(row.left(), row.center().y - side * 0.5),
                Vec2::splat(side),
            );
            let on = value.as_bool().unwrap_or(false);
            let fill = if on {
                Color32::from_rgb(0x47, 0x72, 0xB3)
            } else {
                field_fill
            };
            list.rect(check, fill, 3.0 * zoom);
            let text = Rect::from_min_max(pos2(check.right() + pad, row.top()), row.max);
            list.text(context, text, label, font, style.body_text, Anchor::Left);
            return;
        }
        // Widgets that carry their own label in the egui editor get it inside
        // the field here; the rest split the row as the egui editor does.
        let self_labeling = matches!(
            widget,
            Widget::Text { .. } | Widget::Vec2 { .. } | Widget::Vec3 { .. }
        );
        let field = if !show_label || self_labeling {
            row
        } else {
            let label_width = (row.width() * 0.45).min(90.0 * zoom);
            let label_rect = Rect::from_min_size(row.min, vec2(label_width, row.height()));
            list.text(
                context,
                label_rect,
                label,
                font,
                style.body_text,
                Anchor::Left,
            );
            Rect::from_min_max(
                pos2(row.left() + label_width + 2.0 * zoom, row.top()),
                row.max,
            )
        };
        list.rect(field, field_fill, 3.0 * zoom);
        let inner = field.shrink2(vec2(pad, 0.0));
        let shown = match (widget, value) {
            (Widget::Text { .. }, nodez::Value::Text(s)) if s.is_empty() => {
                list.text(
                    context,
                    inner,
                    label,
                    font,
                    lerp_color(style.body_text, field_fill, 0.5),
                    Anchor::Left,
                );
                return;
            }
            (Widget::Text { .. }, nodez::Value::Text(s)) => s.clone(),
            (_, nodez::Value::Float(f)) => format!("{f:.3}"),
            _ => value.to_string(),
        };
        if self_labeling && !matches!(widget, Widget::Text { .. }) && show_label {
            list.text(context, inner, label, font, style.body_text, Anchor::Left);
            list.text(context, inner, &shown, font, style.body_text, Anchor::Right);
        } else {
            list.text(context, inner, &shown, font, style.body_text, Anchor::Left);
        }
    }
}

/// The triangle at the left of the header that folds a node away.
fn collapse_arrow(geom: &NodeGeometry) -> Rect {
    let h = geom.header.height();
    Rect::from_min_size(geom.header.min + vec2(h * 0.1, 0.0), vec2(h, h))
}

/// Which end of a new link is which, given the end it started from and the
/// socket it was dropped on; `None` when both are the same kind.
fn link_ends(
    anchor: &SocketRef,
    anchor_is_output: bool,
    node: NodeId,
    socket: &SocketGeometry,
) -> Option<(SocketRef, SocketRef)> {
    let target = SocketRef::new(node, socket.name.clone());
    match (anchor_is_output, socket.kind) {
        (true, SocketKind::Input) => Some((anchor.clone(), target)),
        (false, SocketKind::Output) => Some((target, anchor.clone())),
        _ => None,
    }
}

/// A socket's geometry, or one attachment point of a multi-input.
fn find_socket<'a>(
    geoms: &'a [NodeGeometry],
    socket: &SocketRef,
    kind: SocketKind,
    slot: Option<u32>,
) -> Option<&'a SocketGeometry> {
    let geom = geoms.iter().find(|g| g.id == socket.node)?;
    match slot {
        Some(slot) => geom.socket_slot(kind, &socket.socket, slot),
        None => geom.socket_named(kind, &socket.socket),
    }
}

// ----------------------------------------------------------------- input

/// What one frame's input was, as far as the canvas cares.
#[derive(Clone, Copy, Debug)]
enum Event {
    Down {
        at: Pos2,
        button: MouseButton,
        modifiers: Modifiers,
    },
    Up {
        at: Pos2,
        button: MouseButton,
    },
    Move {
        at: Pos2,
    },
    Leave,
    Scroll {
        at: Pos2,
        delta: Vec2,
        modifiers: Modifiers,
        continuous: bool,
    },
    Key {
        key: Key,
        modifiers: Modifiers,
    },
    Cancel,
}

impl Event {
    fn translate(self, by: Vec2) -> Self {
        match self {
            Self::Down {
                at,
                button,
                modifiers,
            } => Self::Down {
                at: at + by,
                button,
                modifiers,
            },
            Self::Up { at, button } => Self::Up {
                at: at + by,
                button,
            },
            Self::Move { at } => Self::Move { at: at + by },
            Self::Scroll {
                at,
                delta,
                modifiers,
                continuous,
            } => Self::Scroll {
                at: at + by,
                delta,
                modifiers,
                continuous,
            },
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct CanvasResponse {
    event: Option<Event>,
    /// The pointer is over the editor rather than something drawn above it.
    hovered: bool,
}

/// Hands the editor each input as it arrives.
///
/// blit builds once per input, so each build sees exactly one event. A drag
/// is followed through the raw pointer moves, which keep coming once the
/// pointer has left the editor, rather than through blit's contacts.
#[derive(Clone, Copy, Debug)]
struct CanvasInput;

impl<C: blit::Context<Scalar = f32>> Interact<C> for CanvasInput {
    type State = ();
    type Response = CanvasResponse;

    fn update(&self, _: &mut (), cx: &mut InteractCx<'_, f32>) -> CanvasResponse {
        let p = |p: blit::Point<f32>| pos2(p.x, p.y);
        let event = match cx.input() {
            Input::MouseDown {
                position,
                button,
                modifiers,
            } => Some(Event::Down {
                at: p(*position),
                button: *button,
                modifiers: *modifiers,
            }),
            Input::MouseUp {
                position, button, ..
            } => Some(Event::Up {
                at: p(*position),
                button: *button,
            }),
            Input::MouseMove { position, .. } => Some(Event::Move { at: p(*position) }),
            Input::MouseLeave => Some(Event::Leave),
            Input::Scroll {
                position,
                delta,
                modifiers,
                continuous,
                ..
            } => Some(Event::Scroll {
                at: p(*position),
                delta: vec2(delta.x, delta.y),
                modifiers: *modifiers,
                continuous: *continuous,
            }),
            Input::Cancel => Some(Event::Cancel),
            Input::Key(_) => match cx.keyboard() {
                Some(KeyboardEvent::Key(key)) if key.pressed => {
                    cx.claim_keyboard();
                    Some(Event::Key {
                        key: key.key,
                        modifiers: key.modifiers,
                    })
                }
                _ => None,
            },
            _ => None,
        };
        CanvasResponse {
            event,
            hovered: cx.hovered(),
        }
    }
}

#[cfg(test)]
mod tests {
    use nodez::{NodeTemplate, SocketSpec};

    use super::*;

    /// Two sources of a number and a sink that takes one, side by side.
    fn fixture() -> (NodeLibrary, Graph, [NodeId; 3], NodeEditor) {
        let mut library = NodeLibrary::new();
        let number = library.types.add("Number", Color32::GRAY);
        let text = library.types.add("Text", Color32::WHITE);
        let source = library
            .register(NodeTemplate::new("source", "Source").output(SocketSpec::new("out", number)));
        let sink = library.register(
            NodeTemplate::new("sink", "Sink")
                .input(SocketSpec::new("in", number))
                .input(SocketSpec::new("label", text)),
        );
        let mut graph = Graph::new();
        let a = graph.add_node(&library, source, pos2(0.0, 0.0));
        let b = graph.add_node(&library, source, pos2(0.0, 200.0));
        let c = graph.add_node(&library, sink, pos2(400.0, 0.0));
        let mut editor = NodeEditor::new();
        editor.size = vec2(1000.0, 600.0);
        editor.fit_pending = false;
        (library, graph, [a, b, c], editor)
    }

    fn socket(
        editor: &NodeEditor,
        library: &NodeLibrary,
        graph: &Graph,
        node: NodeId,
        kind: SocketKind,
        name: &str,
    ) -> Pos2 {
        let geoms = editor.geometries(library, graph);
        geoms
            .iter()
            .find(|g| g.id == node)
            .unwrap()
            .socket_named(kind, name)
            .unwrap()
            .center
    }

    /// Press at `from`, move to `to`, let go there.
    fn drag(
        editor: &mut NodeEditor,
        library: &NodeLibrary,
        graph: &mut Graph,
        from: Pos2,
        to: Pos2,
    ) -> EditorResponse {
        let mut response = EditorResponse::default();
        for event in [
            Event::Move { at: from },
            Event::Down {
                at: from,
                button: MouseButton::Primary,
                modifiers: Modifiers::NONE,
            },
            Event::Move { at: to },
            Event::Up {
                at: to,
                button: MouseButton::Primary,
            },
        ] {
            editor.handle(event, true, library, graph, &mut response);
        }
        response
    }

    #[test]
    fn dragging_between_sockets_connects_them() {
        let (library, mut graph, [a, _, c], mut editor) = fixture();
        let from = socket(&editor, &library, &graph, a, SocketKind::Output, "out");
        let to = socket(&editor, &library, &graph, c, SocketKind::Input, "in");
        let response = drag(&mut editor, &library, &mut graph, from, to);
        assert!(response.changed);
        assert_eq!(graph.link_into(c, "in").map(|l| l.from.node), Some(a));
    }

    #[test]
    fn an_incompatible_socket_refuses_the_wire() {
        let (library, mut graph, [a, _, c], mut editor) = fixture();
        let from = socket(&editor, &library, &graph, a, SocketKind::Output, "out");
        let to = socket(&editor, &library, &graph, c, SocketKind::Input, "label");
        let response = drag(&mut editor, &library, &mut graph, from, to);
        assert!(!response.changed);
        assert_eq!(graph.connection_count(), 0);
        assert!(matches!(
            response.actions.as_slice(),
            [EditorAction::ConnectionRejected(
                ConnectError::TypeMismatch { .. }
            )]
        ));
    }

    #[test]
    fn picking_a_wire_up_off_an_input_unplugs_it() {
        let (library, mut graph, [a, b, c], mut editor) = fixture();
        graph.connect(&library, (a, "out"), (c, "in")).unwrap();
        // Pick the wire up off the input and drop it on the other source.
        let from = socket(&editor, &library, &graph, c, SocketKind::Input, "in");
        let to = socket(&editor, &library, &graph, b, SocketKind::Output, "out");
        drag(&mut editor, &library, &mut graph, from, to);
        // Dropped on an output, a wire picked up by its input end is refused:
        // it is still the output end that is held.
        assert_eq!(graph.connection_count(), 0);

        graph.connect(&library, (a, "out"), (c, "in")).unwrap();
        let away = from + vec2(-100.0, 150.0);
        drag(&mut editor, &library, &mut graph, from, away);
        assert_eq!(
            graph.connection_count(),
            0,
            "dropped in empty space, the wire is gone"
        );
    }

    #[test]
    fn dragging_a_node_moves_the_selection_by_the_pointer_over_the_zoom() {
        let (library, mut graph, [a, b, _], mut editor) = fixture();
        editor.zoom = 2.0;
        editor.selection = BTreeSet::from([a, b]);
        let header = editor
            .geometries(&library, &graph)
            .iter()
            .find(|g| g.id == a)
            .unwrap()
            .header
            .center();
        let before = graph.node(b).unwrap().position;
        drag(
            &mut editor,
            &library,
            &mut graph,
            header,
            header + vec2(40.0, 20.0),
        );
        assert_eq!(graph.node(b).unwrap().position, before + vec2(20.0, 10.0));
        assert_eq!(editor.active, Some(a));
    }

    #[test]
    fn box_select_takes_what_it_touches() {
        let (library, mut graph, [a, b, c], mut editor) = fixture();
        editor.selection = BTreeSet::from([c]);
        editor.active = Some(c);
        let geoms = editor.geometries(&library, &graph);
        let rect = |id| geoms.iter().find(|g| g.id == id).unwrap().rect;
        // From empty space left of the sources to the middle of both.
        let start = rect(a).left_top() - vec2(20.0, 20.0);
        let end = rect(b).center();
        drag(&mut editor, &library, &mut graph, start, end);
        assert_eq!(editor.selection, BTreeSet::from([a, b]));
        assert_eq!(editor.active, None);
    }

    #[test]
    fn x_deletes_the_selection() {
        let (library, mut graph, [a, _, c], mut editor) = fixture();
        graph.connect(&library, (a, "out"), (c, "in")).unwrap();
        editor.selection = BTreeSet::from([a]);
        let mut response = EditorResponse::default();
        let x = Event::Key {
            key: Key::Character('x'),
            modifiers: Modifiers::NONE,
        };
        editor.handle(x, true, &library, &mut graph, &mut response);
        assert!(!graph.contains_node(a));
        assert_eq!(graph.connection_count(), 0);
        assert!(response.changed);
    }

    #[test]
    fn the_wheel_zooms_about_the_pointer() {
        let (library, mut graph, _, mut editor) = fixture();
        let at = pos2(300.0, 200.0);
        let under = editor.viewport().to_graph(at);
        let mut response = EditorResponse::default();
        // blit reports a notch up the wheel as the content moving up.
        let notch = Event::Scroll {
            at,
            delta: vec2(0.0, -40.0),
            modifiers: Modifiers::NONE,
            continuous: false,
        };
        editor.handle(notch, true, &library, &mut graph, &mut response);
        assert!(editor.zoom > 1.0);
        let after = editor.viewport().to_graph(at);
        assert!(
            (after - under).length() < 1e-3,
            "{under:?} moved to {after:?}"
        );
    }

    #[test]
    fn fitting_centers_the_graph() {
        let (library, graph, _, mut editor) = fixture();
        editor.fit_graph(&library, &graph);
        let style = &editor.style;
        let bounds = graph
            .bounds(|n| node_size(&graph, &library, n, style).y)
            .unwrap();
        let center = editor.viewport().to_screen(bounds.center());
        assert!((center - pos2(500.0, 300.0)).length() < 1e-3, "{center:?}");
    }
}
