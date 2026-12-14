//! A ready-made editor window, built from vizia's views.
//!
//! [`NodeEditor`] is just the canvas. Every app built on it needs the same
//! surroundings: a toolbar to make and save graphs, a palette to add nodes
//! from, somewhere to inspect the graph, somewhere to show what the graph
//! generates, and a reminder of the keys. This is `nodez::app::EditorApp`'s
//! window, built from vizia's buttons, checkboxes, text boxes and scroll
//! views, with the same builder.
//!
//! ```no_run
//! # fn library() -> nodez::NodeLibrary { todo!() }
//! # fn generate(g: &nodez::Graph, l: &nodez::NodeLibrary) -> String { todo!() }
//! nodez_vizia::EditorApp::new(library())
//!     .title("my editor")
//!     .preview(|graph, library| nodez_vizia::Preview::text(generate(graph, library)))
//!     .json_files()
//!     .run()
//! # .unwrap();
//! ```

mod files;
mod panels;
mod theme;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use nodez::ui::{free_position, node_size};
use nodez::{
    DynNode, EditorAction, EditorStyle, Graph, NodeData, NodeId, NodeLibrary, ScrollMode,
    TemplateId, View,
};
use vizia::prelude::*;

pub use panels::Pieces;

use crate::view::{EditorHost, Parts};
use crate::{EditorResponse, NodeEditor};

/// What a preview callback produces: the generated text, and anything wrong
/// with the graph that produced it.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    pub text: String,
    /// Shown above the text, in warning color.
    pub problems: Vec<String>,
    /// Nodes that feed the output. Anything else is dimmed in the inspector.
    pub contributing: HashSet<NodeId>,
}

impl Preview {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn problems(mut self, problems: Vec<String>) -> Self {
        self.problems = problems;
        self
    }

    pub fn contributing(mut self, nodes: HashSet<NodeId>) -> Self {
        self.contributing = nodes;
        self
    }
}

/// Something to do to the app, sent from a view of your own: a button added
/// with [`EditorApp::toolbar`], say. Emit it from anywhere in the window.
///
/// ```no_run
/// # use nodez_vizia::{Command, EditorApp, vizia::prelude::*};
/// # fn library() -> nodez::NodeLibrary { todo!() }
/// EditorApp::new(library())
///     .toolbar(|cx| {
///         Button::new(cx, |cx| Label::new(cx, "Clear"))
///             .on_press(|cx| cx.emit(Command::new(|app: &mut EditorApp| app.edit(|graph, _| graph.clear()))));
///     })
///     .run()
/// # .unwrap();
/// ```
pub struct Command<N: NodeData = DynNode>(CommandFn<N>);

type CommandFn<N> = Box<dyn FnOnce(&mut EditorApp<N>)>;

impl<N: NodeData> Command<N> {
    pub fn new(f: impl FnOnce(&mut EditorApp<N>) + 'static) -> Self {
        Self(Box::new(f))
    }
}

impl<N: NodeData> std::fmt::Debug for Command<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Command")
    }
}

type PreviewFn<N> = Box<dyn Fn(&Graph<N>, &NodeLibrary) -> Preview>;
/// Runs when an entry added with [`EditorApp::node_menu`] is picked.
type NodeMenuFn<N> = Box<dyn FnMut(&mut EditorApp<N>, NodeId)>;
type SaveFn<N> = Box<dyn Fn(&Graph<N>) -> Result<String, String>>;
type LoadFn<N> = Box<dyn Fn(&str) -> Result<Graph<N>, String>>;
type LayoutFn<N> = Rc<dyn Fn(&mut Context, &Pieces<N>)>;
type ToolbarFn = Rc<dyn Fn(&mut Context)>;

/// Reading and writing graphs, when the app should offer it.
struct Persistence<N> {
    save: SaveFn<N>,
    load: LoadFn<N>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Status {
    message: String,
    error: bool,
}

/// What would throw away unsaved changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Discard {
    New,
    Load,
    Close,
}

/// A group opened for editing: which template it is, and the graph it was
/// opened from.
struct Opened<N: NodeData> {
    template: TemplateId,
    outer: Graph<N>,
    /// Where the editor was looking at `outer`, to come back to.
    view: View,
}

/// What the views show that can change: set from the app after anything is
/// done to it, and never while the canvas has the app borrowed.
#[derive(Clone, Copy)]
struct Signals {
    /// Moves on whenever the graph, the selection or the app's own state
    /// changes; the panels are rebuilt from it.
    revision: Signal<u64>,
    zoom: Signal<f32>,
    status: Signal<Status>,
    confirm: Signal<Option<Discard>>,
    can_undo: Signal<bool>,
    can_redo: Signal<bool>,
    grid: Signal<bool>,
    route: Signal<bool>,
    inspector: Signal<bool>,
    unfilled: Signal<bool>,
    scroll: Signal<Option<usize>>,
}

const SCROLL_MODES: [ScrollMode; 3] = [ScrollMode::Auto, ScrollMode::Pan, ScrollMode::Zoom];

/// An editor window: toolbar, palette, inspector, preview and status bar
/// around a [`NodeEditor`].
pub struct EditorApp<N: NodeData = DynNode> {
    pub library: NodeLibrary,
    pub graph: Graph<N>,
    pub editor: NodeEditor,
    title: String,
    path: String,
    preview: Option<PreviewFn<N>>,
    persistence: Option<Persistence<N>>,
    generated: Preview,
    status: Status,
    inspector_open: bool,
    route_wires: bool,
    frame_next: bool,
    route_next: bool,
    preview_extension: String,
    inside: Vec<Opened<N>>,
    groups_dir: Option<String>,
    modified: bool,
    confirm: Option<Discard>,
    /// The window may close: its changes were saved or let go.
    may_close: bool,
    layout: Option<LayoutFn<N>>,
    toolbar: Option<ToolbarFn>,
    node_menu: Vec<(String, NodeMenuFn<N>)>,
    /// Palette categories folded away.
    folded: HashSet<String>,
    order_open: bool,
    /// Something the panels show has changed since they were last told.
    stale: bool,
    signals: Option<Signals>,
    canvas: Option<Entity>,
}

impl EditorApp<DynNode> {
    /// An editor for graphs with the default payload. With a payload of your
    /// own, use [`with_library`](Self::with_library).
    pub fn new(library: NodeLibrary) -> Self {
        Self::with_library(library)
    }
}

impl<N: NodeData> EditorApp<N> {
    /// An editor for graphs of any payload: `EditorApp::<MyNode>::with_library(..)`.
    pub fn with_library(library: NodeLibrary) -> Self {
        Self {
            library,
            graph: Graph::default(),
            editor: NodeEditor::new(),
            title: "nodez".to_owned(),
            path: "graph.json".to_owned(),
            preview: None,
            persistence: None,
            generated: Preview::default(),
            status: Status::default(),
            inspector_open: true,
            route_wires: true,
            frame_next: true,
            route_next: true,
            preview_extension: "out".to_owned(),
            inside: Vec::new(),
            groups_dir: None,
            modified: false,
            confirm: None,
            may_close: false,
            layout: None,
            toolbar: None,
            node_menu: Vec::new(),
            folded: HashSet::new(),
            order_open: false,
            stale: true,
            signals: None,
            canvas: None,
        }
    }

    /// Whether to steer wires around the nodes in their way. On by default;
    /// the toolbar's Route box toggles it.
    pub fn routing(mut self, route: bool) -> Self {
        self.route_wires = route;
        self
    }

    /// Start from an existing graph rather than an empty one.
    pub fn graph(mut self, graph: Graph<N>) -> Self {
        self.graph = graph;
        self.open_view();
        self
    }

    /// Look where the graph was last looked at, if it remembers, and frame
    /// all of it if not.
    fn open_view(&mut self) {
        match self.graph.view() {
            Some(view) => {
                self.editor.state.pan = view.pan;
                self.editor.state.zoom = view.zoom;
                self.frame_next = false;
            }
            None => self.frame_next = true,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// The file the Load and Save buttons use.
    pub fn file(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    /// Where to keep reusable groups. Every `.json` group in it is read into
    /// the library before the window opens, and `Ctrl+G` writes what it
    /// makes back into it.
    pub fn groups_dir(mut self, path: impl Into<String>) -> Self {
        self.groups_dir = Some(path.into());
        self
    }

    /// Extension for the file the preview panel's Write button produces.
    pub fn preview_extension(mut self, extension: impl Into<String>) -> Self {
        self.preview_extension = extension.into();
        self
    }

    pub fn style(mut self, style: EditorStyle) -> Self {
        self.editor.style = style;
        self
    }

    pub fn scroll_mode(mut self, mode: ScrollMode) -> Self {
        self.editor.scroll_mode = mode;
        self
    }

    /// Show what the graph generates in a panel, regenerated on every edit.
    pub fn preview(mut self, f: impl Fn(&Graph<N>, &NodeLibrary) -> Preview + 'static) -> Self {
        self.preview = Some(Box::new(f));
        self
    }

    /// Supply your own reader and writer, if JSON is not what you want.
    pub fn persistence(
        mut self,
        save: impl Fn(&Graph<N>) -> Result<String, String> + 'static,
        load: impl Fn(&str) -> Result<Graph<N>, String> + 'static,
    ) -> Self {
        self.persistence = Some(Persistence {
            save: Box::new(save),
            load: Box::new(load),
        });
        self
    }

    /// Arrange the window yourself, from the app's [`Pieces`] and any views
    /// of your own. `f` builds the window's content in place of
    /// [`Pieces::default_layout`].
    ///
    /// ```no_run
    /// # fn library() -> nodez::NodeLibrary { todo!() }
    /// use nodez_vizia::vizia::prelude::*;
    ///
    /// nodez_vizia::EditorApp::new(library())
    ///     .layout(|cx, pieces| {
    ///         HStack::new(cx, |cx| {
    ///             pieces.palette(cx).width(Pixels(240.0));
    ///             pieces.canvas(cx);
    ///         });
    ///     })
    ///     .run()
    /// # .unwrap();
    /// ```
    pub fn layout(mut self, f: impl Fn(&mut Context, &Pieces<N>) + 'static) -> Self {
        self.layout = Some(Rc::new(f));
        self
    }

    /// Add to the end of the toolbar. `f` builds into its row; a view there
    /// changes the app by emitting a [`Command`], and changes the graph
    /// through [`EditorApp::edit`] so the change is undoable and the preview
    /// keeps up.
    pub fn toolbar(mut self, f: impl Fn(&mut Context) + 'static) -> Self {
        self.toolbar = Some(Rc::new(f));
        self
    }

    /// Add an entry to every node's right-click menu. `f` runs with the
    /// node that was clicked when the entry is picked.
    pub fn node_menu(
        mut self,
        label: impl Into<String>,
        f: impl FnMut(&mut EditorApp<N>, NodeId) + 'static,
    ) -> Self {
        let label = label.into();
        self.editor.node_menu.push(label.clone());
        self.node_menu.push((label, Box::new(f)));
        self
    }

    /// Change the graph from outside the editor: undoably, and with the
    /// preview regenerated and the wires rerouted afterwards.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Graph<N>, &NodeLibrary) -> R) -> R {
        self.editor.checkpoint(&self.graph);
        let result = f(&mut self.graph, &self.library);
        self.after_edit();
        result
    }

    /// Show a message in the status bar.
    pub fn status(&mut self, message: impl Into<String>) {
        self.status = Status {
            message: message.into(),
            error: false,
        };
    }

    /// Show an error in the status bar.
    pub fn status_error(&mut self, message: impl Into<String>) {
        self.status = Status {
            message: message.into(),
            error: true,
        };
    }

    /// What the preview callback last produced.
    pub fn generated(&self) -> &Preview {
        &self.generated
    }

    /// Whether the graph has changed since it was last saved, loaded or
    /// started afresh.
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    fn run_node_menu(&mut self, item: &str, node: NodeId) {
        let mut entries = std::mem::take(&mut self.node_menu);
        if let Some((_, f)) = entries.iter_mut().find(|(label, _)| label == item) {
            f(self, node);
        }
        // Anything added while the entries were out stays, after them.
        entries.append(&mut self.node_menu);
        self.node_menu = entries;
    }

    fn regenerate(&mut self) {
        if let Some(preview) = &self.preview {
            self.generated = preview(&self.graph, &self.library);
        }
    }
}

impl<N> EditorApp<N>
where
    N: NodeData + serde::Serialize + serde::de::DeserializeOwned,
{
    /// Read and write the graph as JSON. Loaded graphs are repaired against
    /// the current library with [`Graph::validate`].
    pub fn json_files(self) -> Self {
        self.persistence(
            |graph| serde_json::to_string_pretty(graph).map_err(|e| e.to_string()),
            |text| serde_json::from_str::<Graph<N>>(text).map_err(|e| e.to_string()),
        )
    }
}

impl<N: NodeData> EditorApp<N> {
    /// Open the window and block until it closes.
    pub fn run(mut self) -> Result<(), ApplicationError> {
        self.load_groups();
        self.regenerate();
        let title = self.title.clone();
        let app = Rc::new(RefCell::new(self));
        // The size the egui app opens at.
        crate::run_sized(&title, (1480, 920), move |cx| Self::build(cx, app.clone()))
    }

    /// Build the whole window into `cx`: the arrangement set with
    /// [`EditorApp::layout`], or [`Pieces::default_layout`]; and over it,
    /// when there is one, the question about unsaved changes.
    pub fn build(cx: &mut Context, app: Rc<RefCell<Self>>) {
        let (theme, signals, layout) = {
            let mut this = app.borrow_mut();
            this.prepare();
            let theme = theme::Theme::of(&this.editor.style);
            let signals = Signals {
                revision: Signal::new(0),
                zoom: Signal::new(this.editor.state.zoom),
                status: Signal::new(this.status.clone()),
                confirm: Signal::new(None),
                can_undo: Signal::new(false),
                can_redo: Signal::new(false),
                grid: Signal::new(this.editor.style.show_grid),
                route: Signal::new(this.route_wires),
                inspector: Signal::new(this.inspector_open),
                unfilled: Signal::new(this.editor.style.show_missing_inputs),
                scroll: Signal::new(
                    SCROLL_MODES
                        .iter()
                        .position(|m| *m == this.editor.scroll_mode),
                ),
            };
            this.signals = Some(signals);
            (theme, signals, this.layout.clone())
        };
        cx.emit(EnvironmentEvent::SetThemeMode(if theme.dark {
            ThemeMode::DarkMode
        } else {
            ThemeMode::LightMode
        }));
        let _ = cx.add_stylesheet(CSS::String(theme.css()));
        AppModel { app: app.clone() }.build(cx);
        let pieces = Pieces {
            app,
            signals,
            theme,
            custom: layout.is_some(),
        };
        ZStack::new(cx, |cx| {
            match &layout {
                Some(f) => f(cx, &pieces),
                None => pieces.default_layout(cx),
            }
            pieces.confirm(cx);
        })
        .class("nodez-app")
        .size(Stretch(1.0));
    }

    /// Bring the views up to date with the app, after anything is done to
    /// it: the panels told what changed and the canvas asked to draw again.
    fn sync(app: &Rc<RefCell<Self>>, cx: &mut EventContext) {
        let (signals, canvas, values) = {
            let mut this = app.borrow_mut();
            this.prepare();
            let Some(signals) = this.signals else {
                return;
            };
            let stale = std::mem::take(&mut this.stale);
            let values = (
                stale,
                this.editor.state.zoom,
                this.status.clone(),
                this.confirm,
                this.editor.state.can_undo(),
                this.editor.state.can_redo(),
                (
                    this.editor.style.show_grid,
                    this.route_wires,
                    this.inspector_open,
                    this.editor.style.show_missing_inputs,
                    SCROLL_MODES
                        .iter()
                        .position(|m| *m == this.editor.scroll_mode),
                ),
            );
            (signals, this.canvas, values)
        };
        let (stale, zoom, status, confirm, can_undo, can_redo, boxes) = values;
        let (grid, route, inspector, unfilled, scroll) = boxes;
        signals.grid.set_if_changed(grid);
        signals.route.set_if_changed(route);
        signals.inspector.set_if_changed(inspector);
        signals.unfilled.set_if_changed(unfilled);
        signals.scroll.set_if_changed(scroll);
        signals.zoom.set_if_changed(zoom);
        signals.status.set_if_changed(status);
        signals.confirm.set_if_changed(confirm);
        signals.can_undo.set_if_changed(can_undo);
        signals.can_redo.set_if_changed(can_redo);
        if stale {
            signals.revision.update(|r| *r += 1);
        }
        if let Some(canvas) = canvas {
            cx.emit_to(canvas, crate::Refresh);
        }
    }

    /// Put the canvas right for what was done: wires routed for a graph
    /// that arrived whole, the view framed when asked to be, and the canvas
    /// stilled while a question is asked over it.
    fn prepare(&mut self) {
        if self.route_next {
            self.route_next = false;
            self.apply_routing();
        }
        if self.frame_next {
            self.frame_next = false;
            self.editor.fit_to_graph(&self.graph, &self.library);
        }
        self.editor.inert = self.confirm.is_some();
    }

    /// Make the change the palette asks for: a node where there is room.
    ///
    /// There is no cursor to place it under, so it goes in the first open
    /// space near the middle of the view.
    fn add_from_palette(&mut self, template: TemplateId) {
        self.editor.checkpoint(&self.graph);
        let id = self
            .graph
            .add_node(&self.library, template, self.editor.view_center());
        if let Some((preferred, size)) = self.graph.node(id).map(|node| {
            (
                node.position,
                node_size(&self.graph, &self.library, node, &self.editor.style),
            )
        }) {
            let free = free_position(
                &self.graph,
                &self.library,
                &self.editor.style,
                size,
                preferred - size / 2.0,
                Some(id),
            );
            if let Some(node) = self.graph.node_mut(id) {
                node.position = free;
            }
        }
        self.editor.state.select_only(id);
        self.modified = true;
        self.status("Added a node.");
        self.after_edit();
    }

    /// Everything that follows from what the canvas did.
    fn after_canvas(&mut self, response: EditorResponse) {
        if response.changed {
            self.regenerate();
        }
        // Keep the wires routed as the graph changes. Both of these land
        // once an edit or a drag is finished, not while one is in flight.
        let moved = response
            .actions
            .iter()
            .any(|a| matches!(a, EditorAction::NodesMoved(_)));
        self.modified |= response.changed || moved;
        self.stale |= response.changed || !response.actions.is_empty();
        if self.route_wires && (response.changed || moved) {
            self.apply_routing();
        }
        for action in response.actions {
            match action {
                EditorAction::ConnectionRejected(e) => self.status_error(e.to_string()),
                EditorAction::GroupSelection(nodes) => self.group_selection(&nodes),
                EditorAction::EnterGroup(id) => self.enter_group(id),
                EditorAction::LeaveGroup => self.leave_group(),
                EditorAction::Ungrouped { groups, nodes } => {
                    self.status(ungrouped_message(groups.len(), nodes.len()))
                }
                EditorAction::NodeMenu { node, item } => self.run_node_menu(&item, node),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------- groups

    /// Read every group kept beside the app into the library.
    fn load_groups(&mut self) {
        let Some(dir) = self.groups_dir.clone() else {
            return;
        };
        let mut problems = Vec::new();
        let mut found = Vec::new();
        for (name, text) in files::read_json_dir(&dir) {
            match text {
                Ok(text) => found.push((name, text)),
                Err(e) => problems.push((name, nodez::group::GroupError::Unreadable(e))),
            }
        }
        problems.extend(self.library.read_groups(found));
        if !problems.is_empty() {
            let list: Vec<String> = problems
                .iter()
                .map(|(name, why)| format!("{name}: {why}"))
                .collect();
            self.status_error(format!(
                "{} group(s) in {dir} could not be read: {}",
                problems.len(),
                list.join("; ")
            ));
        }
    }

    /// Write a group out, so it is there the next time the app starts.
    fn keep_group(&mut self, template: TemplateId) {
        let Some(dir) = self.groups_dir.clone() else {
            return;
        };
        let id = self.library.expect(template).id.clone();
        let written = self
            .library
            .write_group(template)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                let path = format!("{}/{id}.json", dir.trim_end_matches('/'));
                files::write(&path, &text)
            });
        match written {
            Ok(path) => self.status(format!("Wrote {path}")),
            Err(e) => self.status_error(format!("Could not write {id}: {e}")),
        }
    }

    /// Make a group of the selection, and leave one node in its place.
    fn group_selection(&mut self, nodes: &[NodeId]) {
        let chosen: HashSet<NodeId> = nodes.iter().copied().collect();
        let n = (1..)
            .find(|n| self.library.id(&format!("group_{n}")).is_none())
            .unwrap_or(1);
        let (id, label) = (format!("group_{n}"), format!("Group {n}"));
        // A group's interior is always the dynamic payload, so the selection
        // goes across by name and comes back the same way.
        let mut flat = self.graph.convert::<DynNode>(&self.library);
        match nodez::group::make_group(&mut flat, &mut self.library, &chosen, &id, &label, "Group")
        {
            Ok(made) => {
                self.editor.checkpoint(&self.graph);
                self.graph = flat.convert::<N>(&self.library);
                self.editor.state.select_only(made);
                self.status(format!("Grouped {} nodes as {label}", chosen.len()));
                if let Some(template) = self.graph.node(made).map(|node| node.template) {
                    self.keep_group(template);
                }
                self.after_edit();
            }
            Err(e) => self.status_error(e.to_string()),
        }
    }

    fn leave_all_groups(&mut self) {
        while !self.inside.is_empty() {
            self.leave_group();
        }
    }

    /// Open what is inside a group node.
    fn enter_group(&mut self, at: NodeId) {
        let Some(template) = self.graph.node(at).map(|node| node.template) else {
            return;
        };
        let Some(inside) = self.library.take_group(template) else {
            return;
        };
        let name = self.library.expect(template).label.clone();
        let opened = inside.convert::<N>(&self.library);
        let outer = std::mem::replace(&mut self.graph, opened);
        let view = View {
            pan: self.editor.state.pan,
            zoom: self.editor.state.zoom,
        };
        self.inside.push(Opened {
            template,
            outer,
            view,
        });
        // Undo walks back through one graph's edits, and this is another.
        self.editor.clear_history();
        self.editor.state.clear_selection();
        self.frame_next = true;
        self.route_next = true;
        self.stale = true;
        self.status(format!("Editing {name}"));
    }

    /// Put the group being edited back, and return to what it was opened from.
    fn leave_group(&mut self) {
        let Some(Opened {
            template,
            outer,
            view,
        }) = self.inside.pop()
        else {
            return;
        };
        let (id, label, category) = {
            let was = self.library.expect(template);
            (was.id.clone(), was.label.clone(), was.category.clone())
        };
        let edited = std::mem::replace(&mut self.graph, outer).convert::<DynNode>(&self.library);
        // Registering it again is what re-reads the interface off the pads.
        match self.library.register_group(&id, &label, &category, edited) {
            Ok(template) => self.keep_group(template),
            Err(e) => self.status_error(format!("{label}: {e}")),
        }
        let repairs = self.graph.validate(&self.library);
        if !repairs.is_clean() {
            self.status(format!(
                "{} wire(s) no longer had a socket to meet",
                repairs.removed_connections
            ));
        }
        self.editor.clear_history();
        self.editor.state.clear_selection();
        self.editor.state.pan = view.pan;
        self.editor.state.zoom = view.zoom;
        self.after_edit();
    }

    // ------------------------------------------------------------ editing

    /// After the graph is rearranged from outside the editor: the preview is
    /// stale and the wires are bent around nodes that have gone.
    fn after_edit(&mut self) {
        self.modified = true;
        self.stale = true;
        self.regenerate();
        self.apply_routing();
    }

    /// Route the wires, or straighten them, to match the Route box.
    fn apply_routing(&mut self) {
        if self.route_wires {
            let _ = nodez::ui::route_wires(&mut self.graph, &self.library, &self.editor.style);
        } else {
            self.graph.clear_routing();
        }
    }

    fn auto_layout(&mut self) {
        self.editor.checkpoint(&self.graph);
        match nodez::ui::auto_layout(&mut self.graph, &self.library, &self.editor.style) {
            Ok(()) => {
                // Columns alone still let a long wire pass under everything
                // between its ends.
                self.apply_routing();
                self.modified = true;
                self.frame_next = true;
                self.stale = true;
                self.status("Laid out by dependency depth.");
            }
            Err(e) => self.status_error(e.to_string()),
        }
    }

    fn undo(&mut self) {
        if self.editor.undo(&mut self.graph) {
            self.after_edit();
        }
    }

    fn redo(&mut self) {
        if self.editor.redo(&mut self.graph) {
            self.after_edit();
        }
    }

    // -------------------------------------------------------------- files

    fn save(&mut self) {
        if self.persistence.is_none() {
            return;
        }
        // The file is the whole graph, not whichever group is open in it.
        self.leave_all_groups();
        self.graph.set_view(Some(View {
            pan: self.editor.state.pan,
            zoom: self.editor.state.zoom,
        }));
        self.graph.name_templates(&self.library);
        let Some(persistence) = &self.persistence else {
            return;
        };
        match (persistence.save)(&self.graph).and_then(|text| files::write(&self.path, &text)) {
            Ok(path) => {
                self.modified = false;
                self.status(format!("Saved {path}"));
            }
            Err(e) => self.status_error(format!("Save failed: {e}")),
        }
    }

    fn new_graph(&mut self) {
        self.editor.checkpoint(&self.graph);
        self.graph.clear();
        self.editor.state.clear_selection();
        self.regenerate();
        self.modified = false;
        self.frame_next = true;
        self.stale = true;
        self.status("New graph.");
    }

    /// Do `what` now if nothing unsaved would be lost, or ask first.
    fn unless_unsaved(&mut self, what: Discard) {
        if self.modified {
            self.confirm = Some(what);
        } else {
            self.go_ahead(what);
        }
    }

    fn go_ahead(&mut self, what: Discard) {
        // A new or loaded graph replaces the document, not the group open in it.
        if !matches!(what, Discard::Close) {
            self.leave_all_groups();
        }
        match what {
            Discard::New => self.new_graph(),
            Discard::Load => self.load(),
            Discard::Close => self.may_close = true,
        }
    }

    /// The answer to the unsaved-changes question: save first, or not.
    fn answer(&mut self, save_first: bool) {
        let Some(what) = self.confirm.take() else {
            return;
        };
        if save_first {
            self.save();
            if self.modified {
                return; // the save failed, and says so in the status bar
            }
        }
        self.go_ahead(what);
    }

    fn load(&mut self) {
        let Some(persistence) = &self.persistence else {
            return;
        };
        match files::read(&self.path).and_then(|text| (persistence.load)(&text)) {
            Ok(mut graph) => {
                let repairs = graph.validate(&self.library);
                self.graph = graph;
                self.editor.clear_history();
                self.editor.state.clear_selection();
                self.modified = false;
                self.stale = true;
                self.regenerate();
                self.open_view();
                self.route_next = true;
                if repairs.is_clean() {
                    self.status(format!("Loaded {}", self.path));
                } else {
                    self.status_error(format!(
                        "Loaded with repairs: dropped {} node(s) and {} link(s).",
                        repairs.removed_nodes, repairs.removed_connections
                    ));
                }
            }
            Err(e) => self.status_error(format!("Load failed: {e}")),
        }
    }

    /// Write the generated text beside the graph file.
    fn write_preview(&mut self) {
        let path = std::path::PathBuf::from(&self.path).with_extension(&self.preview_extension);
        match files::write(&path.to_string_lossy(), &self.generated.text) {
            Ok(path) => self.status(format!("Wrote {path}")),
            Err(e) => self.status_error(format!("Write failed: {e}")),
        }
    }

    /// Do what one of the app's own views asked.
    fn apply(&mut self, cx: &mut EventContext, event: &AppEvent) {
        if let AppEvent::Path(path) = event {
            // Nothing else shows it, so nothing else needs telling.
            self.path = path.trim().to_owned();
            return;
        }
        match event {
            AppEvent::Path(_) => {}
            AppEvent::New => self.unless_unsaved(Discard::New),
            AppEvent::Undo => self.undo(),
            AppEvent::Redo => self.redo(),
            AppEvent::Load => self.unless_unsaved(Discard::Load),
            AppEvent::Save => self.save(),
            AppEvent::AutoLayout => self.auto_layout(),
            AppEvent::FrameAll => self.frame_next = true,
            AppEvent::Grid => self.editor.style.show_grid ^= true,
            AppEvent::Route => {
                self.route_wires ^= true;
                self.apply_routing();
            }
            AppEvent::Inspector => self.inspector_open ^= true,
            AppEvent::Unfilled => self.editor.style.show_missing_inputs ^= true,
            AppEvent::Scroll(mode) => {
                if let Some(mode) = SCROLL_MODES.get(*mode) {
                    self.editor.scroll_mode = *mode;
                }
            }
            AppEvent::BackTo(depth) => {
                while self.inside.len() > *depth {
                    self.leave_group();
                }
            }
            AppEvent::Add(template) => self.add_from_palette(*template),
            AppEvent::Fold(category) => {
                if !self.folded.remove(category) {
                    self.folded.insert(category.clone());
                }
            }
            AppEvent::Order => self.order_open ^= true,
            AppEvent::Copy => {
                // vizia built for Wayland as well keeps no clipboard on X11,
                // and says nothing of it.
                if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_none() {
                    self.status_error(
                        "Nothing copied: vizia has a clipboard on Wayland, not on X11.",
                    );
                } else {
                    match cx.set_clipboard(self.generated.text.clone()) {
                        Ok(()) => self.status("Copied to the clipboard."),
                        Err(e) => self.status_error(format!("Nothing copied: {e}")),
                    }
                }
            }
            AppEvent::Write => self.write_preview(),
            AppEvent::Answer(save_first) => self.answer(*save_first),
            AppEvent::Cancel => self.confirm = None,
        }
        self.stale = true;
        if self.may_close {
            cx.emit(WindowEvent::WindowClose);
        }
    }
}

impl<N: NodeData> EditorHost for EditorApp<N> {
    type Node = N;

    fn parts(&mut self) -> Parts<'_, N> {
        Parts {
            editor: &mut self.editor,
            library: &self.library,
            graph: &mut self.graph,
        }
    }

    fn respond(&mut self, cx: &mut EventContext, response: EditorResponse) {
        self.after_canvas(response);
        // The views are brought up to date once the canvas has let go of
        // the app.
        cx.emit(Sync);
    }
}

/// What the app's own views ask of it.
#[derive(Clone, Debug)]
enum AppEvent {
    New,
    Undo,
    Redo,
    Load,
    Save,
    Path(String),
    AutoLayout,
    FrameAll,
    Grid,
    Route,
    Inspector,
    Unfilled,
    Scroll(usize),
    /// Out of the groups open, to this depth.
    BackTo(usize),
    Add(TemplateId),
    Fold(String),
    Order,
    Copy,
    Write,
    /// To the unsaved-changes question: save first, or not.
    Answer(bool),
    Cancel,
}

/// The canvas did something: bring the rest up to date.
#[derive(Clone, Copy, Debug)]
struct Sync;

/// Where the app's events arrive, at the top of the window.
struct AppModel<N: NodeData> {
    app: Rc<RefCell<EditorApp<N>>>,
}

impl<N: NodeData> Model for AppModel<N> {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        let mut sync = false;
        event.map(|_: &Sync, meta| {
            meta.consume();
            sync = true;
        });
        event.map(|app_event: &AppEvent, meta| {
            meta.consume();
            self.app.borrow_mut().apply(cx, app_event);
            sync = true;
        });
        event.take(|command: Command<N>, _| {
            (command.0)(&mut self.app.borrow_mut());
            self.app.borrow_mut().stale = true;
            sync = true;
        });
        event.map(|window_event: &WindowEvent, meta| {
            // Hold a request to close the window while there are unsaved
            // changes, and ask about them instead.
            if let WindowEvent::WindowClose = window_event {
                let mut app = self.app.borrow_mut();
                if app.modified && !app.may_close {
                    app.confirm = Some(Discard::Close);
                    meta.consume();
                    sync = true;
                }
            }
        });
        if sync {
            EditorApp::sync(&self.app, cx);
        }
    }
}

impl<N: NodeData> std::fmt::Debug for EditorApp<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorApp")
            .field("title", &self.title)
            .field("path", &self.path)
            .field("nodes", &self.graph.node_count())
            .field("has_preview", &self.preview.is_some())
            .field("has_persistence", &self.persistence.is_some())
            .finish()
    }
}

/// "Ungrouped 3 nodes.", or with more than one group, "Ungrouped 2 groups
/// into 5 nodes."
fn ungrouped_message(groups: usize, nodes: usize) -> String {
    let count = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    if groups == 1 {
        format!("Ungrouped {}.", count(nodes, "node"))
    } else {
        format!(
            "Ungrouped {} into {}.",
            count(groups, "group"),
            count(nodes, "node")
        )
    }
}
