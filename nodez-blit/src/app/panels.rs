//! The app's pieces, each built into whatever `Ui` it is given, and the
//! default arrangement of them.

use blit::{Id, Sides, Ui};
use blit_gui::rectangle::Rectangle;
use blit_gui::style::{Border, BorderRadius};
use blit_gui::text::{Text, TextOptions, TextWrap};
use blit_gui_widget::interact;
use blit_gui_widget::layout::absolute::{self, Sizing as Place};
use blit_gui_widget::layout::{Align, Justify, flex};
use blit_gui_widget::scroll::{Scroll, ScrollState};
use blit_gui_widget::text_input::TextInput;
use nodez::ecolor::Color32;
use nodez::{NodeData, NodeId, ScrollMode};

use super::widgets::{
    Flex, HEADING, SMALL, TEXT, Theme, button, checkbox, fill, label, link, paragraph, separator,
    space, spring, style,
};
use super::{Discard, EditorApp};
use crate::paint::{Canvas, color};

const SIDEBAR: f32 = 260.0;
const PREVIEW: f32 = 420.0;

impl<N: NodeData> EditorApp<N> {
    /// The standard arrangement: toolbar along the top, status along the
    /// bottom, palette and inspector on the left, the preview on the right
    /// if there is one, and the canvas in what is left.
    pub fn default_layout<C: Canvas + 'static>(&mut self, ui: Ui<'_, C>) {
        let theme = Theme::of(&self.editor.style);
        let mut root = ui.layout(flex::column().align(Align::Stretch));
        root.insert(fill(theme.panel));
        self.show_toolbar(root.child().item(flex::item()));
        separator(&mut root, &theme, false);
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
                label(&mut side, "Nodes", HEADING, theme.text);
                paragraph(
                    &mut side,
                    "Click to add, or press Shift+A in the canvas.",
                    SMALL,
                    theme.weak,
                );
                self.show_palette(side.child().item(flex::item().grow()));
                if self.inspector_open {
                    separator(&mut side, &theme, false);
                    self.show_inspector(side.child().item(flex::item().grow()));
                }
            }
            separator(&mut middle, &theme, true);
            self.show_canvas(middle.child().item(flex::item().grow()));
            if self.preview.is_some() {
                separator(&mut middle, &theme, true);
                self.show_preview(middle.child().item(flex::item().width(PREVIEW)));
            }
        }
        separator(&mut root, &theme, false);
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
        let theme = Theme::of(&self.editor.style);
        let mut row = ui
            .layout(flex::row().gap(6.0).align(Align::Center))
            .pad(Sides::xy(8.0, 5.0));
        if button(&mut row, &theme, "New", true) {
            self.unless_unsaved(Discard::New);
        }
        separator(&mut row, &theme, true);
        if button(&mut row, &theme, "Undo", self.editor.state.can_undo()) {
            self.undo();
        }
        if button(&mut row, &theme, "Redo", self.editor.state.can_redo()) {
            self.redo();
        }
        separator(&mut row, &theme, true);

        if self.persistence.is_some() {
            if button(&mut row, &theme, "Load", true) {
                self.unless_unsaved(Discard::Load);
            }
            if button(&mut row, &theme, "Save", true) {
                self.save();
            }
            self.path_field(&mut row, &theme);
            separator(&mut row, &theme, true);
        }

        if button(&mut row, &theme, "Auto layout", true) {
            self.auto_layout();
        }
        if button(&mut row, &theme, "Frame all", true) {
            self.frame_next = true;
        }
        checkbox(&mut row, &theme, "Grid", &mut self.editor.style.show_grid);
        if checkbox(&mut row, &theme, "Route", &mut self.route_wires) {
            self.apply_routing();
        }
        // Only the default layout has an inspector to hide.
        if self.layout.is_none() && !self.laying_out {
            checkbox(&mut row, &theme, "Inspector", &mut self.inspector_open);
        }
        checkbox(
            &mut row,
            &theme,
            "Unfilled",
            &mut self.editor.style.show_missing_inputs,
        );
        let scroll = match self.editor.scroll_mode {
            ScrollMode::Auto => "Scroll: auto",
            ScrollMode::Pan => "Scroll: pan",
            ScrollMode::Zoom => "Scroll: zoom",
        };
        if button(&mut row, &theme, scroll, true) {
            // Round the three, as a click on egui's dropdown would pick.
            self.editor.scroll_mode = match self.editor.scroll_mode {
                ScrollMode::Auto => ScrollMode::Pan,
                ScrollMode::Pan => ScrollMode::Zoom,
                ScrollMode::Zoom => ScrollMode::Auto,
            };
        }
        self.breadcrumbs(&mut row, &theme);
        if self.toolbar.is_some() {
            separator(&mut row, &theme, true);
            let ui = row.child().item(flex::item());
            self.hook(|app| &mut app.toolbar, ui);
        }
    }

    /// The file Load and Save use, typed in place.
    fn path_field<C: Canvas>(&mut self, row: &mut Flex<'_, C>, theme: &Theme) {
        let mut field = row
            .child()
            .item(flex::item().width(240.0).height(26.0))
            .layout(flex::row().align(Align::Stretch))
            .pad(Sides::xy(6.0, 0.0));
        field.insert(
            Rectangle::new()
                .background(color(theme.field))
                .border(Border::solid(1.0, color(theme.border)))
                .radius(BorderRadius::all(3.0)),
        );
        let response = field.child().item(flex::item().grow()).build(
            TextInput::new(&mut self.path_input)
                .style(style(TEXT, theme.text))
                .placeholder("graph.json")
                .placeholder_color(color(theme.weak))
                .cursor_background(color(theme.text))
                .selection_background(color(Color32::from_rgba_unmultiplied(
                    0x47, 0x72, 0xB3, 160,
                ))),
        );
        if response.changed {
            self.path = self.path_input.value().trim().to_owned();
        }
    }

    /// Where you are, when you are inside a group. Clicking a step goes back
    /// out to it.
    fn breadcrumbs<C: Canvas>(&mut self, row: &mut Flex<'_, C>, theme: &Theme) {
        if self.inside.is_empty() {
            return;
        }
        separator(row, theme, true);
        let mut back_to = None;
        if link(row, theme, &self.path) {
            back_to = Some(0);
        }
        let names: Vec<String> = self
            .inside
            .iter()
            .map(|open| self.library.expect(open.template).label.clone())
            .collect();
        for (depth, name) in names.iter().enumerate() {
            label(row, "\u{203A}", TEXT, theme.weak);
            if depth + 1 == names.len() {
                label(row, name, TEXT, theme.text);
            } else if link(row, theme, name) {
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
        let theme = Theme::of(&self.editor.style);
        let mut row = ui
            .layout(flex::row().gap(8.0).align(Align::Center))
            .pad(Sides::xy(8.0, 4.0));
        let message = if self.status.error {
            theme.error
        } else {
            theme.weak
        };
        {
            let mut left = row
                .child()
                .item(flex::item().grow())
                .layout(flex::row().align(Align::Center));
            label(&mut left, &self.status.message, SMALL, message);
        }
        label(
            &mut row,
            "LMB select / box  \u{2022}  MMB or 2-finger pan  \u{2022}  wheel / ctrl+scroll zoom  \
             \u{2022}  Shift+A add  \u{2022}  G grab  \u{2022}  X delete  \u{2022}  H collapse  \
             \u{2022}  M mute  \u{2022}  Ctrl+drag cut  \u{2022}  Ctrl+G group  \u{2022}  Alt+G ungroup  \u{2022}  double-click to open",
            SMALL,
            theme.weak,
        );
        separator(&mut row, &theme, true);
        label(
            &mut row,
            &format!("{:.0}%", self.editor.state.zoom * 100.0),
            SMALL,
            theme.weak,
        );
    }

    /// What the preview callback generated, with Copy and Write buttons.
    /// Shows nothing useful without [`EditorApp::preview`].
    pub fn show_preview<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = Theme::of(&self.editor.style);
        let mut column = ui
            .layout(flex::column().gap(6.0).align(Align::Stretch))
            .pad(Sides::xy(8.0, 6.0));
        {
            let mut head = column
                .child()
                .layout(flex::row().gap(6.0).align(Align::Center));
            label(&mut head, "Generated", HEADING, theme.text);
            spring(&mut head);
            if self.persistence.is_some() && button(&mut head, &theme, "Write", true) {
                self.write_preview();
            }
            if button(&mut head, &theme, "Copy", true) {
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
            paragraph(
                &mut column,
                &format!("\u{26A0} {problem}"),
                TEXT,
                theme.warn,
            );
        }
        let mut state = std::mem::take(&mut self.preview_scroll);
        let text = &self.generated.text;
        scrolled(
            &mut state,
            &theme,
            column.child().item(flex::item().grow()),
            |ui| {
                let mut body = ui
                    .layout(flex::column().align(Align::Stretch))
                    .pad(Sides::xy(6.0, 6.0));
                let code = style(13.0, theme.code).font(crate::MONOSPACE);
                body.child().insert(
                    Text::new(text.as_str())
                        .style(code)
                        .options(TextOptions::new().wrap(TextWrap::Word)),
                );
            },
        );
        self.preview_scroll = state;
    }

    /// A button for every node kind in the library, by category. Clicking
    /// one adds that node in the first free space near the middle of the
    /// view; clicking a category folds it.
    pub fn show_palette<C: Canvas>(&mut self, ui: Ui<'_, C>) {
        let theme = Theme::of(&self.editor.style);
        let mut chosen = None;
        let mut fold = None;
        let mut state = std::mem::take(&mut self.palette_scroll);
        let (library, folded) = (&self.library, &self.folded);
        scrolled(&mut state, &theme, ui, |ui| {
            let mut column = ui
                .layout(flex::column().gap(3.0).align(Align::Stretch))
                .pad(Sides::new().right(12.0));
            for category in library.categories() {
                let tint =
                    theme.readable(library.category_color(category).unwrap_or(Color32::GRAY));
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
                    label(&mut row, arrow, TEXT, tint);
                    label(&mut row, category, TEXT, tint);
                }
                if !open {
                    continue;
                }
                for (id, template) in library.in_category(category) {
                    if button_left(&mut column, &theme, &template.label) {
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
        let theme = Theme::of(&self.editor.style);
        let mut state = std::mem::take(&mut self.inspector_scroll);
        let mut toggle_order = false;
        let this = &*self;
        scrolled(&mut state, &theme, ui, |ui| {
            let mut column = ui
                .layout(flex::column().gap(3.0).align(Align::Stretch))
                .pad(Sides::new().right(12.0));
            label(&mut column, "Graph", HEADING, theme.text);
            let graph = &this.graph;
            paragraph(
                &mut column,
                &format!(
                    "{} nodes, {} links, {} component(s)",
                    graph.node_count(),
                    graph.connection_count(),
                    graph.components().len()
                ),
                TEXT,
                theme.text,
            );
            let contributing = &this.generated.contributing;
            if !contributing.is_empty() {
                let line = format!(
                    "{} of {} nodes feed the output",
                    contributing.len(),
                    graph.node_count()
                );
                paragraph(&mut column, &line, SMALL, theme.weak);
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
                paragraph(&mut column, &line, SMALL, this.editor.style.missing_input);
            }
            space(&mut column, 4.0);
            let Some(active) = this
                .editor
                .state
                .active
                .filter(|id| graph.contains_node(*id))
            else {
                label(
                    &mut column,
                    "Select a node to inspect it.",
                    TEXT,
                    theme.weak,
                );
                return;
            };
            let title = graph
                .node(active)
                .map(|n| n.title.clone())
                .unwrap_or_default();
            label(&mut column, &title, TEXT, theme.text);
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
                paragraph(&mut column, &line, SMALL, this.editor.style.missing_input);
            }
            let lists: [(&str, Vec<NodeId>); 4] = [
                ("Depends on (direct)", graph.predecessors(active)),
                ("Depends on (all)", graph.ancestors(active).collect()),
                ("Used by (direct)", graph.successors(active)),
                ("Used by (all)", graph.descendants(active).collect()),
            ];
            for (heading, ids) in lists {
                space(&mut column, 2.0);
                label(
                    &mut column,
                    &format!("{heading}: {}", ids.len()),
                    SMALL,
                    theme.weak,
                );
                for id in ids {
                    if let Some(node) = graph.node(id) {
                        label(
                            &mut column,
                            &format!("  \u{2022} {}", node.title),
                            SMALL,
                            theme.text,
                        );
                    }
                }
            }
            space(&mut column, 4.0);
            let arrow = if this.order_open {
                "\u{25BE}"
            } else {
                "\u{25B8}"
            };
            if link(&mut column, &theme, &format!("{arrow} Evaluation order")) {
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
                            let fill = if reaches { theme.text } else { theme.weak };
                            let line = format!("{:>2}. {}", i + 1, node.title);
                            column.child().insert(
                                Text::new(line.as_str())
                                    .style(style(SMALL, fill).font(crate::MONOSPACE)),
                            );
                        }
                    }
                    Err(e) => paragraph(&mut column, &e.to_string(), SMALL, theme.error),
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
        veil.insert(fill(Color32::from_black_alpha(120)));
        let mut dialog = veil
            .child()
            .item(flex::item().width(360.0))
            .layout(flex::column().gap(8.0).align(Align::Stretch))
            .pad(Sides::all(14.0));
        dialog.insert(
            Rectangle::new()
                .background(color(theme.panel))
                .border(Border::solid(1.0, color(theme.border)))
                .radius(BorderRadius::all(6.0)),
        );
        label(&mut dialog, "Unsaved changes", HEADING, theme.text);
        paragraph(
            &mut dialog,
            &format!("{doing} will lose the changes made since the graph was last saved."),
            TEXT,
            theme.text,
        );
        let mut answer = None;
        let mut buttons = dialog.child().layout(flex::row().gap(6.0));
        if self.persistence.is_some() && button(&mut buttons, theme, "Save first", true) {
            answer = Some(true);
        }
        if button(&mut buttons, theme, "Discard changes", true) {
            answer = Some(false);
        }
        if button(&mut buttons, theme, "Cancel", true) {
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

/// A palette entry: a full-width button with its label on the left.
fn button_left<C: Canvas>(parent: &mut Flex<'_, C>, theme: &Theme, text: &str) -> bool {
    let mut ui = parent.child();
    let press = ui.interact(interact::press());
    let background = if press.active {
        theme.pressed
    } else if press.hovered {
        theme.hover
    } else {
        theme.button
    };
    let mut body = ui
        .layout(flex::row().align(Align::Center))
        .pad(Sides::xy(10.0, 4.0));
    body.insert(
        Rectangle::new()
            .background(color(background))
            .border(Border::solid(1.0, color(theme.border)))
            .radius(BorderRadius::all(3.0)),
    );
    label(&mut body, text, TEXT, theme.text);
    press.clicked
}

/// `content` in a vertical scroll area filling `ui`, with a thin scrollbar.
fn scrolled<C: Canvas>(
    state: &mut ScrollState,
    theme: &Theme,
    ui: Ui<'_, C>,
    content: impl FnOnce(Ui<'_, C>),
) {
    let (track, thumb, active) = (theme.panel, theme.border, theme.weak);
    Scroll::new(state)
        .scroll_speed(1.5)
        .minimum_thumb_extent(24.0)
        .floating(true)
        .begin(ui)
        .content(content)
        .scrollbar(
            move |ui| {
                ui.constrain(blit::Constraints {
                    min: blit::Size::uniform(8.0),
                    max: blit::Size::uniform(f32::INFINITY),
                });
                let _ = track;
            },
            move |ui, held| {
                ui.layout(()).pad(2.0).child().insert(
                    Rectangle::new()
                        .background(color(if held { active } else { thumb }))
                        .radius(BorderRadius::all(3.0)),
                );
            },
        );
}
