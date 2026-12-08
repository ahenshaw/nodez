//! The editor widget.

mod draw;
mod fields;
mod handle;
mod input;
mod ops;
mod popup;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::time::Duration;

use blit::Sides;
use blit::input::Input;
use blit_gui::text::TextStyle;
use blit_gui_widget::text_input::{TextInput, TextInputState};
use blit_widget::layout::absolute::{Sizing, place};
use nodez::emath::{Pos2, Rect, Vec2, vec2};
use nodez::ui::history::{self, History};
use nodez::ui::{NodeGeometry, Viewport, node_geometry, node_size};
use nodez::{
    DataTypeId, EditorAction, EditorStyle, Graph, NodeData, NodeId, NodeLibrary, ScrollMode,
    SocketRef, TemplateId,
};

use crate::paint::{Canvas, PaintList, color};
use input::CanvasInput;

/// What [`NodeEditor::show`] returns.
#[derive(Debug, Default)]
pub struct EditorResponse {
    /// The graph's contents changed this frame.
    pub changed: bool,
    /// Everything the editor did, in order.
    pub actions: Vec<EditorAction>,
}

impl EditorResponse {
    /// Whether any action matches a predicate.
    pub fn any(&self, f: impl FnMut(&EditorAction) -> bool) -> bool {
        self.actions.iter().any(f)
    }
}

/// View state: where the camera is, what is selected, what is in flight.
#[derive(Debug)]
pub struct EditorState {
    /// Graph-space offset of the view. Increasing `pan` moves content right.
    pub pan: Vec2,
    pub zoom: f32,
    /// Every selected node.
    pub selection: HashSet<NodeId>,
    /// The last node clicked, drawn with a brighter outline.
    pub active: Option<NodeId>,
    interaction: Interaction,
    popup: Option<Popup>,
    editing: Option<Editing>,
    history: History,
    /// Where the pointer is, in the editor's own coordinates.
    pointer: Option<Pos2>,
    /// When the pointer last moved, for tooltips.
    moved_at: Duration,
    pointer_down: bool,
    /// The last primary press, to tell a double-click.
    last_press: Option<(Duration, Pos2)>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
            selection: HashSet::new(),
            active: None,
            interaction: Interaction::Idle,
            popup: None,
            editing: None,
            history: History::default(),
            pointer: None,
            moved_at: Duration::ZERO,
            pointer_down: false,
            last_press: None,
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

    /// Cancel any drag, grab, popup or edit in progress.
    pub fn cancel_interaction(&mut self) {
        self.interaction = Interaction::Idle;
        self.popup = None;
        self.editing = None;
    }

    /// Center the view on a graph-space point, in a view of `size`.
    pub fn center_on(&mut self, size: Vec2, point: Pos2) {
        self.pan = size * 0.5 / self.zoom - point.to_vec2();
    }

    /// Fit a graph-space rectangle into a view of `size`, with a margin.
    pub fn fit(&mut self, size: Vec2, bounds: Rect, style: &EditorStyle) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let margin = 40.0;
        let available = vec2(
            (size.x - margin * 2.0).max(1.0),
            (size.y - margin * 2.0).max(1.0),
        );
        self.zoom = (available.x / bounds.width())
            .min(available.y / bounds.height())
            .clamp(style.min_zoom, style.max_zoom);
        self.center_on(size, bounds.center());
    }
}

/// A Blender-style node editor for a [`Graph`], drawn with blit.
///
/// It owns the view and borrows the graph and library for each frame. Nodes
/// are laid out by the same geometry as the egui editor, so a graph looks the
/// same in both, and it takes the same mouse and keys.
///
/// | Input | Does |
/// |---|---|
/// | drag a node, click, shift-click | move, select, add to the selection |
/// | drag on the canvas | box select (shift adds) |
/// | ctrl-drag on the canvas | cut the wires the stroke crosses |
/// | drag from a socket | wire it; from a wired input, pick the wire up |
/// | drop a wire on empty canvas | add a node that takes it |
/// | double-click a socket, a wire | disconnect it |
/// | double-click a header, the body | rename, open a group |
/// | right-click a node, the canvas | node menu, add menu |
/// | middle drag, trackpad | pan |
/// | wheel, ctrl-scroll | zoom about the pointer |
/// | `Shift+A` | add a node |
/// | `G`, `H`, `M`, `X` | grab, collapse, mute, delete |
/// | `A`, `Alt+A` | select all, none |
/// | `Shift+D`, `Ctrl+G` | duplicate, group |
/// | `Home`, `.` | frame all, the selection |
/// | `Ctrl+Z`, `Ctrl+Shift+Z` | undo, redo |
#[derive(Debug)]
pub struct NodeEditor {
    pub state: EditorState,
    pub style: EditorStyle,
    /// What a bare scroll does.
    pub scroll_mode: ScrollMode,
    /// Entries of your own for a node's right-click menu, shown below the
    /// built-in ones. Picking one reports [`EditorAction::NodeMenu`].
    pub node_menu: Vec<String>,
    /// The editor's size last frame.
    size: Vec2,
    fit_pending: bool,
    /// What can be clicked, from the last frame drawn, bottom first.
    hits: Vec<(Rect, Target)>,
    /// Where the text being edited sits, from the last frame drawn.
    edit_rect: Option<Rect>,
    /// Shown but not listening, while something is drawn over it.
    pub(crate) inert: bool,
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
            state: EditorState::default(),
            style,
            scroll_mode: ScrollMode::default(),
            node_menu: Vec::new(),
            size: Vec2::ZERO,
            fit_pending: true,
            hits: Vec::new(),
            edit_rect: None,
            inert: false,
        }
    }

    /// The middle of what the editor is showing, in graph space.
    ///
    /// For placing a node asked for from outside the canvas.
    pub fn view_center(&self) -> Pos2 {
        self.viewport().visible_graph_rect().center()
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
    pub fn checkpoint<N: NodeData>(&mut self, graph: &Graph<N>) {
        self.state.history.checkpoint(graph);
    }

    /// Forget every step undo and redo could take, for when a different graph
    /// is loaded in place of this one.
    pub fn clear_history(&mut self) {
        self.state.history.clear();
    }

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

    /// Frame the whole graph, now if the editor has been shown, or else as
    /// soon as it is.
    pub fn fit_to_graph<N: NodeData>(&mut self, graph: &Graph<N>, library: &NodeLibrary) {
        if self.size.x > 0.0 && self.size.y > 0.0 {
            self.frame(graph, library, None);
        } else {
            self.fit_pending = true;
        }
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
        let now = ui.time();
        // Where the editor was laid out last frame. Everything is worked out
        // in the editor's own coordinates and moved into place when painted.
        let (origin, size) = match ui.area() {
            Some(area) => (vec2(area.x, area.y), vec2(area.width, area.height)),
            None => (Vec2::ZERO, self.size),
        };
        self.size = size;
        if self.fit_pending && size.x > 0.0 && size.y > 0.0 {
            self.frame(graph, library, None);
            self.fit_pending = false;
        }

        let before = self.frame_start(graph);
        let mut out = Frame::default();
        // Escape while typing: put the text back rather than keep it.
        let escape = matches!(ui.input(), Input::Key(key) if key.pressed && key.key == blit::input::Key::Escape);
        let mut escaped = false;
        if escape && let Some(editing) = self.state.editing.take() {
            self.cancel_edit(editing, graph, library, &mut out);
            escaped = true;
        }
        if let Some(event) = input
            .event
            .filter(|e| !self.inert && !(escaped && matches!(e, input::Event::Key { .. })))
        {
            let event = event.translate(-origin);
            self.handle(event, input.hovered, now, library, graph, &mut out);
        }
        if let Some(editing) = &self.state.editing
            && !self.edit_target_exists(&editing.target, graph, library)
        {
            self.state.editing = None;
        }

        let mut list = PaintList::default();
        self.draw(&mut list, ui.context_mut(), library, graph, now);
        ui.paint(move |cx, area| list.replay(cx.context_mut(), vec2(area.x, area.y)));
        self.show_text_input(&mut ui, library, graph, &mut out);

        self.frame_end(before, out, graph)
    }

    /// The graph as it was before this build, if undo will want it.
    fn frame_start<N: NodeData>(&self, graph: &Graph<N>) -> Option<Graph<N>> {
        self.state.history.wants_before().then(|| graph.clone())
    }

    /// Take the undo steps asked for, and record what this build did.
    fn frame_end<N: NodeData>(
        &mut self,
        before: Option<Graph<N>>,
        mut out: Frame,
        graph: &mut Graph<N>,
    ) -> EditorResponse {
        for step in std::mem::take(&mut out.steps) {
            out.changed |= match step {
                Step::Undo => self.undo(graph),
                Step::Redo => self.redo(graph),
            };
        }
        let moved = out
            .actions
            .iter()
            .any(|a| matches!(a, EditorAction::NodesMoved(_)));
        self.state.history.end_frame(
            before,
            history::Frame {
                edited: out.changed || moved || out.restyled,
                in_flight: matches!(
                    self.state.interaction,
                    Interaction::DragNodes { .. }
                        | Interaction::Grab { .. }
                        | Interaction::Resize { .. }
                        | Interaction::DragValue { .. }
                        | Interaction::Slider { .. }
                        | Interaction::ColorChannel { .. }
                ),
                pointer_down: self.state.pointer_down,
                typing: self.state.editing.as_ref().map(Editing::key),
            },
        );
        EditorResponse {
            changed: out.changed,
            actions: out.actions,
        }
    }

    /// The text field being typed into, as a blit text input over the field.
    fn show_text_input<C: Canvas, N: NodeData>(
        &mut self,
        ui: &mut blit::Ui<'_, C>,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let (Some(editing), Some(rect)) = (&mut self.state.editing, self.edit_rect) else {
            return;
        };
        let zoom = self.state.zoom;
        let size = match editing.target {
            EditTarget::Rename(_) => self.style.header_font_size * zoom,
            EditTarget::Search => 14.0,
            _ => self.style.body_font_size * zoom,
        }
        .max(4.0);
        let pad = if matches!(editing.target, EditTarget::Rename(_)) {
            0.0
        } else {
            4.0 * zoom.min(1.5)
        };
        let multiline = editing.multiline;
        let request_focus = !editing.armed;
        let mut child = ui.place(
            ui.id(),
            place()
                .x(rect.min.x)
                .y(rect.min.y)
                .width(Sizing::fixed(rect.width()))
                .height(Sizing::fixed(rect.height())),
        );
        if request_focus {
            child.focus();
        }
        let style = TextStyle::new()
            .size(size)
            .color(color(self.style.body_text));
        let response = child.build(
            TextInput::new(&mut editing.text)
                .multiline(multiline)
                .keymap(if matches!(editing.target, EditTarget::Search) {
                    popup::search_keymap
                } else {
                    blit_gui_widget::text_input::default_keymap
                })
                .style(style)
                .padding(Sides::xy(pad, if multiline { 2.0 * zoom } else { 0.0 }))
                .selection_background(color(nodez::ecolor::Color32::from_rgba_unmultiplied(
                    0x47, 0x72, 0xB3, 160,
                )))
                .cursor_background(color(self.style.body_text)),
        );
        if response.focused {
            editing.armed = true;
        }
        if response.changed && std::mem::take(&mut editing.swallow) {
            editing.text.set_value(&editing.original);
            editing.text.move_to(editing.original.len(), false);
        } else if response.changed {
            let target = editing.target;
            let text = editing.text.value().to_owned();
            self.typed(target, text, graph, library, out);
        }
        let Some(editing) = &self.state.editing else {
            return;
        };
        // Enter, or focus gone elsewhere once it had arrived, ends the edit.
        let finished = response.submitted || (editing.armed && !response.focused);
        if finished && let Some(editing) = self.state.editing.take() {
            self.finish_edit(editing, response.submitted, graph, library, out);
        }
    }

    fn viewport(&self) -> Viewport {
        Viewport {
            screen: Rect::from_min_size(Pos2::ZERO, self.size),
            pan: self.state.pan,
            zoom: self.state.zoom,
        }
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

    fn zoom_about(&mut self, anchor: Pos2, factor: f32) {
        let before = self.viewport().to_graph(anchor);
        self.state.zoom =
            (self.state.zoom * factor).clamp(self.style.min_zoom, self.style.max_zoom);
        self.state.pan = anchor.to_vec2() / self.state.zoom - before.to_vec2();
    }

    /// Fit some or all of the graph in view.
    fn frame<N: NodeData>(
        &mut self,
        graph: &Graph<N>,
        library: &NodeLibrary,
        subset: Option<&HashSet<NodeId>>,
    ) {
        let mut bounds: Option<Rect> = None;
        for node in graph.nodes() {
            if subset.is_some_and(|s| !s.contains(&node.id)) {
                continue;
            }
            let rect =
                Rect::from_min_size(node.position, node_size(graph, library, node, &self.style));
            bounds = Some(bounds.map_or(rect, |b| b.union(rect)));
        }
        if let Some(bounds) = bounds {
            self.state.fit(self.size, bounds, &self.style);
        }
    }
}

/// What one build did, gathered as it goes.
#[derive(Default)]
struct Frame {
    changed: bool,
    /// An edit that is not a change of contents, such as a resize.
    restyled: bool,
    actions: Vec<EditorAction>,
    steps: Vec<Step>,
}

enum Step {
    Undo,
    Redo,
}

/// What the pointer is doing.
#[derive(Clone, Debug, Default)]
enum Interaction {
    #[default]
    Idle,
    Pan,
    /// Dragging the selection with the mouse held down.
    DragNodes {
        moved: bool,
    },
    /// Blender's `G`: the selection follows the pointer until a click.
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
    BoxSelect {
        start: Pos2,
        cursor: Pos2,
        additive: bool,
    },
    /// A ctrl-drag stroke severing what it crosses.
    CutLinks {
        start: Pos2,
        cursor: Pos2,
    },
    Resize {
        node: NodeId,
        start_width: f32,
        start_x: f32,
    },
    /// A number dragged sideways; let go without moving to type it instead.
    DragValue {
        field: Field,
        start_x: f32,
        start: f64,
        moved: bool,
    },
    Slider {
        field: Field,
        track: Rect,
    },
    /// One channel of the color popup.
    ColorChannel {
        field: Field,
        channel: usize,
        track: Rect,
    },
}

/// One editable value: an input's or a parameter's, and which component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Field {
    node: NodeId,
    slot: Slot,
    /// The component of a vector; 0 otherwise.
    part: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Input(usize),
    Param(usize),
}

/// Text being typed into a blit text input.
#[derive(Debug)]
struct Editing {
    target: EditTarget,
    text: TextInputState,
    multiline: bool,
    /// The input has had focus, so losing it now means the edit is over.
    armed: bool,
    /// The text as it was, for Escape.
    original: String,
    /// The key that opened the edit also arrives as typed text, which is
    /// not meant for the field.
    swallow: bool,
}

impl Editing {
    fn new(target: EditTarget, text: &str, multiline: bool, select_all: bool) -> Self {
        let mut state = TextInputState::default();
        state.set_value(text);
        state.move_to(if select_all { 0 } else { text.len() }, false);
        if select_all {
            state.move_to(text.len(), true);
        }
        Self {
            target,
            text: state,
            multiline,
            armed: false,
            original: text.to_owned(),
            swallow: false,
        }
    }

    /// Names the field for undo, which keeps a run of typing as one step.
    fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.target.hash(&mut hasher);
        hasher.finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum EditTarget {
    /// A text value, written to the graph as it is typed.
    Text(Field),
    /// A number typed in, written when the typing ends.
    Number(Field),
    Rename(NodeId),
    /// The add menu's search box.
    Search,
}

/// A popup over the canvas.
#[derive(Clone, Debug)]
enum Popup {
    /// Blender's `Shift+A`: search the library and add a node.
    AddMenu {
        at: Pos2,
        graph_pos: Pos2,
        link: Option<LinkFilter>,
        highlighted: usize,
        scroll: f32,
    },
    NodeMenu {
        node: NodeId,
        at: Pos2,
        align_open: bool,
        /// Whether the node is a group, which can be ungrouped.
        group: bool,
    },
    Combo {
        field: Field,
        rect: Rect,
    },
    Color {
        field: Field,
        rect: Rect,
    },
}

/// When the add menu was opened by dropping a wire: what the new node has to
/// connect to.
#[derive(Clone, Debug)]
struct LinkFilter {
    anchor: SocketRef,
    anchor_is_output: bool,
    ty: DataTypeId,
}

/// Something drawn that a click can land on.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A node's body, which hides what is under it.
    Node(NodeId),
    Arrow(NodeId),
    Grip(NodeId),
    Field(Field),
    /// Inside a popup, but on nothing in particular.
    Popup,
    Search,
    MenuEntry(TemplateId),
    Item(Item),
    ComboOption(usize),
    ColorChannel(usize),
}

/// An entry of the node menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Rename,
    Duplicate,
    Ungroup,
    Collapse,
    Mute,
    Align,
    AlignTo(nodez::Align),
    Distribute(nodez::Axis, nodez::Spacing),
    DisconnectAll,
    Delete,
    Custom(usize),
}

impl NodeEditor {
    fn hit(&self, at: Pos2) -> Option<&Target> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(at))
            .map(|(_, t)| t)
    }
}
