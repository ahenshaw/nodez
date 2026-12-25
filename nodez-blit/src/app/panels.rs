//! The app's pieces, each built into whatever `Ui` it is given, and the
//! default arrangement of them.

use blit::{Id, Sides, Ui};
use blit_gui::color::Color;
use blit_gui::rectangle::Rectangle;
use blit_gui::style::{Border, BorderRadius};
use blit_gui::text::{Text, TextOptions, TextStyle, TextWrap};
use blit_gui_widget::interact;
use blit_gui_widget::layout::absolute::{self, Sizing as Place};
use blit_gui_widget::layout::{Align, Justify, flex};
use blit_kit::{
    Button, Checkbox, Dropdown, Flex, Label, Link, ScrollPanel, Separator, TextField, TextSize,
    Theme, space, spring,
};
use nodez::ecolor::Color32;
use nodez::{NodeData, NodeId, ScrollMode};

use super::theme::{self, readable};
use super::{Discard, EditorApp};
use crate::paint::{Canvas, color};

const SIDEBAR: f32 = 260.0;
const PREVIEW: f32 = 420.0;

impl<N: NodeData> EditorApp<N> {
    /// The standard arrangement: toolbar along the top, status along the
    /// bottom, palette and inspector on the left, the preview on the right
    /// if there is one, and the canvas in what is left.
    pub fn default_layout<C: Canvas + 'static>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut root = ui.layout(flex::column().align(Align::Stretch));
        root.insert(Rectangle::new().background(theme.surface));
        self.show_toolbar(root.child().item(flex::item()));
        root.child().build(Separator::new(&theme));
        {
            let mut middle = root
                .child()
                .item(flex::item().grow())
                .layout(flex::row().align(Align::Stretch));
            {
                let mut side = middle
                    .child()
                    .item(flex::item().width(SIDEBAR))
                    .layout(flex::column().gap(4.0).align(Align::Stretch))
                    .pad(Sides::xy(8.0, 6.0));
                side.child().build(Label::heading(&theme, "Nodes"));
                side.child().build(
                    Label::caption(&theme, "Click to add, or press Shift+A in the canvas.")
                        .wrap(true),
                );
                self.show_palette(side.child().item(flex::item().grow()));
                if self.inspector_open {
                    side.child().build(Separator::new(&theme));
                    self.show_inspector(side.child().item(flex::item().grow()));
                }
            }
            middle.child().build(Separator::new(&theme).vertical(true));
            self.show_canvas(middle.child().item(flex::item().grow()));
            if self.preview.is_some() {
                middle.child().build(Separator::new(&theme).vertical(true));
                self.show_preview(middle.child().item(flex::item().width(PREVIEW)));
            }
        }
        root.child().build(Separator::new(&theme));
        self.show_status(root.child().item(flex::item()));
        self.show_confirm(&mut root, &theme);
    }

    /// The node editor itself, filling `ui`, and everything that follows
    /// from an edit in it: the preview regenerated, wires rerouted, groups
    /// made and opened.
    ///
    /// Every layout needs this one.
    pub fn show_canvas<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        // A graph that arrives whole has never been past the router.
        if self.route_next {
            self.route_next = false;
            self.apply_routing();
        }
        if self.frame_next {
            self.frame_next = false;
            self.editor.fit_to_graph(&self.graph, &self.library);
        }
        // While a question is asked over it, the canvas only shows.
        self.editor.inert = self.confirm.is_some();
        let response = self.editor.show(ui, &self.library, &mut self.graph);
        self.after_canvas(response);
    }

    /// The toolbar, in a row. Anything added with [`EditorApp::toolbar`]
    /// comes last.
    pub fn show_toolbar<C: Canvas + 'static>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut row = ui
            .layout(flex::row().gap(6.0).align(Align::Center))
            .pad(Sides::xy(8.0, 5.0));
        if row.child().build(Button::new(&theme, "New")).clicked {
            self.unless_unsaved(Discard::New);
        }
        row.child().build(Separator::new(&theme).vertical(true));
        if row
            .child()
            .build(Button::new(&theme, "Undo").enabled(self.editor.state.can_undo()))
            .clicked
        {
            self.undo();
        }
        if row
            .child()
            .build(Button::new(&theme, "Redo").enabled(self.editor.state.can_redo()))
            .clicked
        {
            self.redo();
        }
        row.child().build(Separator::new(&theme).vertical(true));

        if self.persistence.is_some() {
            if row.child().build(Button::new(&theme, "Load")).clicked {
                self.unless_unsaved(Discard::Load);
            }
            if row.child().build(Button::new(&theme, "Save")).clicked {
                self.save();
            }
            self.path_field(&mut row, &theme);
            row.child().build(Separator::new(&theme).vertical(true));
        }

        if row
            .child()
            .build(Button::new(&theme, "Auto layout"))
            .clicked
        {
            self.auto_layout();
        }
        if row.child().build(Button::new(&theme, "Frame all")).clicked {
            self.frame_next = true;
        }
        row.child().build(Checkbox::new(
            &theme,
            &mut self.editor.style.show_grid,
            "Grid",
        ));
        if row
            .child()
            .build(Checkbox::new(&theme, &mut self.route_wires, "Route"))
        {
            self.apply_routing();
        }
        // Only the default layout has an inspector to hide.
        if self.layout.is_none() && !self.laying_out {
            row.child()
                .build(Checkbox::new(&theme, &mut self.inspector_open, "Inspector"));
        }
        row.child().build(Checkbox::new(
            &theme,
            &mut self.editor.style.show_missing_inputs,
            "Unfilled",
        ));
        const MODES: [ScrollMode; 3] = [ScrollMode::Auto, ScrollMode::Pan, ScrollMode::Zoom];
        let mut mode = MODES
            .iter()
            .position(|m| *m == self.editor.scroll_mode)
            .unwrap_or(0);
        let options = ["Scroll: auto", "Scroll: pan", "Scroll: zoom"];
        let menu = Dropdown::new(&theme, &mut self.scroll_menu, &options, &mut mode).width(130.0);
        if row.child().build(menu) {
            self.editor.scroll_mode = MODES[mode];
        }
        self.breadcrumbs(&mut row, &theme);
        if self.toolbar.is_some() {
            row.child().build(Separator::new(&theme).vertical(true));
            let ui = row.child().item(flex::item());
            self.hook(|app| &mut app.toolbar, ui);
        }
    }

    /// The file Load and Save use, typed in place.
    fn path_field<C: Canvas>(&mut self, row: &mut Flex<'_, C>, theme: &Theme) {
        let field = TextField::new(theme, &mut self.path_input)
            .placeholder("graph.json")
            .width(240.0);
        if row.child().build(field).changed {
            self.path = self.path_input.value().trim().to_owned();
        }
    }

    /// Where you are, when you are inside a group. Clicking a step goes back
    /// out to it.
    fn breadcrumbs<C: Canvas>(&mut self, row: &mut Flex<'_, C>, theme: &Theme) {
        if self.inside.is_empty() {
            return;
        }
        row.child().build(Separator::new(theme).vertical(true));
        let mut back_to = None;
        if row.child().build(Link::new(theme, &self.path)) {
            back_to = Some(0);
        }
        let names: Vec<String> = self
            .inside
            .iter()
            .map(|open| self.library.expect(open.template).label.clone())
            .collect();
        for (depth, name) in names.iter().enumerate() {
            row.child().build(Label::new(theme, "\u{203A}").weak(true));
            if depth + 1 == names.len() {
                row.child().build(Label::new(theme, name));
            } else if row.child().build(Link::new(theme, name)) {
                back_to = Some(depth + 1);
            }
        }
        if let Some(depth) = back_to {
            while self.inside.len() > depth {
                self.leave_group();
            }
        }
    }

    /// The last message, a reminder of the keys, and the zoom.
    pub fn show_status<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut row = ui
            .layout(flex::row().gap(8.0).align(Align::Center))
            .pad(Sides::xy(8.0, 4.0));
        let message = if self.status.error {
            theme.error
        } else {
            theme.text_weak
        };
        {
            let mut left = row
                .child()
                .item(flex::item().grow())
                .layout(flex::row().align(Align::Center));
            left.child().build(
                Label::new(&theme, &self.status.message)
                    .size(TextSize::Small)
                    .color(message),
            );
        }
        row.child().build(Label::caption(
            &theme,
            "LMB select / box  \u{2022}  MMB or 2-finger pan  \u{2022}  wheel / ctrl+scroll zoom  \
             \u{2022}  Shift+A add  \u{2022}  G grab  \u{2022}  X delete  \u{2022}  H collapse  \
             \u{2022}  M mute  \u{2022}  Ctrl+drag cut  \u{2022}  Ctrl+G group  \u{2022}  Alt+G ungroup  \u{2022}  double-click to open",
        ));
        row.child().build(Separator::new(&theme).vertical(true));
        let zoom = format!("{:.0}%", self.editor.state.zoom * 100.0);
        row.child().build(Label::caption(&theme, &zoom));
    }

    /// What the preview callback generated, with Copy and Write buttons.
    /// Shows nothing useful without [`EditorApp::preview`].
    pub fn show_preview<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut column = ui
            .layout(flex::column().gap(6.0).align(Align::Stretch))
            .pad(Sides::xy(8.0, 6.0));
        {
            let mut head = column
                .child()
                .layout(flex::row().gap(6.0).align(Align::Center));
            head.child().build(Label::heading(&theme, "Generated"));
            spring(&mut head);
            if self.persistence.is_some()
                && head.child().build(Button::new(&theme, "Write")).clicked
            {
                self.write_preview();
            }
            if head.child().build(Button::new(&theme, "Copy")).clicked {
                head.context_mut().copy(&self.generated.text);
                // blit's desktop runner has no clipboard on X11.
                if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_none() {
                    self.status_error(
                        "Nothing copied: blit has a clipboard on Wayland and macOS, not on X11.",
                    );
                } else {
                    self.status("Copied to the clipboard.");
                }
            }
        }
        for problem in &self.generated.problems {
            let line = format!("\u{26A0} {problem}");
            column
                .child()
                .build(Label::new(&theme, &line).color(theme.warning).wrap(true));
        }
        let mut state = std::mem::take(&mut self.preview_scroll);
        let text = &self.generated.text;
        ScrollPanel::new(&theme, &mut state).show(column.child().item(flex::item().grow()), |ui| {
            let mut body = ui
                .layout(flex::column().align(Align::Stretch))
                .pad(Sides::xy(6.0, 6.0));
            let code = style(13.0, theme::code(&theme)).font(crate::MONOSPACE);
            body.child().insert(
                Text::new(text.as_str())
                    .style(code)
                    .options(TextOptions::new().wrap(TextWrap::Word)),
            );
        });
        self.preview_scroll = state;
    }

    /// A button for every node kind in the library, by category. Clicking
    /// one adds that node in the first free space near the middle of the
    /// view; clicking a category folds it.
    pub fn show_palette<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut chosen = None;
        let mut fold = None;
        let mut state = std::mem::take(&mut self.palette_scroll);
        let (library, folded) = (&self.library, &self.folded);
        ScrollPanel::new(&theme, &mut state).show(ui, |ui| {
            let mut column = ui
                .layout(flex::column().gap(3.0).align(Align::Stretch))
                .pad(Sides::new().right(12.0));
            for category in library.categories() {
                let tint = readable(
                    &theme,
                    library.category_color(category).unwrap_or(Color32::GRAY),
                );
                let open = !folded.contains(category);
                let arrow = if open { "\u{25BE}" } else { "\u{25B8}" };
                {
                    let mut header = column.child();
                    let press = header.interact(interact::press());
                    if press.clicked {
                        fold = Some(category.to_owned());
                    }
                    let mut row = header
                        .layout(flex::row().gap(6.0).align(Align::Center))
                        .pad(Sides::xy(2.0, 4.0));
                    row.child().build(Label::new(&theme, arrow).color(tint));
                    row.child().build(Label::new(&theme, category).color(tint));
                }
                if !open {
                    continue;
                }
                for (id, template) in library.in_category(category) {
                    let entry = Button::new(&theme, &template.label).left_aligned(true);
                    if column.child().build(entry).clicked {
                        chosen = Some(id);
                    }
                }
            }
        });
        self.palette_scroll = state;
        if let Some(category) = fold
            && !self.folded.remove(&category)
        {
            self.folded.insert(category);
        }
        if let Some(template) = chosen {
            self.add_from_palette(template);
        }
    }

    /// The traversal API, shown live for whichever node is active.
    pub fn show_inspector<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = theme::of(&self.editor.style);
        let mut state = std::mem::take(&mut self.inspector_scroll);
        let mut toggle_order = false;
        let this = &*self;
        ScrollPanel::new(&theme, &mut state).show(ui, |ui| {
            let mut column = ui
                .layout(flex::column().gap(3.0).align(Align::Stretch))
                .pad(Sides::new().right(12.0));
            column.child().build(Label::heading(&theme, "Graph"));
            let graph = &this.graph;
            let counts = format!(
                "{} nodes, {} links, {} component(s)",
                graph.node_count(),
                graph.connection_count(),
                graph.components().len()
            );
            column.child().build(Label::new(&theme, &counts).wrap(true));
            let contributing = &this.generated.contributing;
            if !contributing.is_empty() {
                let line = format!(
                    "{} of {} nodes feed the output",
                    contributing.len(),
                    graph.node_count()
                );
                column
                    .child()
                    .build(Label::caption(&theme, &line).wrap(true));
            }
            let missing = graph.missing_inputs(&this.library);
            if !missing.is_empty() {
                let nodes: std::collections::HashSet<NodeId> =
                    missing.iter().map(|s| s.node).collect();
                let line = format!(
                    "{} input(s) still to wire, on {} node(s)",
                    missing.len(),
                    nodes.len()
                );
                column
                    .child()
                    .build(caution(&theme, &line, this.editor.style.missing_input));
            }
            space(&mut column, 4.0);
            let Some(active) = this
                .editor
                .state
                .active
                .filter(|id| graph.contains_node(*id))
            else {
                column
                    .child()
                    .build(Label::new(&theme, "Select a node to inspect it.").weak(true));
                return;
            };
            let title = graph
                .node(active)
                .map(|n| n.title.clone())
                .unwrap_or_default();
            column.child().build(Label::new(&theme, &title));
            // What is wrong with this node, in words.
            let unwired: Vec<String> = graph
                .template_of(&this.library, active)
                .into_iter()
                .flat_map(|template| template.inputs.iter())
                .filter(|socket| graph.is_input_missing(&this.library, active, &socket.name))
                .map(|socket| socket.display().to_owned())
                .collect();
            if !unwired.is_empty() {
                let line = format!("Needs a wire into: {}", unwired.join(", "));
                column
                    .child()
                    .build(caution(&theme, &line, this.editor.style.missing_input));
            }
            let lists: [(&str, Vec<NodeId>); 4] = [
                ("Depends on (direct)", graph.predecessors(active)),
                ("Depends on (all)", graph.ancestors(active).collect()),
                ("Used by (direct)", graph.successors(active)),
                ("Used by (all)", graph.descendants(active).collect()),
            ];
            for (heading, ids) in lists {
                space(&mut column, 2.0);
                let count = format!("{heading}: {}", ids.len());
                column.child().build(Label::caption(&theme, &count));
                for id in ids {
                    if let Some(node) = graph.node(id) {
                        let line = format!("  \u{2022} {}", node.title);
                        column
                            .child()
                            .build(Label::new(&theme, &line).size(TextSize::Small));
                    }
                }
            }
            space(&mut column, 4.0);
            let arrow = if this.order_open {
                "\u{25BE}"
            } else {
                "\u{25B8}"
            };
            let order = format!("{arrow} Evaluation order");
            if column.child().build(Link::new(&theme, &order)) {
                toggle_order = true;
            }
            if this.order_open {
                match graph.topological_order() {
                    Ok(order) => {
                        let dim = !contributing.is_empty();
                        for (i, id) in order.iter().enumerate() {
                            let Some(node) = graph.node(*id) else {
                                continue;
                            };
                            let reaches = !dim || contributing.contains(id);
                            let fill = if reaches { theme.text } else { theme.text_weak };
                            let line = format!("{:>2}. {}", i + 1, node.title);
                            column.child().insert(
                                Text::new(line.as_str())
                                    .style(style(theme.small_size, fill).font(crate::MONOSPACE)),
                            );
                        }
                    }
                    Err(e) => {
                        let line = e.to_string();
                        let error = Label::new(&theme, &line).size(TextSize::Small);
                        column.child().build(error.color(theme.error).wrap(true));
                    }
                }
            }
        });
        self.inspector_scroll = state;
        if toggle_order {
            self.order_open = !self.order_open;
        }
    }

    /// Ask before throwing away unsaved changes, over everything else.
    fn show_confirm<C: Canvas>(&mut self, root: &mut Flex<'_, C>, theme: &Theme) {
        let Some(what) = self.confirm else {
            return;
        };
        let doing = match what {
            Discard::New => "Starting a new graph".to_owned(),
            Discard::Load => format!("Loading {}", self.path),
            Discard::Close => "Closing the window".to_owned(),
        };
        let mut veil = root
            .place(
                Id::ROOT,
                absolute::place().width(Place::full()).height(Place::full()),
            )
            .z_index(10)
            .layout(flex::column().align(Align::Center).justify(Justify::Center));
        // The veil takes the clicks meant for what is under it.
        veil.interact(interact::press());
        veil.insert(Rectangle::new().background(color(Color32::from_black_alpha(120))));
        let mut dialog = veil
            .child()
            .item(flex::item().width(360.0))
            .layout(flex::column().gap(8.0).align(Align::Stretch))
            .pad(Sides::all(14.0));
        dialog.insert(
            Rectangle::new()
                .background(theme.surface)
                .border(Border::solid(theme.border_width, theme.border))
                .radius(BorderRadius::all(6.0)),
        );
        dialog
            .child()
            .build(Label::heading(theme, "Unsaved changes"));
        let warning = format!("{doing} will lose the changes made since the graph was last saved.");
        dialog.child().build(Label::new(theme, &warning).wrap(true));
        let mut answer = None;
        let mut buttons = dialog.child().layout(flex::row().gap(6.0));
        if self.persistence.is_some()
            && buttons
                .child()
                .build(Button::new(theme, "Save first"))
                .clicked
        {
            answer = Some(true);
        }
        if buttons
            .child()
            .build(Button::new(theme, "Discard changes"))
            .clicked
        {
            answer = Some(false);
        }
        if buttons.child().build(Button::new(theme, "Cancel")).clicked {
            self.confirm = None;
        }
        if let Some(save_first) = answer {
            self.answer(save_first);
        }
        if self.may_close {
            // The window closes on the next build.
            buttons.request_frame();
        }
    }
}

/// Small wrapped text in the color the editor marks unwired inputs with.
fn caution<'a>(theme: &'a Theme, text: &'a str, fill: Color32) -> Label<'a> {
    Label::new(theme, text)
        .size(TextSize::Small)
        .color(color(fill))
        .wrap(true)
}

fn style(size: f32, fill: Color) -> TextStyle<'static> {
    TextStyle::new().size(size).color(fill)
}
