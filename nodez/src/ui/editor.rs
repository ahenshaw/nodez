//! The egui editor widget.
//!
//! [`NodeEditor`] owns view state (pan, zoom, selection, whatever drag is in
//! flight) and borrows the [`Graph`] and [`NodeLibrary`] for the duration of a
//! frame, so the same graph can be shown in more than one editor.

use std::collections::{HashMap, HashSet};

use egui::{
    Align2, CornerRadius, FontId, Id, Key, Modifiers, PointerButton, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::graph::{
    ConnectError, Connection, ConnectionId, Graph, NodeData, NodeId, SocketKind, SocketRef,
};
use crate::template::{NodeLibrary, NodeTemplate, SocketSpec, TemplateId, Widget};
use crate::types::DataTypeId;

use super::draw::{self, NodeChromeState, SocketState};
use super::geometry::{self, RowGeometry, RowKind, SocketGeometry, Viewport, node_size};
use super::menu::{self, LinkFilter, MenuState};
use super::style::EditorStyle;
use super::{EditorAction, ScrollMode, history, widgets};

/// What [`NodeEditor::show`] returns.
#[derive(Debug)]
pub struct EditorResponse {
    /// The response for the editor's background area.
    pub response: Response,
    /// True when the graph's contents changed this frame.
    pub changed: bool,
    /// Everything that happened, in order.
    pub actions: Vec<EditorAction>,
}

impl EditorResponse {
    /// Whether any action matches a predicate.
    pub fn any(&self, mut f: impl FnMut(&EditorAction) -> bool) -> bool {
        self.actions.iter().any(&mut f)
    }
}

/// What the pointer is currently doing.
#[derive(Clone, Debug)]
enum Interaction {
    Idle,
    /// Dragging the selection with the mouse held down.
    DragNodes { moved: bool },
    /// Blender's `G`: nodes follow the pointer until a click confirms.
    Grab {
        start: Pos2,
        origins: Vec<(NodeId, Pos2)>,
    },
    /// Pulling a wire out of a socket.
    DragLink {
        anchor: SocketRef,
        anchor_is_output: bool,
        ty: DataTypeId,
        cursor: Pos2,
    },
    BoxSelect { start: Pos2, additive: bool },
    /// Ctrl-drag across wires to sever them.
    CutLinks { start: Pos2, cursor: Pos2 },
    Resize { node: NodeId, start_width: f32, start_x: f32 },
}

impl Interaction {
    fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }
}

/// View state: where the camera is, what is selected, what drag is in flight.
#[derive(Clone, Debug)]
pub struct EditorState {
    /// Graph-space offset of the view. Increasing `pan` moves content right.
    pub pan: Vec2,
    pub zoom: f32,
    /// Every selected node.
    pub selection: HashSet<NodeId>,
    /// The last node clicked, drawn with a brighter outline.
    pub active: Option<NodeId>,
    interaction: Interaction,
    menu: Option<MenuState>,
    renaming: Option<NodeId>,
    rename_buffer: String,
    /// The node whose comment is being edited, under it.
    commenting: Option<NodeId>,
    comment_buffer: String,
    /// The comment box has just opened and wants the keyboard.
    comment_focus: bool,
    /// Set when a node should be raised at the end of the frame.
    raise: Option<NodeId>,
    /// Whether the scroll in flight came from a trackpad rather than a wheel.
    ///
    /// Remembered across frames because egui smooths a scroll out over several
    /// of them, and only the first carries the originating event.
    scroll_is_trackpad: bool,
    /// Undo and redo.
    history: history::History,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
            selection: HashSet::new(),
            active: None,
            interaction: Interaction::Idle,
            menu: None,
            renaming: None,
            rename_buffer: String::new(),
            commenting: None,
            comment_buffer: String::new(),
            comment_focus: false,
            raise: None,
            scroll_is_trackpad: false,
            history: history::History::default(),
        }
    }
}

impl EditorState {
    pub fn selection(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.selection.iter().copied()
    }

    pub fn is_selected(&self, node: NodeId) -> bool {
        self.selection.contains(&node)
    }

    pub fn select_only(&mut self, node: NodeId) {
        self.selection.clear();
        self.selection.insert(node);
        self.active = Some(node);
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.active = None;
    }

    /// Whether `Ctrl`+`Z` has anything to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether `Ctrl`+`Shift`+`Z` has anything to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    #[deprecated(since = "0.7.0", note = "undo covers every edit now; use `can_undo`")]
    pub fn can_undo_move(&self) -> bool {
        self.can_undo()
    }

    /// Cancel any drag, grab or popup in progress.
    pub fn cancel_interaction(&mut self) {
        self.interaction = Interaction::Idle;
        self.menu = None;
        self.renaming = None;
        self.commenting = None;
    }

    /// Center the view on a graph-space point.
    pub fn center_on(&mut self, screen: Rect, point: Pos2) {
        self.pan = screen.size() * 0.5 / self.zoom - point.to_vec2();
    }

    /// Fit a graph-space rectangle into the view, with a little margin.
    pub fn fit(&mut self, screen: Rect, bounds: Rect, style: &EditorStyle) {
        self.fit_in(screen, screen, bounds, style);
    }

    /// Fit a graph-space rectangle into `area`, a part of the editor's
    /// `screen`, with a little margin.
    pub fn fit_in(&mut self, screen: Rect, area: Rect, bounds: Rect, style: &EditorStyle) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let margin = 40.0;
        let available = vec2(
            (area.width() - margin * 2.0).max(1.0),
            (area.height() - margin * 2.0).max(1.0),
        );
        let zoom = (available.x / bounds.width())
            .min(available.y / bounds.height())
            .clamp(style.min_zoom, style.max_zoom);
        self.zoom = zoom;
        self.pan = (area.center() - screen.min) / zoom - bounds.center().to_vec2();
    }
}

/// A Blender-style node editor.
#[derive(Debug)]
pub struct NodeEditor {
    pub state: EditorState,
    pub style: EditorStyle,
    /// The id the editor uses for its popups. Change it if you show two editors.
    pub id: Option<Id>,
    /// What a bare scroll does.
    pub scroll_mode: ScrollMode,
    /// Entries of your own for a node's right-click menu, shown below the
    /// built-in ones. Picking one reports [`EditorAction::NodeMenu`].
    pub node_menu: Vec<String>,
    /// More to say about a socket when it is hovered, such as what a wired
    /// input's value turns out to be. An input's note also shows over its
    /// label while it is wired. Set it as the graph changes; the editor only
    /// reads it.
    pub notes: HashMap<SocketRef, String>,
    /// The type to draw a socket as, where the app knows better than the
    /// template: a generic socket whose type has been worked out, say. Only
    /// the look follows it, fill, shape and wires; what may connect still
    /// goes by the declared type. Set it as the graph changes.
    pub shown_types: HashMap<(SocketRef, SocketKind), DataTypeId>,
    /// The wires drawn as stubs this frame, which cannot be hovered or cut.
    stubbed: HashSet<ConnectionId>,
    /// The legend's size when last drawn, which framing keeps clear of.
    legend: Option<Vec2>,
    /// The rect the editor was last drawn in, used when framing the view.
    last_screen: Rect,
}

impl Default for NodeEditor {
    fn default() -> Self {
        Self {
            state: EditorState::default(),
            style: EditorStyle::default(),
            id: None,
            scroll_mode: ScrollMode::default(),
            node_menu: Vec::new(),
            notes: HashMap::new(),
            shown_types: HashMap::new(),
            stubbed: HashSet::new(),
            legend: None,
            last_screen: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
        }
    }
}

impl NodeEditor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_style(style: EditorStyle) -> Self {
        Self {
            style,
            ..Self::default()
        }
    }

    /// The middle of what the editor is currently showing, in graph space.
    ///
    /// Useful for placing a node the user asked for from outside the canvas,
    /// where there is no cursor position to use.
    pub fn view_center(&self) -> egui::Pos2 {
        Viewport {
            screen: self.last_screen,
            pan: self.state.pan,
            zoom: self.state.zoom,
        }
        .visible_graph_rect()
        .center()
    }

    /// Step back one edit, as `Ctrl`+`Z` does. Returns whether the graph
    /// changed.
    pub fn undo<N: NodeData>(&mut self, graph: &mut Graph<N>) -> bool {
        let changed = self.state.history.undo(graph);
        self.after_restore(graph, changed)
    }

    /// Take back an undo, as `Ctrl`+`Shift`+`Z` does. Returns whether the
    /// graph changed.
    pub fn redo<N: NodeData>(&mut self, graph: &mut Graph<N>) -> bool {
        let changed = self.state.history.redo(graph);
        self.after_restore(graph, changed)
    }

    /// Make the change you are about to make to `graph` undoable.
    ///
    /// The editor records its own edits. Call this before one made from
    /// outside it — a node added from a palette, a selection grouped, the
    /// graph cleared — and `Ctrl`+`Z` will take that back too.
    pub fn checkpoint<N: NodeData>(&mut self, graph: &Graph<N>) {
        self.state.history.checkpoint(graph);
    }

    /// Forget every step undo and redo could take. For when the graph being
    /// shown is replaced by a different one, such as a file being loaded.
    pub fn clear_history(&mut self) {
        self.state.history.clear();
    }

    /// Drop selected nodes that an undo or redo took away.
    fn after_restore<N: NodeData>(&mut self, graph: &Graph<N>, changed: bool) -> bool {
        if changed {
            self.state.cancel_interaction();
            self.state.selection.retain(|id| graph.node(*id).is_some());
            if self.state.active.is_some_and(|id| graph.node(id).is_none()) {
                self.state.active = None;
            }
        }
        changed
    }

    /// Frame the whole graph in the view.
    ///
    /// Call this after loading or generating a graph. `screen` is the rect the
    /// editor is drawn in; if you do not have it yet, pass the panel's rect.
    pub fn fit_to_graph<N: NodeData>(
        &mut self,
        screen: Rect,
        graph: &Graph<N>,
        library: &NodeLibrary,
    ) {
        let style = &self.style;
        let rects: Vec<Rect> = graph
            .nodes()
            .map(|node| Rect::from_min_size(node.position, node_size(graph, library, node, style)))
            .collect();
        self.fit_rects(screen, &rects);
    }

    /// The type a socket is drawn as: its entry in `shown_types`, or the
    /// one it was declared with.
    fn shown_ty(&self, node: NodeId, socket: &geometry::SocketGeometry) -> DataTypeId {
        self.shown_types
            .get(&(SocketRef::new(node, socket.name.clone()), socket.kind))
            .copied()
            .unwrap_or(socket.ty)
    }

    /// The legend's size as last drawn, or `None` while it is hidden.
    pub fn legend_size(&self) -> Option<Vec2> {
        self.legend
    }

    /// Frame graph-space rectangles, keeping them off the legend: if the
    /// plain fit puts any under it, fit them beside it or above it instead,
    /// whichever leaves them larger.
    fn fit_rects(&mut self, screen: Rect, rects: &[Rect]) {
        let Some(bounds) = rects.iter().copied().reduce(Rect::union) else {
            return;
        };
        self.state.fit(screen, bounds, &self.style);
        let Some(legend) = self.legend else { return };
        let corner = legend_rect(screen, legend).expand(6.0);
        let covered = |state: &EditorState| {
            rects.iter().any(|rect| {
                let on_screen = Rect::from_min_max(
                    screen.min + (rect.min.to_vec2() + state.pan) * state.zoom,
                    screen.min + (rect.max.to_vec2() + state.pan) * state.zoom,
                );
                on_screen.intersects(corner)
            })
        };
        if !covered(&self.state) {
            return;
        }
        let mut beside = self.state.clone();
        let right_of = Rect::from_min_max(pos2(corner.right(), screen.top()), screen.max);
        beside.fit_in(screen, right_of, bounds, &self.style);
        let mut above = self.state.clone();
        let over = Rect::from_min_max(screen.min, pos2(screen.right(), corner.top()));
        above.fit_in(screen, over, bounds, &self.style);
        self.state = if beside.zoom >= above.zoom { beside } else { above };
    }

    /// Draw the editor, filling the available space.
    pub fn show<N: NodeData>(
        &mut self,
        ui: &mut Ui,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
    ) -> EditorResponse {
        let rect = ui.available_rect_before_wrap();
        self.show_in(ui, rect, library, graph)
    }

    /// Draw the editor in an explicit rectangle.
    pub fn show_in<N: NodeData>(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
    ) -> EditorResponse {
        let mut actions = Vec::new();
        let before = self.state.history.wants_before().then(|| graph.clone());
        self.last_screen = rect;

        let background = ui.allocate_rect(rect, Sense::click_and_drag());
        let base_id = ui.id().with("nodez");
        let editor_id = self.id.unwrap_or(base_id);

        self.handle_view_input(ui, &background, rect);

        let viewport = Viewport {
            screen: rect,
            pan: self.state.pan,
            zoom: self.state.zoom,
        };
        let zoom = viewport.zoom;
        let painter = ui.painter().clone().with_clip_rect(rect);

        draw::paint_grid(&painter, &viewport, &self.style);

        // Lay every node out first, so wires can be drawn behind them.
        let geoms: Vec<geometry::NodeGeometry> = graph
            .nodes_in_draw_order()
            .map(|node| geometry::node_geometry(graph, library, node, &self.style, &viewport))
            .collect();
        let visible: Vec<usize> = (0..geoms.len())
            .filter(|&i| geoms[i].rect.intersects(rect))
            .collect();

        let pointer = ui.input(|i| i.pointer.hover_pos());
        self.stubbed = self.stubbed_wires(graph, library, &geoms, pointer);
        let hovered_socket = pointer.and_then(|p| self.socket_at(&geoms, p, zoom));
        let hovered_wire = match (&pointer, &hovered_socket, &self.state.interaction) {
            (Some(p), None, Interaction::Idle) => self.wire_at(graph, &geoms, *p, &viewport),
            _ => None,
        };

        let mut ops: Vec<Op> = Vec::new();

        self.paint_wires(&painter, graph, library, &geoms, &viewport, hovered_wire);

        // Node bodies, their widgets and their sockets.
        let original_style = ui.style().clone();
        let widget_style =
            widgets::scaled_style(&widgets::node_widget_visuals(&self.style, &original_style), zoom);
        ui.set_style(widget_style);
        let mut changed = false;
        for &index in &visible {
            changed |= self.show_node(
                ui,
                &painter,
                base_id,
                graph,
                library,
                &geoms[index],
                &viewport,
                hovered_socket.as_ref(),
                &mut ops,
                &mut actions,
            );
        }
        ui.set_style(original_style);

        self.paint_stubs(&painter, graph, library, &geoms, zoom);
        self.paint_overlays(&painter, graph, library, &geoms, &viewport, hovered_socket.as_ref());
        self.legend = if self.style.show_legend {
            self.paint_legend(&painter, library, viewport.screen)
        } else {
            None
        };
        self.handle_background(
            &background,
            &geoms,
            &viewport,
            hovered_wire,
            &mut ops,
            &mut actions,
        );
        self.finish_link_drag(ui, hovered_socket.as_ref(), &viewport, &mut ops);
        self.handle_cut(ui, graph, &geoms, &viewport, &mut ops);
        self.handle_keyboard(ui, &background, graph, &viewport, &mut ops, &mut actions);
        self.run_grab(ui, graph, &mut actions);

        if let Some(menu_action) = self.show_menu(ui, editor_id, library) {
            ops.push(menu_action);
        }

        let (steps, ops): (Vec<Op>, Vec<Op>) =
            ops.into_iter().partition(|op| matches!(op, Op::Undo | Op::Redo));
        changed |= self.apply(ops, graph, library, &mut actions);

        if let Some(node) = self.state.raise.take() {
            graph.raise_node(node);
        }

        let moved = actions.iter().any(|a| matches!(a, EditorAction::NodesMoved(_)));
        let typing = ui
            .ctx()
            .text_edit_focused()
            .then(|| ui.memory(|m| m.focused()))
            .flatten()
            .map(|id| id.value());
        self.state.history.end_frame(
            before,
            history::Frame {
                edited: changed || moved,
                in_flight: matches!(
                    self.state.interaction,
                    Interaction::DragNodes { .. }
                        | Interaction::Grab { .. }
                        | Interaction::Resize { .. }
                ),
                pointer_down: ui.input(|i| i.pointer.any_down()),
                typing,
            },
        );
        for step in steps {
            changed |= match step {
                Op::Undo => self.undo(graph),
                _ => self.redo(graph),
            };
        }
        if !self.state.interaction.is_idle() {
            ui.ctx().request_repaint();
        }

        EditorResponse {
            response: background,
            changed,
            actions,
        }
    }

    // ------------------------------------------------------------- view

    fn handle_view_input(&mut self, ui: &Ui, background: &Response, rect: Rect) {
        let hovering = background.contains_pointer();

        // Middle-drag pans, wherever the pointer is, so nodes do not block it.
        if hovering || !self.state.interaction.is_idle() {
            let (middle_down, delta) =
                ui.input(|i| (i.pointer.middle_down(), i.pointer.delta()));
            if middle_down {
                self.state.pan += delta / self.state.zoom;
            }
        }

        if !hovering {
            return;
        }

        // egui has already done most of the interpreting for us: ctrl/cmd +
        // scroll and pinch both arrive as `zoom_delta`, with `smooth_scroll_delta`
        // zeroed so the two can never fight, and shift / alt have already been
        // applied as axis remapping on the scroll. What is left to decide is
        // what a *bare* scroll means, and that depends on the device.
        let (scroll, zoom_delta, modifiers, pointer, wheel_event) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
                i.events.iter().find_map(|event| match event {
                    egui::Event::MouseWheel {
                        unit, delta, phase, ..
                    } => Some((*unit, *delta, *phase)),
                    _ => None,
                }),
            )
        });
        if let Some((unit, delta, phase)) = wheel_event {
            self.state.scroll_is_trackpad = is_trackpad(unit, delta, phase);
        }

        let anchor = pointer.unwrap_or_else(|| rect.center());
        if (zoom_delta - 1.0).abs() > 1e-4 {
            self.zoom_about(rect, anchor, zoom_delta);
        }

        if scroll == Vec2::ZERO {
            return;
        }
        let pans = match self.scroll_mode {
            ScrollMode::Pan => true,
            ScrollMode::Zoom => false,
            ScrollMode::Auto => self.state.scroll_is_trackpad,
        };
        // An axis modifier always pans, whatever the mode: egui has moved the
        // delta onto that axis, so there would be nothing left to zoom with.
        if pans || modifiers.shift || modifiers.alt {
            self.state.pan += scroll / self.state.zoom;
        } else {
            // A bare wheel zooms, as in Blender's node editor.
            self.zoom_about(rect, anchor, (scroll.y * self.style.zoom_speed).exp());
        }
    }

    /// Scale the view by `factor`, keeping the graph point under `anchor` put.
    fn zoom_about(&mut self, rect: Rect, anchor: Pos2, factor: f32) {
        let before = Viewport {
            screen: rect,
            pan: self.state.pan,
            zoom: self.state.zoom,
        }
        .to_graph(anchor);
        self.state.zoom =
            (self.state.zoom * factor).clamp(self.style.min_zoom, self.style.max_zoom);
        self.state.pan = (anchor - rect.min) / self.state.zoom - before.to_vec2();
    }

    // -------------------------------------------------------------- wires

    fn paint_wires<N: NodeData>(
        &self,
        painter: &egui::Painter,
        graph: &Graph<N>,
        library: &NodeLibrary,
        geoms: &[geometry::NodeGeometry],
        viewport: &Viewport,
        hovered_wire: Option<ConnectionId>,
    ) {
        let zoom = viewport.zoom;
        for conn in graph.connections().filter(|c| !self.stubbed.contains(&c.id)) {
            let (Some(from), Some(to)) = (
                find_socket(geoms, &conn.from, SocketKind::Output),
                find_link_end(geoms, conn),
            ) else {
                continue;
            };
            let highlighted = hovered_wire == Some(conn.id);
            let waypoints = screen_waypoints(conn, viewport);
            draw::paint_wire(
                painter,
                from.center,
                to.center,
                &waypoints,
                library.types.color(self.shown_ty(conn.from.node, from)),
                library.types.color(self.shown_ty(conn.to.node, to)),
                &self.style,
                zoom,
                highlighted,
            );
        }
    }

    /// The wires to draw as stubs this frame: those the wiring makes stubs,
    /// unless one of their nodes is under the pointer.
    fn stubbed_wires<N: NodeData>(
        &self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        geoms: &[geometry::NodeGeometry],
        pointer: Option<Pos2>,
    ) -> HashSet<ConnectionId> {
        // The topmost node under the pointer; geoms are in draw order.
        let hovered = pointer.and_then(|p| geoms.iter().rev().find(|g| g.rect.contains(p)).map(|g| g.id));
        let mut stubs = super::arrange::stubbed(graph, library, &self.style);
        stubs.retain(|id| {
            graph
                .connection(*id)
                .is_some_and(|conn| hovered != Some(conn.from.node) && hovered != Some(conn.to.node))
        });
        stubs
    }

    /// The stubbed wires, over the nodes so a neighbor cannot hide a label.
    fn paint_stubs<N: NodeData>(
        &self,
        painter: &egui::Painter,
        graph: &Graph<N>,
        library: &NodeLibrary,
        geoms: &[geometry::NodeGeometry],
        zoom: f32,
    ) {
        // A source feeding several stubs labels its socket once.
        let mut labelled: HashSet<&SocketRef> = HashSet::new();
        for conn in graph.connections().filter(|c| self.stubbed.contains(&c.id)) {
            let (Some(from), Some(to)) = (
                find_socket(geoms, &conn.from, SocketKind::Output),
                find_link_end(geoms, conn),
            ) else {
                continue;
            };
            let label = self.notes.get(&conn.from).cloned().unwrap_or_else(|| {
                graph.node(conn.from.node).map(|n| n.title.clone()).unwrap_or_default()
            });
            let color = library.types.color(self.shown_ty(conn.from.node, from));
            if labelled.insert(&conn.from) {
                self.paint_stub(painter, from.center, 1.0, &label, color, zoom);
            }
            self.paint_stub(painter, to.center, -1.0, &label, color, zoom);
        }
    }

    /// One end of a stubbed wire: a short line out of the socket, `side` 1
    /// to the right of an output and -1 to the left of an input, ending in
    /// the label of what it carries.
    fn paint_stub(&self, painter: &egui::Painter, socket: Pos2, side: f32, label: &str, color: egui::Color32, zoom: f32) {
        let length = 14.0 * zoom;
        let end = socket + vec2(side * length, 0.0);
        painter.line_segment([socket, end], Stroke::new((self.style.wire_width * zoom).max(1.0), color));
        let font = FontId::proportional((self.style.body_font_size * 0.9 * zoom).max(4.0));
        let text = painter.layout_no_wrap(label.to_owned(), font, self.style.body_text);
        let pad = vec2(4.0, 1.0) * zoom;
        let size = text.size() + pad * 2.0;
        let min = if side > 0.0 { end } else { end - vec2(size.x, 0.0) };
        let pill = Rect::from_min_size(min - vec2(0.0, size.y / 2.0), size);
        painter.rect(pill, 3.0 * zoom, self.style.node_fill, Stroke::new(1.0, color), egui::StrokeKind::Inside);
        painter.galley(pill.min + pad, text, self.style.body_text);
    }

    /// The dragged wire, the box-select rectangle and the link-cut line all sit
    /// above the nodes.
    /// A key to the data types, in the canvas's lower-left corner: each one
    /// the library's sockets use, drawn as its socket, with its name. It
    /// keeps its size whatever the zoom.
    fn paint_legend(&self, painter: &egui::Painter, library: &NodeLibrary, screen: Rect) -> Option<Vec2> {
        let mut used: Vec<DataTypeId> = library
            .iter()
            .flat_map(|(_, t)| t.inputs.iter().chain(&t.outputs).map(|s| s.ty))
            .collect();
        used.sort_by_key(|id| id.index());
        used.dedup();
        if used.is_empty() {
            return None;
        }
        let font = FontId::proportional(self.style.body_font_size.max(11.0));
        let line = font.size + 6.0;
        let pad = 8.0;
        let swatch = 18.0;
        let widest = used
            .iter()
            .map(|&id| {
                let name = library.types.get(id).map_or("", |t| t.display()).to_owned();
                painter.layout_no_wrap(name, font.clone(), self.style.body_text).size().x
            })
            .fold(0.0, f32::max);
        let size = vec2(pad * 2.0 + swatch + widest, pad * 2.0 + line * used.len() as f32);
        let rect = legend_rect(screen, size);
        painter.rect(
            rect,
            6.0,
            self.style.node_fill,
            Stroke::new(1.0, self.style.node_outline),
            egui::StrokeKind::Inside,
        );
        for (i, &id) in used.iter().enumerate() {
            let y = rect.top() + pad + line * (i as f32 + 0.5);
            draw::paint_socket(
                painter,
                pos2(rect.left() + pad + swatch * 0.4, y),
                draw::SocketLook {
                    color: library.types.color(id),
                    shape: library.types.shape(id),
                    missing: false,
                },
                &self.style,
                1.0,
                SocketState::Normal,
            );
            let name = library.types.get(id).map_or("", |t| t.display());
            painter.text(
                pos2(rect.left() + pad + swatch, y),
                Align2::LEFT_CENTER,
                name,
                font.clone(),
                self.style.body_text,
            );
        }
        Some(size)
    }

    fn paint_overlays<N: NodeData>(
        &self,
        painter: &egui::Painter,
        graph: &Graph<N>,
        library: &NodeLibrary,
        geoms: &[geometry::NodeGeometry],
        viewport: &Viewport,
        hovered_socket: Option<&HoveredSocket>,
    ) {
        match &self.state.interaction {
            Interaction::DragLink {
                anchor,
                anchor_is_output,
                ty,
                cursor,
            } => {
                let kind = if *anchor_is_output {
                    SocketKind::Output
                } else {
                    SocketKind::Input
                };
                let Some(socket) = find_socket(geoms, anchor, kind) else {
                    return;
                };
                let anchor_color = library.types.color(*ty);
                let (target_color, valid) = match hovered_socket {
                    Some(target) => {
                        let ok = self
                            .link_would_connect(graph, library, anchor, *anchor_is_output, target)
                            .is_ok();
                        (
                            if ok {
                                library.types.color(target.ty)
                            } else {
                                self.style.wire_invalid
                            },
                            ok,
                        )
                    }
                    None => (self.style.wire_dragging, true),
                };
                let end = hovered_socket
                    .filter(|_| valid)
                    .map_or(*cursor, |s| s.center);
                let (a, b) = if *anchor_is_output {
                    (socket.center, end)
                } else {
                    (end, socket.center)
                };
                let (ca, cb) = if *anchor_is_output {
                    (anchor_color, target_color)
                } else {
                    (target_color, anchor_color)
                };
                draw::paint_wire(painter, a, b, &[], ca, cb, &self.style, viewport.zoom, false);
            }
            Interaction::BoxSelect { start, .. } => {
                let Some(cursor) = painter
                    .ctx()
                    .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))
                else {
                    return;
                };
                let rect = Rect::from_two_pos(*start, cursor);
                painter.rect_filled(rect, CornerRadius::ZERO, self.style.box_select_fill);
                painter.rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    Stroke::new(self.style.box_select_outline_width, self.style.box_select_outline),
                    StrokeKind::Middle,
                );
            }
            Interaction::CutLinks { start, cursor } => {
                painter.line_segment(
                    [*start, *cursor],
                    Stroke::new(1.5, self.style.wire_invalid),
                );
            }
            _ => {}
        }
    }

    // --------------------------------------------------------------- node

    #[allow(clippy::too_many_arguments)]
    fn show_node<N: NodeData>(
        &mut self,
        ui: &mut Ui,
        painter: &egui::Painter,
        base_id: Id,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        geom: &geometry::NodeGeometry,
        viewport: &Viewport,
        hovered_socket: Option<&HoveredSocket>,
        ops: &mut Vec<Op>,
        actions: &mut Vec<EditorAction>,
    ) -> bool {
        let zoom = viewport.zoom;
        let Some((title, template_id, collapsed, muted, comment)) = graph
            .node(geom.id)
            .map(|n| (n.title.clone(), n.template, n.collapsed, n.muted, n.comment.clone()))
        else {
            return false;
        };
        let Some(template) = library.get(template_id) else {
            return false;
        };
        let header_color = library.header_color(template);

        let node_id = base_id.with(("node", geom.id));
        let response = ui.interact(geom.rect, node_id, Sense::click_and_drag());

        draw::paint_node_chrome(
            painter,
            geom.rect,
            geom.header,
            header_color,
            &self.style,
            zoom,
            NodeChromeState {
                selected: self.state.is_selected(geom.id),
                active: self.state.active == Some(geom.id),
                muted,
                hovered: response.hovered(),
                missing: geom
                    .rows
                    .iter()
                    .any(|row| self.row_is_missing(template, row, muted)),
            },
        );

        // Header: collapse arrow, then the title (or its rename field).
        let arrow = Rect::from_min_size(
            geom.header.min + vec2(2.0 * zoom, 0.0),
            vec2(geom.header.height(), geom.header.height()),
        );
        draw::paint_collapse_arrow(painter, arrow, collapsed, self.style.header_text);
        let arrow_response = ui.interact(arrow, node_id.with("arrow"), Sense::click());
        if arrow_response.clicked() {
            ops.push(Op::ToggleCollapse(geom.id));
        }

        let title_rect = Rect::from_min_max(
            pos2(arrow.right() + 2.0 * zoom, geom.header.top()),
            pos2(geom.header.right() - 4.0 * zoom, geom.header.bottom()),
        );
        if self.state.renaming == Some(geom.id) {
            let edit = ui.put(
                title_rect,
                egui::TextEdit::singleline(&mut self.state.rename_buffer)
                    .font(FontId::proportional(
                        (self.style.header_font_size * zoom).max(4.0),
                    ))
                    .desired_width(title_rect.width()),
            );
            edit.request_focus();
            let commit = ui.input(|i| i.key_pressed(Key::Enter)) || edit.lost_focus();
            let cancel = ui.input(|i| i.key_pressed(Key::Escape));
            if cancel {
                self.state.renaming = None;
            } else if commit {
                ops.push(Op::Rename(geom.id, self.state.rename_buffer.clone()));
                self.state.renaming = None;
            }
        } else {
            draw::paint_clipped_text(
                painter,
                title_rect,
                pos2(title_rect.left(), title_rect.center().y),
                Align2::LEFT_CENTER,
                &title,
                FontId::proportional((self.style.header_font_size * zoom).max(4.0)),
                self.style.header_text,
            );
            if response.double_clicked() && geom.header.contains(response.interact_pointer_pos().unwrap_or_default())
            {
                self.state.renaming = Some(geom.id);
                self.state.rename_buffer = title.clone();
            }
        }

        self.show_comment(ui, painter, node_id, geom, &comment, zoom, ops);

        // Double-clicking the body asks to open what is inside. Nothing here
        // knows whether this node is a group; whoever holds the library does,
        // and says so by doing nothing if it is not.
        //
        // Not `Tab`, which is what Blender uses and what this wanted to be:
        // egui moves focus when it sees a Tab, before any widget is asked
        // about it, so a Tab pressed over the canvas is spent before the
        // canvas can hear it.
        if response.double_clicked()
            && !geom
                .header
                .contains(response.interact_pointer_pos().unwrap_or_default())
        {
            actions.push(EditorAction::EnterGroup(geom.id));
        }

        // Selection and dragging.
        let modifiers = ui.input(|i| i.modifiers);
        if response.clicked() {
            self.click_node(geom.id, modifiers, actions);
        }
        if response.drag_started_by(PointerButton::Primary) {
            if !self.state.is_selected(geom.id) {
                self.click_node(geom.id, modifiers, actions);
            }
            self.state.interaction = Interaction::DragNodes { moved: false };
        }
        if let Interaction::DragNodes { moved, .. } = &mut self.state.interaction
            && response.dragged_by(PointerButton::Primary)
        {
            let delta = response.drag_delta() / zoom;
            if delta != Vec2::ZERO {
                *moved = true;
                let selection: Vec<_> = self.state.selection.iter().copied().collect();
                for id in selection {
                    if let Some(node) = graph.node_mut(id) {
                        node.position += delta;
                    }
                }
            }
        }
        if response.drag_stopped()
            && let Interaction::DragNodes { moved } = self.state.interaction
        {
            if moved {
                actions.push(EditorAction::NodesMoved(
                    self.state.selection.iter().copied().collect(),
                ));
            }
            self.state.interaction = Interaction::Idle;
        }

        let is_group = library.is_group(template_id);
        self.node_context_menu(&response, geom.id, &comment, is_group, ops, actions);

        // Resize grip on the right edge.
        let grip = geom.resize_handle(5.0 * zoom);
        let grip_response = ui.interact(grip, node_id.with("resize"), Sense::drag());
        if grip_response.hovered() || matches!(self.state.interaction, Interaction::Resize { node, .. } if node == geom.id)
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if grip_response.drag_started() {
            let width = graph.node(geom.id).map_or(150.0, |n| n.width);
            self.state.interaction = Interaction::Resize {
                node: geom.id,
                start_width: width,
                start_x: grip_response.interact_pointer_pos().map_or(0.0, |p| p.x),
            };
        }
        if let Interaction::Resize {
            node,
            start_width,
            start_x,
        } = self.state.interaction
            && node == geom.id
            && grip_response.dragged()
            && let Some(p) = grip_response.interact_pointer_pos()
            && let Some(n) = graph.node_mut(node)
        {
            n.width = (start_width + (p.x - start_x) / zoom)
                .clamp(self.style.min_node_width, self.style.max_node_width);
        }
        if grip_response.drag_stopped() {
            if let Interaction::Resize { node, start_width, .. } = self.state.interaction
                && graph.node(node).is_some_and(|n| n.width != start_width)
            {
                self.state.history.mark_edited();
            }
            self.state.interaction = Interaction::Idle;
        }

        // One rail per multi-input, running behind its links and ending in a
        // short stub. The stub says there is room for another without drawing
        // a socket that is not there yet.
        struct Rail {
            index: usize,
            top: f32,
            last_linked: Option<f32>,
            free: f32,
            ty: crate::types::DataTypeId,
        }
        let mut rails: Vec<Rail> = Vec::new();
        for socket in geom.sockets.iter().filter(|s| s.slot.is_some()) {
            let rail = match rails.iter_mut().find(|rail| rail.index == socket.index) {
                Some(rail) => rail,
                None => {
                    rails.push(Rail {
                        index: socket.index,
                        top: socket.center.y,
                        last_linked: None,
                        free: socket.center.y,
                        ty: socket.ty,
                    });
                    rails.last_mut().expect("just pushed")
                }
            };
            rail.top = rail.top.min(socket.center.y);
            if socket.is_free_slot {
                rail.free = socket.center.y;
            } else {
                let y = socket.center.y;
                rail.last_linked = Some(rail.last_linked.unwrap_or(y).max(y));
            }
        }
        let stub = viewport.scale(self.style.multi_slot_height) * 0.5;
        for rail in &rails {
            let (top, bottom) = match rail.last_linked {
                // Stubs at both ends: there is room above the first link as
                // well as below the last, and dropping on a socket inserts
                // ahead of it.
                Some(last) => (rail.top - stub, last + stub),
                // Nothing wired yet: a lone stub marks the socket.
                None => (rail.free - stub * 0.5, rail.free + stub * 0.5),
            };
            draw::paint_multi_track(
                painter,
                geom.body.left(),
                top,
                bottom,
                library.types.color(rail.ty),
                &self.style,
                zoom,
            );
        }

        // Sockets are allocated before the body widgets so a widget wins in the
        // small region where their hit-boxes overlap.
        let mut changed = false;
        for socket in &geom.sockets {
            let radius = self.style.socket_radius * zoom + self.style.socket_grab_padding;
            // Bias the hit-box outwards, away from the node body.
            let bias = if socket.kind.is_input() { -0.3 } else { 0.3 } * radius;
            let hit = Rect::from_center_size(
                socket.center + vec2(bias, 0.0),
                Vec2::splat(radius * 2.0),
            );
            // The slot is part of the id: a multi-input draws several
            // attachment points that share a socket index.
            let salt = (
                "socket",
                geom.id,
                socket.kind.is_output(),
                socket.index,
                socket.slot,
            );
            let socket_response = ui.interact(hit, base_id.with(salt), Sense::click_and_drag());
            if socket_response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if socket_response.drag_started_by(PointerButton::Primary) {
                self.start_link_drag(graph, library, geom.id, socket, ops);
            }
            if socket_response.double_clicked() {
                ops.push(Op::DisconnectSocket(SocketRef::new(
                    geom.id,
                    socket.name.clone(),
                )));
            }

            let state = self.socket_state(graph, library, socket, geom.id, hovered_socket);
            if socket.is_free_slot {
                // Only worth drawing when a wire could land here.
                if state != draw::SocketState::Normal {
                    draw::paint_free_slot(
                        painter,
                        socket.center,
                        library.types.color(self.shown_ty(geom.id, socket)),
                        &self.style,
                        zoom,
                        state,
                    );
                }
            } else {
                draw::paint_socket(
                    painter,
                    socket.center,
                    draw::SocketLook {
                        color: library.types.color(self.shown_ty(geom.id, socket)),
                        shape: library.types.shape(self.shown_ty(geom.id, socket)),
                        missing: self.socket_is_missing(template, socket, muted),
                    },
                    &self.style,
                    zoom,
                    state,
                );
            }
            if socket_response.hovered() {
                let spec = if socket.kind.is_input() {
                    template.inputs.get(socket.index)
                } else {
                    template.outputs.get(socket.index)
                };
                if let Some(spec) = spec {
                    let shown = self.shown_ty(geom.id, socket);
                    let mut text = format!("{} \u{2014} {}", spec.display(), library.types.name(shown));
                    if shown != socket.ty {
                        let declared = library.types.get(socket.ty).map_or("", |t| t.display());
                        text.push_str(&format!(" (worked out; declared {declared})"));
                    }
                    if let Some(note) = self.notes.get(&SocketRef::new(geom.id, spec.name.clone())) {
                        text.push('\n');
                        text.push_str(note);
                    }
                    if !spec.description.is_empty() {
                        text.push('\n');
                        text.push_str(&spec.description);
                    }
                    socket_response.on_hover_text(text);
                }
            }
        }

        if geom.collapsed || zoom < self.style.detail_cutoff {
            // The body is not drawn, so hovering the node says what is in it.
            let on_socket = hovered_socket.is_some_and(|h| h.node == geom.id);
            if response.hovered() && !on_socket && self.state.interaction.is_idle() {
                let summary = self.summary(graph, template, geom.id, &title);
                response.clone().on_hover_text(summary);
            }
            return changed;
        }

        // Body rows: labels drawn by us, editors by egui.
        let label_font = FontId::proportional((self.style.body_font_size * zoom).max(4.0));
        for row in &geom.rows {
            match row.kind {
                RowKind::Output(index) => {
                    let Some(spec) = template.outputs.get(index) else {
                        continue;
                    };
                    draw::paint_clipped_text(
                        painter,
                        row.rect,
                        pos2(row.rect.right(), row.rect.center().y),
                        Align2::RIGHT_CENTER,
                        spec.display(),
                        label_font.clone(),
                        self.style.body_text,
                    );
                }
                RowKind::Input(index) => {
                    let Some(spec) = template.inputs.get(index) else {
                        continue;
                    };
                    if row.linked || spec.multi || spec.widget == Widget::None {
                        let y = if spec.multi {
                            row.rect.top() + self.style.multi_slot_height * zoom * 0.5
                        } else {
                            row.rect.center().y
                        };
                        // The outline says which node; this says which input.
                        let color = if self.row_is_missing(template, row, muted) {
                            self.style.missing_input
                        } else {
                            self.style.body_text
                        };
                        draw::paint_clipped_text(
                            painter,
                            row.rect,
                            pos2(row.rect.left(), y),
                            Align2::LEFT_CENTER,
                            spec.display(),
                            label_font.clone(),
                            color,
                        );
                        // A wired input has no value box; its note says what
                        // the value is instead.
                        if row.linked
                            && let Some(note) =
                                self.notes.get(&SocketRef::new(geom.id, spec.name.clone()))
                        {
                            ui.interact(row.rect, ui.id().with(("note", geom.id, index)), Sense::hover())
                                .on_hover_text(note);
                        }
                        continue;
                    }
                    let mut value = graph
                        .node(geom.id)
                        .and_then(|n| n.input_value(&spec.name))
                        .map(std::borrow::Cow::into_owned)
                        .unwrap_or_else(|| spec.default.clone());
                    let (widget_rect, labelled) = self.split_row(
                        painter,
                        row.rect,
                        spec.display(),
                        &spec.widget,
                        &label_font,
                        true,
                    );
                    if widgets::value_widget(
                        ui,
                        widget_rect,
                        ("in", geom.id, index),
                        &spec.widget,
                        &mut value,
                        if labelled { "" } else { spec.display() },
                        &tip(spec.display(), &spec.description),
                        &self.style,
                        zoom,
                    ) {
                        if let Some(node) = graph.node_mut(geom.id) {
                            node.set_input_value(&spec.name, value);
                        }
                        actions.push(EditorAction::InputChanged {
                            node: geom.id,
                            socket: spec.name.clone(),
                        });
                        changed = true;
                    }
                }
                RowKind::Param(index) => {
                    let Some(spec) = template.params.get(index) else {
                        continue;
                    };
                    let mut value = graph
                        .node(geom.id)
                        .and_then(|n| n.param(&spec.name))
                        .map(std::borrow::Cow::into_owned)
                        .unwrap_or_else(|| spec.default.clone());
                    let (widget_rect, labelled) = self.split_row(
                        painter,
                        row.rect,
                        spec.display(),
                        &spec.widget,
                        &label_font,
                        spec.show_label,
                    );
                    if widgets::value_widget(
                        ui,
                        widget_rect,
                        ("param", geom.id, index),
                        &spec.widget,
                        &mut value,
                        if labelled { "" } else { spec.display() },
                        &tip(spec.display(), &spec.description),
                        &self.style,
                        zoom,
                    ) {
                        if let Some(node) = graph.node_mut(geom.id) {
                            node.set_param(&spec.name, value);
                        }
                        actions.push(EditorAction::ParamChanged {
                            node: geom.id,
                            param: spec.name.clone(),
                        });
                        changed = true;
                    }
                }
            }
        }

        changed
    }

    /// Draw a row's label where the widget does not draw its own, and return
    /// the rect left for the widget, and whether the label was drawn.
    fn split_row(
        &self,
        painter: &egui::Painter,
        row: Rect,
        label: &str,
        widget: &Widget,
        font: &FontId,
        show_label: bool,
    ) -> (Rect, bool) {
        // A filled-in text field would hide a label kept as its hint, so only
        // a multi-line one, which needs the width, labels itself.
        let self_labeling = matches!(
            widget,
            Widget::Checkbox
                | Widget::Text { multiline: true, .. }
                | Widget::Vec2 { .. }
                | Widget::Vec3 { .. }
        );
        if !show_label || self_labeling {
            return (row, false);
        }
        let label_width = (row.width() * 0.45).min(90.0);
        draw::paint_clipped_text(
            painter,
            Rect::from_min_max(row.min, pos2(row.left() + label_width, row.bottom())),
            pos2(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            self.style.body_text,
        );
        (Rect::from_min_max(pos2(row.left() + label_width + 2.0, row.top()), row.max), true)
    }

    /// The "Align" submenu. Greyed out until two nodes are selected, since
    /// lining a single node up with itself does nothing.
    fn align_menu(&self, ui: &mut Ui, ops: &mut Vec<Op>) {
        use crate::layout::{Align, Axis, Spacing};

        let enabled = self.state.selection.len() > 1;
        ui.add_enabled_ui(enabled, |ui| {
            ui.menu_button("Align", |ui| {
                for (label, to) in [
                    ("Left", Align::Left),
                    ("Center", Align::CenterX),
                    ("Right", Align::Right),
                ] {
                    if ui.button(label).clicked() {
                        ops.push(Op::AlignSelected(to));
                        ui.close();
                    }
                }
                ui.separator();
                for (label, to) in [
                    ("Top", Align::Top),
                    ("Middle", Align::CenterY),
                    ("Bottom", Align::Bottom),
                ] {
                    if ui.button(label).clicked() {
                        ops.push(Op::AlignSelected(to));
                        ui.close();
                    }
                }
                ui.separator();
                // Even spacing needs a node between the two it pins.
                ui.add_enabled_ui(self.state.selection.len() > 2, |ui| {
                    for (label, axis) in
                        [("Space across", Axis::X), ("Space down", Axis::Y)]
                    {
                        if ui.button(label).clicked() {
                            ops.push(Op::DistributeSelected(axis, Spacing::Even));
                            ui.close();
                        }
                    }
                });
                ui.separator();
                let options = crate::layout::LayoutOptions::default();
                for (label, axis, gap) in [
                    ("Stack across", Axis::X, options.column_gap),
                    ("Stack down", Axis::Y, options.row_gap),
                ] {
                    if ui.button(label).clicked() {
                        ops.push(Op::DistributeSelected(axis, Spacing::Fixed(gap)));
                        ui.close();
                    }
                }
            });
        });
    }

    /// The node's comment, under it, or the box it is being edited in.
    /// Lines starting with ⚠ are warnings, and drawn as such.
    #[allow(clippy::too_many_arguments)]
    fn show_comment(
        &mut self,
        ui: &mut Ui,
        painter: &egui::Painter,
        node_id: Id,
        geom: &geometry::NodeGeometry,
        comment: &str,
        zoom: f32,
        ops: &mut Vec<Op>,
    ) {
        let size = self.style.body_font_size * zoom;
        let top = geom.rect.bottom() + geometry::COMMENT_GAP * zoom;
        let width = geom.rect.width();
        if self.state.commenting == Some(geom.id) {
            let rect = Rect::from_min_size(pos2(geom.rect.left(), top), vec2(width, size * 1.3 * 4.0 + 8.0));
            let edit = ui.put(
                rect,
                egui::TextEdit::multiline(&mut self.state.comment_buffer)
                    .font(FontId::proportional(size.max(6.0)))
                    .hint_text("Comment (Ctrl+Enter)")
                    .desired_width(width),
            );
            // Once, so a click elsewhere can take the focus and finish.
            if std::mem::take(&mut self.state.comment_focus) {
                edit.request_focus();
            }
            // By the event's own modifiers: Ctrl can be let go of within the
            // same frame, and then the frame's say it is up.
            let (done, cancel) = ui.input(|i| {
                let done = i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.command)
                });
                (done, i.key_pressed(Key::Escape))
            });
            if cancel {
                self.state.commenting = None;
            } else if done || edit.lost_focus() {
                ops.push(Op::SetComment(geom.id, self.state.comment_buffer.clone()));
                self.state.commenting = None;
            }
            return;
        }
        // Too small to read, it would only be a smudge.
        if comment.trim().is_empty() || size < 4.0 {
            return;
        }
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        let plain = self.style.body_text.gamma_multiply(0.75);
        for (i, line) in comment.trim_end().lines().enumerate() {
            let color = if line.trim_start().starts_with('⚠') { WARNING } else { plain };
            let text = if i == 0 { line.to_owned() } else { format!("\n{line}") };
            job.append(&text, 0.0, egui::TextFormat::simple(FontId::proportional(size), color));
        }
        let galley = painter.layout_job(job);
        let rect = Rect::from_min_size(pos2(geom.rect.left(), top), galley.size());
        painter.galley(rect.min, galley, plain);
        if ui.interact(rect, node_id.with("comment"), Sense::click()).double_clicked() {
            self.state.commenting = Some(geom.id);
            self.state.comment_buffer = comment.to_owned();
            self.state.comment_focus = true;
        }
    }

    fn node_context_menu(
        &mut self,
        response: &Response,
        node: NodeId,
        comment: &str,
        is_group: bool,
        ops: &mut Vec<Op>,
        actions: &mut Vec<EditorAction>,
    ) {
        response.context_menu(|ui| {
            if ui.button("Rename\u{2026}").clicked() {
                self.state.renaming = Some(node);
                self.state.rename_buffer.clear();
                ui.close();
            }
            if ui.button("Comment…").clicked() {
                self.state.commenting = Some(node);
                self.state.comment_buffer = comment.to_owned();
                self.state.comment_focus = true;
                ui.close();
            }
            if ui.button("Duplicate").clicked() {
                ops.push(Op::Duplicate);
                ui.close();
            }
            if is_group && ui.button("Ungroup").clicked() {
                ops.push(Op::Ungroup(vec![node]));
                ui.close();
            }
            if ui.button("Collapse / Expand").clicked() {
                ops.push(Op::ToggleCollapse(node));
                ui.close();
            }
            if ui.button("Mute / Unmute").clicked() {
                ops.push(Op::ToggleMute(node));
                ui.close();
            }
            self.align_menu(ui, ops);
            ui.separator();
            if ui.button("Disconnect all").clicked() {
                ops.push(Op::DisconnectNode(node));
                ui.close();
            }
            if ui.button("Delete").clicked() {
                ops.push(Op::DeleteSelected);
                ui.close();
            }
            if !self.node_menu.is_empty() {
                ui.separator();
            }
            for item in &self.node_menu {
                if ui.button(item).clicked() {
                    actions.push(EditorAction::NodeMenu {
                        node,
                        item: item.clone(),
                    });
                    ui.close();
                }
            }
        });
    }

    fn click_node(&mut self, node: NodeId, modifiers: Modifiers, actions: &mut Vec<EditorAction>) {
        if modifiers.shift || modifiers.ctrl || modifiers.command {
            if !self.state.selection.insert(node) {
                self.state.selection.remove(&node);
            }
        } else {
            self.state.selection.clear();
            self.state.selection.insert(node);
        }
        self.state.active = Some(node);
        self.state.raise = Some(node);
        actions.push(EditorAction::SelectionChanged);
    }

    // ------------------------------------------------------------- sockets

    fn socket_at(
        &self,
        geoms: &[geometry::NodeGeometry],
        pointer: Pos2,
        zoom: f32,
    ) -> Option<HoveredSocket> {
        let radius = self.style.socket_radius * zoom + self.style.socket_grab_padding;
        let mut best: Option<(f32, HoveredSocket)> = None;
        for geom in geoms.iter().rev() {
            for socket in &geom.sockets {
                let distance = (socket.center - pointer).length();
                if distance > radius {
                    continue;
                }
                if best.as_ref().is_none_or(|(d, _)| distance < *d) {
                    best = Some((
                        distance,
                        HoveredSocket {
                            node: geom.id,
                            kind: socket.kind,
                            name: socket.name.clone(),
                            ty: socket.ty,
                            center: socket.center,
                            slot: socket.slot,
                        },
                    ));
                }
            }
        }
        best.map(|(_, s)| s)
    }

    /// The wire nearest the pointer, within a few points of it.
    fn wire_at<N: NodeData>(
        &self,
        graph: &Graph<N>,
        geoms: &[geometry::NodeGeometry],
        pointer: Pos2,
        viewport: &Viewport,
    ) -> Option<ConnectionId> {
        let zoom = viewport.zoom;
        let threshold = (self.style.wire_width * zoom).max(2.0) + 3.0;
        let mut best: Option<(f32, ConnectionId)> = None;
        for conn in graph.connections().filter(|c| !self.stubbed.contains(&c.id)) {
            let (Some(from), Some(to)) = (
                find_socket(geoms, &conn.from, SocketKind::Output),
                find_link_end(geoms, conn),
            ) else {
                continue;
            };
            let path = geometry::wire_path(
                from.center,
                to.center,
                &screen_waypoints(conn, viewport),
                &self.style,
                zoom,
            );
            let distance = path
                .iter()
                .map(|points| geometry::distance_to_bezier(points, pointer, 32))
                .fold(f32::INFINITY, f32::min);
            if distance <= threshold && best.as_ref().is_none_or(|(d, _)| distance < *d) {
                best = Some((distance, conn.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Whether an input still has to be wired.
    ///
    /// Read off the geometry, which already asked the graph what is linked,
    /// and off the schema, which already says what may be left alone. Nothing
    /// is looked up again and nothing new is declared.
    /// A node's title and the values in its body, one per line, for a node
    /// drawn too small or collapsed to show them.
    fn summary<N: NodeData>(
        &self,
        graph: &Graph<N>,
        template: &NodeTemplate,
        node: NodeId,
        title: &str,
    ) -> String {
        let mut lines = vec![title.to_owned()];
        let Some(data) = graph.node(node) else {
            return title.to_owned();
        };
        for spec in &template.params {
            let value = data.param(&spec.name).map_or_else(|| spec.default.clone(), |v| v.into_owned());
            lines.push(format!("{}: {value}", spec.display()));
        }
        for spec in &template.inputs {
            let socket = SocketRef::new(node, spec.name.clone());
            let wired = graph.connections().any(|c| c.to == socket);
            let line = match (wired, self.notes.get(&socket)) {
                (true, Some(note)) => format!("{}: {note}", spec.display()),
                (true, None) => continue,
                (false, _) if spec.multi || spec.widget == Widget::None => continue,
                (false, _) => {
                    let value =
                        data.input_value(&spec.name).map_or_else(|| spec.default.clone(), |v| v.into_owned());
                    format!("{}: {value}", spec.display())
                }
            };
            lines.push(line);
        }
        lines.join("\n")
    }

    fn row_is_missing(&self, template: &NodeTemplate, row: &RowGeometry, muted: bool) -> bool {
        let RowKind::Input(index) = row.kind else {
            return false;
        };
        self.style.show_missing_inputs
            && !muted
            && !row.linked
            && template.inputs.get(index).is_some_and(SocketSpec::required)
    }

    /// The same question for the socket the row belongs to.
    fn socket_is_missing(
        &self,
        template: &NodeTemplate,
        socket: &SocketGeometry,
        muted: bool,
    ) -> bool {
        self.style.show_missing_inputs
            && !muted
            && socket.kind.is_input()
            && !socket.linked
            && template
                .inputs
                .get(socket.index)
                .is_some_and(SocketSpec::required)
    }

    fn socket_state<N: NodeData>(
        &self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        socket: &geometry::SocketGeometry,
        node: NodeId,
        hovered: Option<&HoveredSocket>,
    ) -> SocketState {
        let is_hovered = hovered
            .is_some_and(|h| h.node == node && h.kind == socket.kind && h.name == socket.name);
        match &self.state.interaction {
            Interaction::DragLink {
                anchor,
                anchor_is_output,
                ty,
                ..
            } => {
                if anchor.node == node && anchor.socket == socket.name {
                    return SocketState::Candidate;
                }
                let compatible = if *anchor_is_output {
                    socket.kind.is_input()
                        && node != anchor.node
                        && library.types.compatible(*ty, socket.ty)
                        && !graph.reaches(node, anchor.node)
                } else {
                    socket.kind.is_output()
                        && node != anchor.node
                        && library.types.compatible(socket.ty, *ty)
                        && !graph.reaches(anchor.node, node)
                };
                if compatible {
                    SocketState::Candidate
                } else {
                    SocketState::Rejected
                }
            }
            _ if is_hovered => SocketState::Hovered,
            _ => SocketState::Normal,
        }
    }

    fn start_link_drag<N: NodeData>(
        &mut self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        node: NodeId,
        socket: &geometry::SocketGeometry,
        ops: &mut Vec<Op>,
    ) {
        // Dragging off a wired input picks the wire up rather than starting a
        // second one, matching Blender.
        let existing = socket.kind.is_input().then(|| match socket.slot {
            Some(slot) => graph
                .links_into(node, &socket.name)
                .find(|c| c.order == slot),
            None => graph.link_into(node, &socket.name),
        });
        if let Some(Some(conn)) = existing {
            let ty = graph
                .node(conn.from.node)
                .and_then(|n| library.get(n.template))
                .and_then(|t| t.output_spec(&conn.from.socket))
                .map_or(socket.ty, |s| s.ty);
            ops.push(Op::Disconnect(conn.id));
            self.state.interaction = Interaction::DragLink {
                anchor: conn.from.clone(),
                anchor_is_output: true,
                ty,
                cursor: socket.center,
            };
            return;
        }
        self.state.interaction = Interaction::DragLink {
            anchor: SocketRef::new(node, socket.name.clone()),
            anchor_is_output: socket.kind.is_output(),
            ty: socket.ty,
            cursor: socket.center,
        };
    }

    /// Whether the wire in flight could land on `target`.
    fn link_would_connect<N: NodeData>(
        &self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        anchor: &SocketRef,
        anchor_is_output: bool,
        target: &HoveredSocket,
    ) -> Result<(SocketRef, SocketRef), ConnectError> {
        let (from, to) = if anchor_is_output {
            if !target.kind.is_input() {
                return Err(ConnectError::SelfLink);
            }
            (
                anchor.clone(),
                SocketRef::new(target.node, target.name.clone()),
            )
        } else {
            if !target.kind.is_output() {
                return Err(ConnectError::SelfLink);
            }
            (
                SocketRef::new(target.node, target.name.clone()),
                anchor.clone(),
            )
        };
        match graph.can_connect(library, &from, &to) {
            Ok(()) | Err(ConnectError::AlreadyConnected) => Ok((from, to)),
            Err(e) => Err(e),
        }
    }

    fn finish_link_drag(
        &mut self,
        ui: &Ui,
        hovered: Option<&HoveredSocket>,
        viewport: &Viewport,
        ops: &mut Vec<Op>,
    ) {
        let Interaction::DragLink {
            anchor,
            anchor_is_output,
            ty,
            cursor,
        } = &mut self.state.interaction
        else {
            return;
        };
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            *cursor = p;
        }
        let released = ui.input(|i| i.pointer.any_released() || !i.pointer.primary_down());
        if !released {
            return;
        }

        let anchor = anchor.clone();
        let anchor_is_output = *anchor_is_output;
        let ty = *ty;
        let cursor = *cursor;
        self.state.interaction = Interaction::Idle;

        match hovered {
            Some(target) => ops.push(Op::ConnectFromDrag {
                anchor,
                anchor_is_output,
                target_node: target.node,
                target_socket: target.name.clone(),
                target_is_output: target.kind.is_output(),
                target_slot: target.slot,
            }),
            // Dropping in empty space opens the search menu, filtered to nodes
            // that can take the wire — Blender's link-drag search.
            None => {
                self.state.menu = Some(MenuState::new(
                    cursor,
                    viewport.to_graph(cursor),
                    Some(LinkFilter {
                        anchor,
                        anchor_is_output,
                        ty,
                    }),
                ));
            }
        }
    }

    // -------------------------------------------------------- background

    /// The background response carries its own `Context`, so this does not need
    /// the `Ui`.
    fn handle_background(
        &mut self,
        background: &Response,
        geoms: &[geometry::NodeGeometry],
        viewport: &Viewport,
        hovered_wire: Option<ConnectionId>,
        ops: &mut Vec<Op>,
        actions: &mut Vec<EditorAction>,
    ) {
        let modifiers = background.ctx.input(|i| i.modifiers);

        // Double-clicking a noodle severs it.
        if let Some(id) = hovered_wire {
            background.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            if background.double_clicked() {
                ops.push(Op::Disconnect(id));
                return;
            }
        }

        if background.drag_started_by(PointerButton::Primary)
            && self.state.interaction.is_idle()
            && let Some(start) = background
                .ctx
                .input(|i| i.pointer.press_origin())
                .or_else(|| background.interact_pointer_pos())
        {
            self.state.interaction = if modifiers.ctrl || modifiers.command {
                Interaction::CutLinks {
                    start,
                    cursor: start,
                }
            } else {
                Interaction::BoxSelect {
                    start,
                    additive: modifiers.shift,
                }
            };
        }

        if let Interaction::BoxSelect { start, additive } = self.state.interaction
            && (background.drag_stopped() || background.ctx.input(|i| !i.pointer.primary_down()))
        {
            let cursor = background
                .ctx
                .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))
                .unwrap_or(start);
            let rect = Rect::from_two_pos(start, cursor);
            if !additive {
                self.state.selection.clear();
            }
            for geom in geoms {
                if rect.intersects(geom.rect) {
                    self.state.selection.insert(geom.id);
                }
            }
            // Keep an active node so the host app has something to inspect.
            if !self.state.selection.contains(&self.state.active.unwrap_or(NodeId(u64::MAX))) {
                self.state.active = self.state.selection.iter().copied().min();
            }
            self.state.interaction = Interaction::Idle;
            actions.push(EditorAction::SelectionChanged);
        }

        if background.clicked() && self.state.interaction.is_idle() && !modifiers.shift {
            self.state.clear_selection();
            actions.push(EditorAction::SelectionChanged);
        }

        if background.secondary_clicked()
            && let Some(pos) = background.interact_pointer_pos()
        {
            self.state.menu = Some(MenuState::new(pos, viewport.to_graph(pos), None));
        }
    }

    fn handle_cut<N: NodeData>(
        &mut self,
        ui: &Ui,
        graph: &Graph<N>,
        geoms: &[geometry::NodeGeometry],
        viewport: &Viewport,
        ops: &mut Vec<Op>,
    ) {
        let Interaction::CutLinks { start, cursor } = &mut self.state.interaction else {
            return;
        };
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            *cursor = p;
        }
        if ui.input(|i| i.pointer.primary_down()) {
            return;
        }

        let (start, end) = (*start, *cursor);
        self.state.interaction = Interaction::Idle;
        for conn in graph.connections().filter(|c| !self.stubbed.contains(&c.id)) {
            let (Some(from), Some(to)) = (
                find_socket(geoms, &conn.from, SocketKind::Output),
                find_link_end(geoms, conn),
            ) else {
                continue;
            };
            let path = geometry::wire_path(
                from.center,
                to.center,
                &screen_waypoints(conn, viewport),
                &self.style,
                viewport.zoom,
            );
            if path
                .iter()
                .any(|points| cut_crosses_bezier(points, start, end))
            {
                ops.push(Op::Disconnect(conn.id));
            }
        }
    }

    // -------------------------------------------------------- keyboard

    fn handle_keyboard<N: NodeData>(
        &mut self,
        ui: &Ui,
        background: &Response,
        graph: &Graph<N>,
        viewport: &Viewport,
        ops: &mut Vec<Op>,
        actions: &mut Vec<EditorAction>,
    ) {
        if self.state.menu.is_some()
            || (!background.contains_pointer() && !background.has_focus())
        {
            return;
        }

        // Modifiers are read from each key event rather than from the
        // end-of-frame state: a quick `Shift+A` can release shift in the same
        // frame, which would otherwise look like a bare `A`.
        let presses: Vec<(Key, Modifiers)> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });

        // Undo and redo work while a value widget has focus, which it keeps
        // after being clicked, but not while a text field does: that field
        // has an undo of its own, for the text in it.
        if !ui.ctx().text_edit_focused() && self.state.interaction.is_idle() {
            for (key, modifiers) in &presses {
                match key {
                    Key::Z if modifiers.command && modifiers.shift => ops.push(Op::Redo),
                    Key::Z if modifiers.command => ops.push(Op::Undo),
                    Key::Y if modifiers.command => ops.push(Op::Redo),
                    _ => {}
                }
            }
        }
        // Never steal any other key from a focused widget.
        if ui.memory(|m| m.focused()).is_some() {
            return;
        }

        let pointer = ui.input(|i| i.pointer.hover_pos());

        for (key, modifiers) in presses {
            match key {
                Key::A if modifiers.shift => {
                    let pos = pointer.unwrap_or_else(|| viewport.screen.center());
                    self.state.menu = Some(MenuState::new(pos, viewport.to_graph(pos), None));
                }
                Key::A if modifiers.alt => self.state.clear_selection(),
                Key::A => self.state.selection = graph.node_ids().collect(),
                Key::D if modifiers.shift => ops.push(Op::Duplicate),
                Key::G if modifiers.command => {
                    let mut chosen: Vec<NodeId> = self.state.selection.iter().copied().collect();
                    chosen.sort_unstable();
                    if !chosen.is_empty() {
                        actions.push(EditorAction::GroupSelection(chosen));
                    }
                }
                Key::G if modifiers.alt => {
                    let mut chosen: Vec<NodeId> = self.state.selection.iter().copied().collect();
                    chosen.sort_unstable();
                    ops.push(Op::Ungroup(chosen));
                }
                Key::G if self.state.interaction.is_idle() => {
                    if let Some(p) = pointer {
                        let origins = self.selection_positions(graph);
                        if !origins.is_empty() {
                            self.state.interaction = Interaction::Grab { start: p, origins };
                        }
                    }
                }
                Key::H => ops.push(Op::ToggleCollapseSelected),
                Key::M => ops.push(Op::ToggleMuteSelected),
                Key::X | Key::Delete => ops.push(Op::DeleteSelected),
                Key::Home => ops.push(Op::FrameAll),
                Key::Period => ops.push(Op::FrameSelected),
                Key::Escape => {
                    if let Interaction::Grab { origins, .. } = &self.state.interaction {
                        ops.push(Op::RestorePositions(origins.clone()));
                    }
                    // With nothing in flight to cancel, Escape is the way
                    // back out of a group.
                    if self.state.interaction.is_idle() {
                        actions.push(EditorAction::LeaveGroup);
                    }
                    self.state.cancel_interaction();
                }
                _ => {}
            }
        }
    }

    /// Modal `G`: the selection follows the pointer until a click confirms.
    fn run_grab<N: NodeData>(
        &mut self,
        ui: &Ui,
        graph: &mut Graph<N>,
        actions: &mut Vec<EditorAction>,
    ) {
        let Interaction::Grab { start, origins } = &self.state.interaction else {
            return;
        };
        let Some(cursor) = ui.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let delta = (cursor - *start) / self.state.zoom;
        for (id, origin) in origins {
            if let Some(node) = graph.node_mut(*id) {
                node.position = *origin + delta;
            }
        }
        let (confirm, cancel) = ui.input(|i| {
            (
                i.pointer.button_clicked(PointerButton::Primary) || i.key_pressed(Key::Enter),
                i.pointer.button_clicked(PointerButton::Secondary),
            )
        });
        if cancel {
            for (id, origin) in origins {
                if let Some(node) = graph.node_mut(*id) {
                    node.position = *origin;
                }
            }
            self.state.interaction = Interaction::Idle;
        } else if confirm {
            actions.push(EditorAction::NodesMoved(
                origins.iter().map(|(id, _)| *id).collect(),
            ));
            self.state.interaction = Interaction::Idle;
        }
    }

    // ------------------------------------------------------------ menu

    fn show_menu(
        &mut self,
        ui: &Ui,
        editor_id: Id,
        library: &NodeLibrary,
    ) -> Option<Op> {
        let state = self.state.menu.as_mut()?;
        let outcome = menu::show_menu(ui.ctx(), editor_id.with("add-menu"), state, library);
        let graph_pos = state.graph_pos;
        let link = state.link.clone();
        if outcome.close {
            self.state.menu = None;
        }
        outcome.picked.map(|template| Op::AddNode {
            template,
            position: graph_pos,
            link,
        })
    }

    // ------------------------------------------------------------- ops

    /// Where every selected node currently sits.
    fn selection_positions<N: NodeData>(&self, graph: &Graph<N>) -> Vec<(NodeId, Pos2)> {
        self.state
            .selection
            .iter()
            .filter_map(|id| graph.node(*id).map(|n| (n.id, n.position)))
            .collect()
    }

    fn apply<N: NodeData>(
        &mut self,
        ops: Vec<Op>,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        actions: &mut Vec<EditorAction>,
    ) -> bool {
        let mut changed = false;
        for op in ops {
            changed |= self.apply_one(op, graph, library, actions);
        }
        changed
    }

    fn apply_one<N: NodeData>(
        &mut self,
        op: Op,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        actions: &mut Vec<EditorAction>,
    ) -> bool {
        match op {
            Op::Disconnect(id) => {
                if let Some(conn) = graph.disconnect(id) {
                    actions.push(EditorAction::Disconnected(conn));
                    return true;
                }
                false
            }
            Op::DisconnectSocket(socket) => {
                let removed = graph.disconnect_socket(&socket);
                let any = !removed.is_empty();
                actions.extend(removed.into_iter().map(EditorAction::Disconnected));
                any
            }
            Op::DisconnectNode(node) => {
                let removed = graph.disconnect_node(node);
                let any = !removed.is_empty();
                actions.extend(removed.into_iter().map(EditorAction::Disconnected));
                any
            }
            Op::ConnectFromDrag {
                anchor,
                anchor_is_output,
                target_node,
                target_socket,
                target_is_output,
                target_slot,
            } => {
                if anchor_is_output == target_is_output {
                    actions.push(EditorAction::ConnectionRejected(ConnectError::SelfLink));
                    return false;
                }
                let (from, to) = if anchor_is_output {
                    (anchor, SocketRef::new(target_node, target_socket))
                } else {
                    (SocketRef::new(target_node, target_socket), anchor)
                };
                let result = match target_slot {
                    // Dropping on a particular slot says where in the order it
                    // belongs, not merely that it belongs.
                    Some(slot) if anchor_is_output => {
                        graph.connect_at(library, from, to, slot)
                    }
                    _ => graph.connect(library, from, to),
                };
                match result {
                    Ok(id) => {
                        actions.push(EditorAction::Connected(id));
                        true
                    }
                    Err(ConnectError::AlreadyConnected) => false,
                    Err(e) => {
                        actions.push(EditorAction::ConnectionRejected(e));
                        false
                    }
                }
            }
            Op::AddNode {
                template,
                position,
                link,
            } => {
                let id = graph.add_node(library, template, position);
                // Center the new node on the click, like Blender's add menu,
                // then step it clear of anything already there.
                if let Some(node) = graph.node_mut(id) {
                    let offset = vec2(node.width * 0.5, 0.0);
                    node.position -= offset;
                }
                let placed = graph.node(id).map(|node| {
                    (
                        node.position,
                        geometry::node_size(graph, library, node, &self.style),
                    )
                });
                if let Some((preferred, size)) = placed {
                    let free = geometry::free_position(
                        graph,
                        library,
                        &self.style,
                        size,
                        preferred,
                        Some(id),
                    );
                    if let Some(node) = graph.node_mut(id) {
                        node.position = free;
                    }
                }
                actions.push(EditorAction::NodeAdded(id));
                self.state.select_only(id);
                self.state.raise = Some(id);
                if let Some(link) = link {
                    self.auto_connect(graph, library, id, &link, actions);
                }
                true
            }
            Op::DeleteSelected => {
                let ids: Vec<_> = self.state.selection.iter().copied().collect();
                if ids.is_empty() {
                    return false;
                }
                for id in &ids {
                    graph.remove_node(*id);
                }
                self.state.clear_selection();
                actions.push(EditorAction::NodesRemoved(ids));
                true
            }
            Op::Duplicate => {
                if self.state.selection.is_empty() {
                    return false;
                }
                let mapping = graph.duplicate_subgraph(&self.state.selection, vec2(30.0, 30.0));
                if mapping.is_empty() {
                    return false;
                }
                self.state.selection = mapping.values().copied().collect();
                self.state.active = self.state.selection.iter().copied().next();
                for id in mapping.values() {
                    actions.push(EditorAction::NodeAdded(*id));
                }
                true
            }
            Op::Ungroup(ids) => {
                let mut groups = Vec::new();
                let mut came_out = Vec::new();
                for id in ids {
                    let inside = graph.ungroup(library, id);
                    if !inside.is_empty() {
                        actions.push(EditorAction::NodesRemoved(vec![id]));
                        groups.push(id);
                        came_out.extend(inside);
                    }
                }
                if came_out.is_empty() {
                    return false;
                }
                self.state.selection = came_out.iter().copied().collect();
                self.state.active = came_out.first().copied();
                actions.extend(came_out.iter().copied().map(EditorAction::NodeAdded));
                actions.push(EditorAction::Ungrouped {
                    groups,
                    nodes: came_out,
                });
                true
            }
            Op::ToggleCollapse(id) => {
                if let Some(node) = graph.node_mut(id) {
                    node.collapsed = !node.collapsed;
                    return true;
                }
                false
            }
            Op::ToggleCollapseSelected => {
                let collapse = self
                    .state
                    .selection
                    .iter()
                    .filter_map(|id| graph.node(*id))
                    .any(|n| !n.collapsed);
                let ids: Vec<_> = self.state.selection.iter().copied().collect();
                for id in ids {
                    if let Some(node) = graph.node_mut(id) {
                        node.collapsed = collapse;
                    }
                }
                !self.state.selection.is_empty()
            }
            Op::ToggleMute(id) => {
                if let Some(node) = graph.node_mut(id) {
                    node.muted = !node.muted;
                    return true;
                }
                false
            }
            Op::ToggleMuteSelected => {
                let mute = self
                    .state
                    .selection
                    .iter()
                    .filter_map(|id| graph.node(*id))
                    .any(|n| !n.muted);
                let ids: Vec<_> = self.state.selection.iter().copied().collect();
                for id in ids {
                    if let Some(node) = graph.node_mut(id) {
                        node.muted = mute;
                    }
                }
                !self.state.selection.is_empty()
            }
            Op::Rename(id, title) => {
                if title.trim().is_empty() {
                    return false;
                }
                if let Some(node) = graph.node_mut(id) {
                    node.title = title;
                    actions.push(EditorAction::NodeRenamed(id));
                    return true;
                }
                false
            }
            Op::SetComment(id, comment) => {
                let comment = comment.trim_end().to_owned();
                match graph.node_mut(id) {
                    Some(node) if node.comment != comment => {
                        node.comment = comment;
                        actions.push(EditorAction::NodeCommented(id));
                        true
                    }
                    _ => false,
                }
            }
            Op::RestorePositions(origins) => {
                for (id, position) in origins {
                    if let Some(node) = graph.node_mut(id) {
                        node.position = position;
                    }
                }
                false
            }
            Op::AlignSelected(to) => {
                let style = &self.style;
                let moved = crate::layout::align(
                    graph,
                    self.state.selection.iter().copied(),
                    to,
                    |graph, node| node_size(graph, library, node, style),
                );
                self.finish_move(moved, actions)
            }
            Op::DistributeSelected(axis, spacing) => {
                let style = &self.style;
                let moved = crate::layout::distribute(
                    graph,
                    self.state.selection.iter().copied(),
                    axis,
                    spacing,
                    |graph, node| node_size(graph, library, node, style),
                );
                self.finish_move(moved, actions)
            }
            // Taken out before `apply`: they replace the whole graph.
            Op::Undo | Op::Redo => false,
            Op::FrameAll => {
                self.frame(graph, library, None);
                false
            }
            Op::FrameSelected => {
                let selection = self.state.selection.clone();
                self.frame(graph, library, Some(&selection));
                false
            }
        }
    }

    /// Report the move, if anything actually moved.
    ///
    /// Returns false either way: moving a node is not an edit to the graph's
    /// contents, which is the same line [`EditorAction::is_edit`] draws.
    fn finish_move(
        &mut self,
        moved: Vec<NodeId>,
        actions: &mut Vec<EditorAction>,
    ) -> bool {
        if moved.is_empty() {
            return false;
        }
        actions.push(EditorAction::NodesMoved(moved));
        false
    }

    /// Wire a freshly added node to whatever the dropped wire came from.
    fn auto_connect<N: NodeData>(
        &self,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        node: NodeId,
        link: &LinkFilter,
        actions: &mut Vec<EditorAction>,
    ) {
        let Some(template) = graph.node(node).and_then(|n| library.get(n.template)) else {
            return;
        };
        let socket = if link.anchor_is_output {
            template
                .inputs
                .iter()
                .find(|s| !s.hidden && library.types.compatible(link.ty, s.ty))
                .map(|s| s.name.clone())
        } else {
            template
                .outputs
                .iter()
                .find(|s| !s.hidden && library.types.compatible(s.ty, link.ty))
                .map(|s| s.name.clone())
        };
        let Some(socket) = socket else { return };
        let (from, to) = if link.anchor_is_output {
            (link.anchor.clone(), SocketRef::new(node, socket))
        } else {
            (SocketRef::new(node, socket), link.anchor.clone())
        };
        match graph.connect(library, from, to) {
            Ok(id) => actions.push(EditorAction::Connected(id)),
            Err(e) => actions.push(EditorAction::ConnectionRejected(e)),
        }
    }

    fn frame<N: NodeData>(
        &mut self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        subset: Option<&HashSet<NodeId>>,
    ) {
        let style = &self.style;
        let rects: Vec<Rect> = graph
            .nodes()
            .filter(|node| subset.is_none_or(|s| s.contains(&node.id)))
            .map(|node| Rect::from_min_size(node.position, node_size(graph, library, node, style)))
            .collect();
        self.fit_rects(self.last_screen, &rects);
    }
}

/// A socket the pointer is over.
#[derive(Clone, Debug)]
struct HoveredSocket {
    node: NodeId,
    kind: SocketKind,
    name: String,
    ty: DataTypeId,
    center: Pos2,
    /// Which attachment point of a multi-input, if any.
    slot: Option<u32>,
}

/// The color of a comment line that warns, one starting with ⚠.
const WARNING: egui::Color32 = egui::Color32::from_rgb(0xE8, 0xB0, 0x40);

/// Structural edits are queued during drawing and applied at the end of the
/// frame, so the layout the user clicked on stays valid while it is handled.
#[derive(Clone, Debug)]
enum Op {
    AddNode {
        template: TemplateId,
        position: Pos2,
        link: Option<LinkFilter>,
    },
    ConnectFromDrag {
        anchor: SocketRef,
        anchor_is_output: bool,
        target_node: NodeId,
        target_socket: String,
        target_is_output: bool,
        /// Which attachment point of a multi-input the wire was dropped on.
        target_slot: Option<u32>,
    },
    Disconnect(ConnectionId),
    DisconnectSocket(SocketRef),
    DisconnectNode(NodeId),
    DeleteSelected,
    Duplicate,
    /// Put the insides of these nodes back in their places, those that are
    /// groups.
    Ungroup(Vec<NodeId>),
    ToggleCollapse(NodeId),
    ToggleCollapseSelected,
    ToggleMute(NodeId),
    ToggleMuteSelected,
    Rename(NodeId, String),
    SetComment(NodeId, String),
    RestorePositions(Vec<(NodeId, Pos2)>),
    AlignSelected(crate::layout::Align),
    DistributeSelected(crate::layout::Axis, crate::layout::Spacing),
    Undo,
    Redo,
    FrameAll,
    FrameSelected,
}

/// Guess whether a scroll event came from a trackpad rather than a wheel.
///
/// In descending order of reliability: pixel-precise deltas only come from a
/// smooth device; touch phases only come from a touch surface; and a device
/// reporting a *fraction* of a line is scrolling smoothly, whatever it calls
/// itself. A wheel notch is a whole number of lines, so it falls through.
/// Where the legend sits: the lower-left corner of the editor.
fn legend_rect(screen: Rect, size: Vec2) -> Rect {
    Rect::from_min_size(pos2(screen.left() + 10.0, screen.bottom() - 10.0 - size.y), size)
}

/// A widget's hover text: its label, then what it is for.
fn tip(label: &str, description: &str) -> String {
    if description.is_empty() {
        label.to_owned()
    } else {
        format!("{label}\n{description}")
    }
}

fn is_trackpad(unit: egui::MouseWheelUnit, delta: Vec2, phase: egui::TouchPhase) -> bool {
    match unit {
        egui::MouseWheelUnit::Point => true,
        egui::MouseWheelUnit::Page => false,
        egui::MouseWheelUnit::Line => {
            phase != egui::TouchPhase::Move
                || delta.x.fract() != 0.0
                || delta.y.fract() != 0.0
        }
    }
}

/// A connection's bends in screen space, ready to hand to the painter.
fn screen_waypoints(conn: &Connection, viewport: &Viewport) -> Vec<Pos2> {
    conn.waypoints
        .iter()
        .map(|p| viewport.to_screen(*p))
        .collect()
}

fn find_socket<'a>(
    geoms: &'a [geometry::NodeGeometry],
    socket: &SocketRef,
    kind: SocketKind,
) -> Option<&'a geometry::SocketGeometry> {
    geoms
        .iter()
        .find(|g| g.id == socket.node)?
        .socket_named(kind, &socket.socket)
}

/// Where a particular link meets its input socket.
fn find_link_end<'a>(
    geoms: &'a [geometry::NodeGeometry],
    conn: &Connection,
) -> Option<&'a geometry::SocketGeometry> {
    geoms
        .iter()
        .find(|g| g.id == conn.to.node)?
        .socket_slot(SocketKind::Input, &conn.to.socket, conn.order)
}

/// Whether the cut stroke crosses a wire.
fn cut_crosses_bezier(points: &[Pos2; 4], start: Pos2, end: Pos2) -> bool {
    const SAMPLES: usize = 24;
    let mut previous = points[0];
    for i in 1..=SAMPLES {
        let current = geometry::bezier_point(points, i as f32 / SAMPLES as f32);
        if segments_intersect(previous, current, start, end) {
            return true;
        }
        previous = current;
    }
    false
}

fn segments_intersect(a1: Pos2, a2: Pos2, b1: Pos2, b2: Pos2) -> bool {
    let d = |p: Pos2, q: Pos2, r: Pos2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let d1 = d(b1, b2, a1);
    let d2 = d(b1, b2, a2);
    let d3 = d(a1, a2, b1);
    let d4 = d(a1, a2, b2);
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0))
}
