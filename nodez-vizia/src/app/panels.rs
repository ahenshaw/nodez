//! The app's pieces, each a vizia view, and the default arrangement of them.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use nodez::ecolor::Color32;
use nodez::{NodeData, NodeId};
use vizia::prelude::*;

use super::theme::Theme;
use super::{AppEvent, Discard, EditorApp, Signals};
use crate::NodeCanvas;

const SIDEBAR: f32 = 260.0;
const PREVIEW: f32 = 420.0;

/// The pieces of an [`EditorApp`]'s window, to arrange with
/// [`EditorApp::layout`]. Each builds a vizia view and returns its handle,
/// to size and place like any other.
pub struct Pieces<N: NodeData> {
    pub(super) app: Rc<RefCell<EditorApp<N>>>,
    pub(super) signals: Signals,
    pub(super) theme: Theme,
    /// Arranged by [`EditorApp::layout`], which has no inspector to hide.
    pub(super) custom: bool,
}

impl<N: NodeData> std::fmt::Debug for Pieces<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pieces").finish_non_exhaustive()
    }
}

impl<N: NodeData> Pieces<N> {
    /// The standard arrangement: toolbar along the top, status along the
    /// bottom, palette and inspector on the left, the preview on the right
    /// if there is one, and the canvas in what is left.
    pub fn default_layout(&self, cx: &mut Context) {
        let has_preview = self.app.borrow().preview.is_some();
        let inspector = self.signals.inspector;
        VStack::new(cx, |cx| {
            self.toolbar(cx);
            Divider::horizontal(cx);
            HStack::new(cx, |cx| {
                VStack::new(cx, |cx| {
                    Label::new(cx, "Nodes").class("heading");
                    Label::new(cx, "Click to add, or press Shift+A in the canvas.")
                        .class("caption")
                        .text_wrap(true)
                        .width(Stretch(1.0));
                    self.palette(cx);
                    Divider::horizontal(cx).display(inspector);
                    self.inspector(cx).display(inspector);
                })
                .width(Pixels(SIDEBAR))
                .height(Stretch(1.0))
                .gap(Pixels(4.0))
                .padding(Pixels(8.0))
                .padding_top(Pixels(6.0))
                .padding_bottom(Pixels(6.0));
                Divider::vertical(cx);
                self.canvas(cx);
                if has_preview {
                    Divider::vertical(cx);
                    self.preview(cx).width(Pixels(PREVIEW));
                }
            })
            .height(Stretch(1.0));
            Divider::horizontal(cx);
            self.status(cx);
        })
        .size(Stretch(1.0));
    }

    /// The node editor itself, filling what it is given.
    ///
    /// Every layout needs this one.
    pub fn canvas<'c>(&self, cx: &'c mut Context) -> Handle<'c, NodeCanvas<EditorApp<N>>> {
        let handle = NodeCanvas::new(cx, self.app.clone()).size(Stretch(1.0));
        self.app.borrow_mut().canvas = Some(handle.entity());
        handle
    }

    /// The toolbar, in a row. Anything added with [`EditorApp::toolbar`]
    /// comes last.
    pub fn toolbar<'c>(&self, cx: &'c mut Context) -> Handle<'c, HStack> {
        let s = self.signals;
        let (persistence, path, hook) = {
            let app = self.app.borrow();
            (
                app.persistence.is_some(),
                app.path.clone(),
                app.toolbar.clone(),
            )
        };
        let custom = self.custom;
        let app = self.app.clone();
        HStack::new(cx, move |cx| {
            button(cx, "New", AppEvent::New);
            Divider::vertical(cx);
            button(cx, "Undo", AppEvent::Undo).disabled(s.can_undo.map(|can| !can));
            button(cx, "Redo", AppEvent::Redo).disabled(s.can_redo.map(|can| !can));
            Divider::vertical(cx);
            if persistence {
                button(cx, "Load", AppEvent::Load);
                button(cx, "Save", AppEvent::Save);
                Textbox::new(cx, Signal::new(path.clone()))
                    .placeholder("graph.json")
                    .on_edit(|cx, text| cx.emit(AppEvent::Path(text)))
                    .width(Pixels(240.0));
                Divider::vertical(cx);
            }
            button(cx, "Auto layout", AppEvent::AutoLayout);
            button(cx, "Frame all", AppEvent::FrameAll);
            checkbox(cx, "Grid", s.grid, AppEvent::Grid);
            checkbox(cx, "Route", s.route, AppEvent::Route);
            if !custom {
                checkbox(cx, "Inspector", s.inspector, AppEvent::Inspector);
            }
            checkbox(cx, "Unfilled", s.unfilled, AppEvent::Unfilled);
            let modes = Signal::new(vec![
                "Scroll: auto".to_owned(),
                "Scroll: pan".to_owned(),
                "Scroll: zoom".to_owned(),
            ]);
            Select::new(cx, modes, s.scroll, true)
                .on_select(|cx, mode| cx.emit(AppEvent::Scroll(mode)))
                .width(Pixels(140.0));
            let app = app.clone();
            Binding::new(cx, s.revision, move |cx| breadcrumbs(cx, &app.borrow()));
            if let Some(hook) = &hook {
                Divider::vertical(cx);
                hook(cx);
            }
        })
        .gap(Pixels(6.0))
        .alignment(Alignment::Left)
        .height(Auto)
        .padding(Pixels(8.0))
        .padding_top(Pixels(5.0))
        .padding_bottom(Pixels(5.0))
    }

    /// The last message, a reminder of the keys, and the zoom.
    pub fn status<'c>(&self, cx: &'c mut Context) -> Handle<'c, HStack> {
        let s = self.signals;
        HStack::new(cx, move |cx| {
            Label::new(cx, s.status.map(|status| status.message.clone()))
                .class("small")
                .toggle_class("error", s.status.map(|status| status.error))
                .toggle_class("weak", s.status.map(|status| !status.error))
                .text_wrap(false)
                .text_overflow(TextOverflow::Ellipsis)
                .width(Stretch(1.0))
                .min_width(Pixels(0.0));
            Label::new(
                cx,
                "LMB select / box  \u{2022}  MMB or 2-finger pan  \u{2022}  wheel / ctrl+scroll zoom  \
                 \u{2022}  Shift+A add  \u{2022}  G grab  \u{2022}  X delete  \u{2022}  H collapse  \
                 \u{2022}  M mute  \u{2022}  Ctrl+drag cut  \u{2022}  Ctrl+G group  \u{2022}  Alt+G ungroup  \u{2022}  double-click to open",
            )
            .class("caption");
            Divider::vertical(cx);
            Label::new(cx, s.zoom.map(|zoom| format!("{:.0}%", zoom * 100.0)))
                .class("caption")
                .width(Pixels(40.0));
        })
        .gap(Pixels(8.0))
        .alignment(Alignment::Left)
        .height(Auto)
        .padding(Pixels(8.0))
        .padding_top(Pixels(4.0))
        .padding_bottom(Pixels(4.0))
    }

    /// What the preview callback generated, with Copy and Write buttons.
    /// Shows nothing useful without [`EditorApp::preview`].
    pub fn preview<'c>(&self, cx: &'c mut Context) -> Handle<'c, VStack> {
        let revision = self.signals.revision;
        let persistence = self.app.borrow().persistence.is_some();
        let app = self.app.clone();
        VStack::new(cx, move |cx| {
            HStack::new(cx, |cx| {
                Label::new(cx, "Generated").class("heading");
                Spacer::new(cx);
                if persistence {
                    button(cx, "Write", AppEvent::Write);
                }
                button(cx, "Copy", AppEvent::Copy);
            })
            .gap(Pixels(6.0))
            .alignment(Alignment::Left)
            .height(Auto);
            let problems = app.clone();
            Binding::new(cx, revision, move |cx| {
                for problem in &problems.borrow().generated.problems {
                    Label::new(cx, format!("\u{26A0} {problem}"))
                        .class("warning")
                        .text_wrap(true)
                        .width(Stretch(1.0));
                }
            });
            let app = app.clone();
            ScrollView::new(cx, move |cx| {
                let app = app.clone();
                Binding::new(cx, revision, move |cx| {
                    Label::new(cx, app.borrow().generated.text.clone())
                        .class("code")
                        .text_wrap(true)
                        .width(Stretch(1.0))
                        .padding(Pixels(6.0));
                });
            })
            .height(Stretch(1.0));
        })
        .height(Stretch(1.0))
        .gap(Pixels(6.0))
        .padding(Pixels(8.0))
        .padding_top(Pixels(6.0))
        .padding_bottom(Pixels(6.0))
    }

    /// A button for every node kind in the library, by category. Clicking
    /// one adds that node in the first free space near the middle of the
    /// view; clicking a category folds it.
    pub fn palette<'c>(&self, cx: &'c mut Context) -> Handle<'c, ScrollView> {
        let revision = self.signals.revision;
        let theme = self.theme;
        let app = self.app.clone();
        ScrollView::new(cx, move |cx| {
            let app = app.clone();
            Binding::new(cx, revision, move |cx| {
                let app = app.borrow();
                VStack::new(cx, |cx| {
                    for category in app.library.categories() {
                        let tint = theme.readable(
                            app.library
                                .category_color(category)
                                .unwrap_or(Color32::GRAY),
                        );
                        let open = !app.folded.contains(category);
                        let arrow = if open { "\u{25BE}" } else { "\u{25B8}" };
                        let name = category.to_owned();
                        HStack::new(cx, |cx| {
                            Label::new(cx, arrow).color(tinted(tint));
                            Label::new(cx, category.to_owned()).color(tinted(tint));
                        })
                        .class("fold")
                        .alignment(Alignment::Left)
                        .on_press(move |cx| cx.emit(AppEvent::Fold(name.clone())));
                        if !open {
                            continue;
                        }
                        for (id, template) in app.library.in_category(category) {
                            let label = template.label.clone();
                            Button::new(cx, move |cx| Label::new(cx, label.clone()))
                                .variant(ButtonVariant::Secondary)
                                .class("palette-entry")
                                .on_press(move |cx| cx.emit(AppEvent::Add(id)));
                        }
                    }
                })
                .gap(Pixels(3.0))
                .height(Auto)
                .padding_right(Pixels(12.0));
            });
        })
        .height(Stretch(1.0))
    }

    /// The traversal API, shown live for whichever node is active.
    pub fn inspector<'c>(&self, cx: &'c mut Context) -> Handle<'c, ScrollView> {
        let revision = self.signals.revision;
        let app = self.app.clone();
        let missing_color = tinted(self.app.borrow().editor.style.missing_input);
        ScrollView::new(cx, move |cx| {
            let app = app.clone();
            Binding::new(cx, revision, move |cx| {
                VStack::new(cx, |cx| inspect(cx, &app.borrow(), missing_color))
                    .gap(Pixels(3.0))
                    .height(Auto)
                    .padding_right(Pixels(12.0));
            });
        })
        .height(Stretch(1.0))
    }

    /// Ask before throwing away unsaved changes, over everything else.
    pub(super) fn confirm(&self, cx: &mut Context) {
        let confirm = self.signals.confirm;
        let app = self.app.clone();
        Binding::new(cx, confirm, move |cx| {
            let Some(what) = confirm.get() else {
                return;
            };
            let (path, persistence) = {
                let app = app.borrow();
                (app.path.clone(), app.persistence.is_some())
            };
            let doing = match what {
                Discard::New => "Starting a new graph".to_owned(),
                Discard::Load => format!("Loading {path}"),
                Discard::Close => "Closing the window".to_owned(),
            };
            // The veil takes the clicks meant for what is under it.
            VStack::new(cx, |cx| {
                VStack::new(cx, |cx| {
                    Label::new(cx, "Unsaved changes").class("heading");
                    Label::new(
                        cx,
                        format!(
                            "{doing} will lose the changes made since the graph was last saved."
                        ),
                    )
                    .text_wrap(true)
                    .width(Stretch(1.0));
                    HStack::new(cx, |cx| {
                        if persistence {
                            button(cx, "Save first", AppEvent::Answer(true));
                        }
                        button(cx, "Discard changes", AppEvent::Answer(false));
                        button(cx, "Cancel", AppEvent::Cancel);
                    })
                    .gap(Pixels(6.0))
                    .height(Auto);
                })
                .class("dialog");
            })
            .class("veil")
            .alignment(Alignment::Center)
            .size(Stretch(1.0))
            .position_type(PositionType::Absolute)
            .on_press_down(|_| {});
        });
    }
}

fn button<'c>(cx: &'c mut Context, text: &'static str, event: AppEvent) -> Handle<'c, Button> {
    Button::new(cx, |cx| Label::new(cx, text))
        .variant(ButtonVariant::Secondary)
        .on_press(move |cx| cx.emit(event.clone()))
}

fn checkbox(cx: &mut Context, text: &'static str, checked: Signal<bool>, event: AppEvent) {
    let id = format!("nodez-{}", text.to_lowercase());
    HStack::new(cx, |cx| {
        Checkbox::new(cx, checked)
            .on_toggle(move |cx| cx.emit(event.clone()))
            .id(id.clone());
        // The label names the box for a screen reader, and a click on it
        // toggles the box.
        Label::new(cx, text).describing(id);
    })
    .gap(Pixels(4.0))
    .alignment(Alignment::Left)
    .size(Auto);
}

fn tinted(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

/// Where you are, when you are inside a group. Clicking a step goes back
/// out to it.
fn breadcrumbs<N: NodeData>(cx: &mut Context, app: &EditorApp<N>) {
    if app.inside.is_empty() {
        return;
    }
    HStack::new(cx, |cx| {
        Divider::vertical(cx);
        link(cx, &app.path, AppEvent::BackTo(0));
        let names: Vec<String> = app
            .inside
            .iter()
            .map(|open| app.library.expect(open.template).label.clone())
            .collect();
        for (depth, name) in names.iter().enumerate() {
            Label::new(cx, "\u{203A}").class("weak");
            if depth + 1 == names.len() {
                Label::new(cx, name.clone());
            } else {
                link(cx, name, AppEvent::BackTo(depth + 1));
            }
        }
    })
    .gap(Pixels(6.0))
    .alignment(Alignment::Left)
    .size(Auto);
}

fn link(cx: &mut Context, text: &str, event: AppEvent) {
    let text = text.to_owned();
    Button::new(cx, move |cx| Label::new(cx, text.clone()))
        .class("link")
        .on_press(move |cx| cx.emit(event.clone()));
}

/// The inspector's contents.
fn inspect<N: NodeData>(cx: &mut Context, app: &EditorApp<N>, missing_color: Color) {
    let graph = &app.graph;
    let wrapped = |cx: &mut Context, text: String, class: &str| {
        Label::new(cx, text)
            .class(class)
            .text_wrap(true)
            .width(Stretch(1.0));
    };
    Label::new(cx, "Graph").class("heading");
    wrapped(
        cx,
        format!(
            "{} nodes, {} links, {} component(s)",
            graph.node_count(),
            graph.connection_count(),
            graph.components().len()
        ),
        "plain",
    );
    let contributing = &app.generated.contributing;
    if !contributing.is_empty() {
        wrapped(
            cx,
            format!(
                "{} of {} nodes feed the output",
                contributing.len(),
                graph.node_count()
            ),
            "caption",
        );
    }
    let missing = graph.missing_inputs(&app.library);
    if !missing.is_empty() {
        let nodes: HashSet<NodeId> = missing.iter().map(|s| s.node).collect();
        Label::new(
            cx,
            format!(
                "{} input(s) still to wire, on {} node(s)",
                missing.len(),
                nodes.len()
            ),
        )
        .class("small")
        .color(missing_color)
        .text_wrap(true)
        .width(Stretch(1.0));
    }
    Element::new(cx).height(Pixels(4.0));
    let Some(active) = app
        .editor
        .state
        .active
        .filter(|id| graph.contains_node(*id))
    else {
        Label::new(cx, "Select a node to inspect it.").class("weak");
        return;
    };
    let title = graph
        .node(active)
        .map(|n| n.title.clone())
        .unwrap_or_default();
    Label::new(cx, title);
    // What is wrong with this node, in words.
    let unwired: Vec<String> = graph
        .template_of(&app.library, active)
        .into_iter()
        .flat_map(|template| template.inputs.iter())
        .filter(|socket| graph.is_input_missing(&app.library, active, &socket.name))
        .map(|socket| socket.display().to_owned())
        .collect();
    if !unwired.is_empty() {
        Label::new(cx, format!("Needs a wire into: {}", unwired.join(", ")))
            .class("small")
            .color(missing_color)
            .text_wrap(true)
            .width(Stretch(1.0));
    }
    let lists: [(&str, Vec<NodeId>); 4] = [
        ("Depends on (direct)", graph.predecessors(active)),
        ("Depends on (all)", graph.ancestors(active).collect()),
        ("Used by (direct)", graph.successors(active)),
        ("Used by (all)", graph.descendants(active).collect()),
    ];
    for (heading, ids) in lists {
        Element::new(cx).height(Pixels(2.0));
        Label::new(cx, format!("{heading}: {}", ids.len())).class("caption");
        for id in ids {
            if let Some(node) = graph.node(id) {
                Label::new(cx, format!("  \u{2022} {}", node.title)).class("small");
            }
        }
    }
    Element::new(cx).height(Pixels(4.0));
    let arrow = if app.order_open {
        "\u{25BE}"
    } else {
        "\u{25B8}"
    };
    link(cx, &format!("{arrow} Evaluation order"), AppEvent::Order);
    if app.order_open {
        match graph.topological_order() {
            Ok(order) => {
                let dim = !contributing.is_empty();
                for (i, id) in order.iter().enumerate() {
                    let Some(node) = graph.node(*id) else {
                        continue;
                    };
                    let reaches = !dim || contributing.contains(id);
                    Label::new(cx, format!("{:>2}. {}", i + 1, node.title))
                        .class("mono")
                        .toggle_class("weak", !reaches);
                }
            }
            Err(e) => {
                Label::new(cx, e.to_string())
                    .class("small")
                    .class("error")
                    .text_wrap(true)
                    .width(Stretch(1.0));
            }
        }
    }
}
