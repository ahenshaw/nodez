//! Driving the editor with synthetic input, one event at a time as vizia
//! delivers them, without a window.

use std::collections::HashSet;
use std::time::Duration;

use super::input::{Key, Modifiers, MouseButton};
use nodez::ecolor::Color32;
use nodez::emath::{Pos2, pos2, vec2};
use nodez::ui::node_size;
use nodez::{
    ConnectError, EditorAction, Graph, NodeId, NodeLibrary, NodeTemplate, SocketKind, SocketSpec,
    Value, Widget,
};

use super::input::Event;
use super::{EditTarget, EditorResponse, Field, Frame, NodeEditor, Popup, Slot, Target};

/// An editor with its library and graph, and a clock.
struct Rig {
    library: NodeLibrary,
    graph: Graph,
    editor: NodeEditor,
    now: Duration,
    nodes: [NodeId; 3],
}

/// Two sources of a number and a sink that takes one, side by side.
fn rig() -> Rig {
    let mut library = NodeLibrary::new();
    let number = library.types.add("Number", Color32::GRAY);
    let text = library.types.add("Text", Color32::WHITE);
    let source = library
        .register(NodeTemplate::new("source", "Source").output(SocketSpec::new("out", number)));
    let sink = library.register(
        NodeTemplate::new("sink", "Sink")
            .input(SocketSpec::new("in", number))
            .input(SocketSpec::new("label", text))
            .input(
                SocketSpec::new("gain", number)
                    .editable(Widget::float())
                    .default_value(1.0),
            ),
    );
    let mut graph = Graph::new();
    let a = graph.add_node(&library, source, pos2(0.0, 0.0));
    let b = graph.add_node(&library, source, pos2(0.0, 200.0));
    let c = graph.add_node(&library, sink, pos2(400.0, 0.0));
    let mut editor = NodeEditor::new();
    editor.size = vec2(1000.0, 600.0);
    editor.fit_pending = false;
    Rig {
        library,
        graph,
        editor,
        now: Duration::from_secs(10),
        nodes: [a, b, c],
    }
}

impl Rig {
    /// One build with one event in it.
    fn event(&mut self, event: Event) -> EditorResponse {
        // Far enough apart that no two presses make a double-click, unless
        // the test says so.
        self.now += Duration::from_secs(1);
        self.build(event)
    }

    fn build(&mut self, event: Event) -> EditorResponse {
        let before = self.editor.frame_start(&self.graph);
        let mut out = Frame::default();
        self.editor.handle(
            event,
            true,
            self.now,
            &self.library,
            &mut self.graph,
            &mut out,
        );
        self.editor.frame_end(before, out, &mut self.graph)
    }

    fn socket(&self, node: NodeId, kind: SocketKind, name: &str) -> Pos2 {
        let geoms = self.editor.geometries(&self.library, &self.graph);
        geoms
            .iter()
            .find(|g| g.id == node)
            .unwrap()
            .socket_named(kind, name)
            .unwrap()
            .center
    }

    fn header(&self, node: NodeId) -> Pos2 {
        let geoms = self.editor.geometries(&self.library, &self.graph);
        geoms.iter().find(|g| g.id == node).unwrap().header.center()
    }

    fn press(&mut self, at: Pos2, modifiers: Modifiers) -> EditorResponse {
        self.event(Event::Down {
            at,
            button: MouseButton::Primary,
            modifiers,
        })
    }

    fn release(&mut self, at: Pos2) -> EditorResponse {
        self.event(Event::Up {
            at,
            button: MouseButton::Primary,
        })
    }

    fn moved(&mut self, at: Pos2) -> EditorResponse {
        self.event(Event::Move {
            at,
            modifiers: Modifiers::NONE,
        })
    }

    /// Press at `from`, move to `to`, let go there; what every build did.
    fn drag_with(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) -> EditorResponse {
        let mut all = EditorResponse::default();
        for response in [
            self.moved(from),
            self.press(from, modifiers),
            self.moved(to),
            self.release(to),
        ] {
            all.changed |= response.changed;
            all.actions.extend(response.actions);
        }
        all
    }

    fn drag(&mut self, from: Pos2, to: Pos2) -> EditorResponse {
        self.drag_with(from, to, Modifiers::NONE)
    }

    fn double_click(&mut self, at: Pos2) -> EditorResponse {
        self.moved(at);
        let mut last = EditorResponse::default();
        for _ in 0..2 {
            self.now += Duration::from_millis(80);
            let down = self.build(Event::Down {
                at,
                button: MouseButton::Primary,
                modifiers: Modifiers::NONE,
            });
            self.now += Duration::from_millis(40);
            let up = self.build(Event::Up {
                at,
                button: MouseButton::Primary,
            });
            last.actions
                .extend(down.actions.into_iter().chain(up.actions));
        }
        last
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> EditorResponse {
        self.event(Event::Key { key, modifiers })
    }

    /// Put each of a node's value fields where it is drawn, as a frame does.
    fn note_fields(&mut self, node: NodeId) {
        let geoms = self.editor.geometries(&self.library, &self.graph);
        let geom = geoms.iter().find(|g| g.id == node).unwrap();
        for row in &geom.rows {
            if let nodez::ui::RowKind::Input(index) = row.kind {
                let field = Field {
                    node,
                    slot: Slot::Input(index),
                    part: 0,
                };
                self.editor.hits.push((row.rect, Target::Field(field)));
            }
        }
    }

    fn gain(&self) -> f64 {
        let [.., c] = self.nodes;
        self.graph
            .node(c)
            .unwrap()
            .input_value("gain")
            .map_or(1.0, |v| v.as_f64().unwrap())
    }
}

fn row_center(rig: &Rig, node: NodeId, index: usize) -> Pos2 {
    let geoms = rig.editor.geometries(&rig.library, &rig.graph);
    let geom = geoms.iter().find(|g| g.id == node).unwrap();
    geom.rows
        .iter()
        .find(|r| r.kind == nodez::ui::RowKind::Input(index))
        .unwrap()
        .rect
        .center()
}

#[test]
fn dragging_between_sockets_connects_them() {
    let mut rig = rig();
    let [a, _, c] = rig.nodes;
    let from = rig.socket(a, SocketKind::Output, "out");
    let to = rig.socket(c, SocketKind::Input, "in");
    let response = rig.drag(from, to);
    assert!(response.changed);
    assert_eq!(rig.graph.link_into(c, "in").map(|l| l.from.node), Some(a));
}

#[test]
fn an_incompatible_socket_refuses_the_wire() {
    let mut rig = rig();
    let [a, _, c] = rig.nodes;
    let from = rig.socket(a, SocketKind::Output, "out");
    let to = rig.socket(c, SocketKind::Input, "label");
    let response = rig.drag(from, to);
    assert!(!response.changed);
    assert_eq!(rig.graph.connection_count(), 0);
    assert!(matches!(
        response.actions.as_slice(),
        [EditorAction::ConnectionRejected(
            ConnectError::TypeMismatch { .. }
        )]
    ));
}

#[test]
fn picking_a_wire_up_and_dropping_it_on_nothing_offers_what_could_take_it() {
    let mut rig = rig();
    let [a, _, c] = rig.nodes;
    rig.graph
        .connect(&rig.library, (a, "out"), (c, "in"))
        .unwrap();
    let from = rig.socket(c, SocketKind::Input, "in");
    rig.drag(from, from + vec2(-100.0, 150.0));
    assert_eq!(
        rig.graph.connection_count(),
        0,
        "the wire came off the input"
    );
    let Some(Popup::AddMenu {
        link: Some(link), ..
    }) = &rig.editor.state.popup
    else {
        panic!("no link search: {:?}", rig.editor.state.popup);
    };
    assert_eq!(link.anchor.node, a);

    // Enter on "sink" adds one, wired to the source the wire still hangs from.
    let mut out = Frame::default();
    rig.editor
        .pick_highlighted("sink", &mut rig.graph, &rig.library, &mut out);
    let added = rig
        .graph
        .node_ids()
        .find(|id| ![a, c].contains(id) && *id != rig.nodes[1])
        .unwrap();
    assert_eq!(
        rig.graph.link_into(added, "in").map(|l| l.from.node),
        Some(a)
    );
    assert!(rig.editor.state.popup.is_none());
}

#[test]
fn dragging_a_node_moves_the_selection_by_the_pointer_over_the_zoom() {
    let mut rig = rig();
    let [a, b, _] = rig.nodes;
    rig.editor.state.zoom = 2.0;
    rig.editor.state.selection = HashSet::from([a, b]);
    let header = rig.header(a);
    let before = rig.graph.node(b).unwrap().position;
    rig.drag(header, header + vec2(40.0, 20.0));
    assert_eq!(
        rig.graph.node(b).unwrap().position,
        before + vec2(20.0, 10.0)
    );
    assert_eq!(rig.editor.state.active, Some(a));
}

#[test]
fn undo_puts_a_dragged_node_back_and_redo_moves_it_again() {
    let mut rig = rig();
    let [a, ..] = rig.nodes;
    let header = rig.header(a);
    let before = rig.graph.node(a).unwrap().position;
    rig.drag(header, header + vec2(50.0, 0.0));
    let after = rig.graph.node(a).unwrap().position;
    assert_ne!(before, after);

    let ctrl = Modifiers::CONTROL;
    assert!(rig.key(Key::Character('z'), ctrl).changed);
    assert_eq!(rig.graph.node(a).unwrap().position, before);
    rig.key(
        Key::Character('Z'),
        Modifiers::new(true, true, false, false),
    );
    assert_eq!(rig.graph.node(a).unwrap().position, after);
}

#[test]
fn box_select_takes_what_it_touches() {
    let mut rig = rig();
    let [a, b, c] = rig.nodes;
    rig.editor.state.selection = HashSet::from([c]);
    rig.editor.state.active = Some(c);
    let geoms = rig.editor.geometries(&rig.library, &rig.graph);
    let rect = |id| geoms.iter().find(|g| g.id == id).unwrap().rect;
    let start = rect(a).left_top() - vec2(20.0, 20.0);
    let end = rect(b).center();
    rig.drag(start, end);
    assert_eq!(rig.editor.state.selection, HashSet::from([a, b]));
    assert_eq!(rig.editor.state.active, None);
}

#[test]
fn a_ctrl_drag_cuts_the_wires_it_crosses() {
    let mut rig = rig();
    let [a, b, c] = rig.nodes;
    rig.graph
        .connect(&rig.library, (a, "out"), (c, "in"))
        .unwrap();
    let from = rig.socket(a, SocketKind::Output, "out");
    let to = rig.socket(c, SocketKind::Input, "in");
    let middle = from + (to - from) * 0.5;
    let response = rig.drag_with(
        middle - vec2(0.0, 40.0),
        middle + vec2(0.0, 40.0),
        Modifiers::CONTROL,
    );
    assert!(response.changed);
    assert_eq!(rig.graph.connection_count(), 0);
    assert!(
        rig.graph.contains_node(b),
        "cutting selects nothing and deletes no node"
    );
}

#[test]
fn double_clicking_a_socket_or_a_wire_disconnects_it() {
    let mut rig = rig();
    let [a, b, c] = rig.nodes;
    rig.graph
        .connect(&rig.library, (a, "out"), (c, "in"))
        .unwrap();
    rig.double_click(rig.socket(a, SocketKind::Output, "out"));
    assert_eq!(rig.graph.connection_count(), 0);

    rig.graph
        .connect(&rig.library, (b, "out"), (c, "in"))
        .unwrap();
    let from = rig.socket(b, SocketKind::Output, "out");
    let to = rig.socket(c, SocketKind::Input, "in");
    let curve = nodez::ui::wire_path(from, to, &[], &rig.editor.style, rig.editor.state.zoom);
    let on_wire = nodez::ui::bezier_point(&curve[0], 0.5);
    rig.double_click(on_wire);
    assert_eq!(rig.graph.connection_count(), 0);
}

#[test]
fn double_clicking_a_header_renames_and_the_body_opens_a_group() {
    let mut rig = rig();
    let [a, ..] = rig.nodes;
    rig.double_click(rig.header(a));
    assert!(rig.editor.editing(EditTarget::Rename(a)));

    rig.editor.state.editing = None;
    let geoms = rig.editor.geometries(&rig.library, &rig.graph);
    let body = geoms.iter().find(|g| g.id == a).unwrap().body.center();
    let response = rig.double_click(body);
    assert!(response.any(|r| matches!(r, EditorAction::EnterGroup(n) if *n == a)));
}

#[test]
fn a_number_dragged_sideways_changes_by_its_speed() {
    let mut rig = rig();
    let [.., c] = rig.nodes;
    rig.note_fields(c);
    let field = row_center(&rig, c, 2);
    let response = rig.drag(field, field + vec2(50.0, 0.0));
    // Widget::float() moves 0.01 a point, whatever the zoom.
    assert!((rig.gain() - 1.5).abs() < 1e-9, "{}", rig.gain());
    assert!(response.any(|a| matches!(a, EditorAction::InputChanged { .. })));
    assert_eq!(
        rig.graph.node(c).unwrap().position,
        pos2(400.0, 0.0),
        "the node stays put"
    );

    // One step back undoes the whole drag.
    rig.key(Key::Character('z'), Modifiers::CONTROL);
    assert_eq!(rig.gain(), 1.0);
}

#[test]
fn a_number_clicked_without_dragging_is_typed_in() {
    let mut rig = rig();
    let [.., c] = rig.nodes;
    rig.note_fields(c);
    let field = row_center(&rig, c, 2);
    rig.press(field, Modifiers::NONE);
    rig.release(field);
    let editing = rig.editor.state.editing.take().expect("typing");
    assert_eq!(editing.text, "1");
    let mut editing = editing;
    editing.text = "2.25".to_owned();
    let mut out = Frame::default();
    rig.editor
        .finish_edit(editing, true, &mut rig.graph, &rig.library, &mut out);
    assert_eq!(rig.gain(), 2.25);
}

#[test]
fn keys_collapse_mute_duplicate_and_delete_the_selection() {
    let mut rig = rig();
    let [a, ..] = rig.nodes;
    rig.editor.state.select_only(a);
    rig.key(Key::Character('h'), Modifiers::NONE);
    rig.key(Key::Character('m'), Modifiers::NONE);
    let node = rig.graph.node(a).unwrap();
    assert!(node.collapsed && node.muted);

    let response = rig.key(Key::Character('D'), Modifiers::SHIFT);
    assert!(response.any(|r| matches!(r, EditorAction::NodeAdded(_))));
    assert_eq!(rig.graph.node_count(), 4);
    assert!(
        !rig.editor.state.is_selected(a),
        "the copy is selected instead"
    );

    let response = rig.key(Key::Character('x'), Modifiers::NONE);
    assert!(response.changed);
    assert_eq!(rig.graph.node_count(), 3);
}

#[test]
fn g_grabs_and_escape_puts_back() {
    let mut rig = rig();
    let [a, ..] = rig.nodes;
    rig.editor.state.select_only(a);
    let start = pos2(500.0, 300.0);
    let before = rig.graph.node(a).unwrap().position;
    rig.moved(start);
    rig.key(Key::Character('g'), Modifiers::NONE);
    rig.moved(start + vec2(30.0, 0.0));
    assert_ne!(rig.graph.node(a).unwrap().position, before);
    let response = rig.key(Key::Escape, Modifiers::NONE);
    assert_eq!(rig.graph.node(a).unwrap().position, before);
    assert!(
        !response.any(|r| matches!(r, EditorAction::LeaveGroup)),
        "Escape ended the grab first"
    );

    let response = rig.key(Key::Escape, Modifiers::NONE);
    assert!(response.any(|r| matches!(r, EditorAction::LeaveGroup)));
}

#[test]
fn shift_a_opens_the_add_menu_where_the_pointer_is() {
    let mut rig = rig();
    let at = pos2(700.0, 500.0);
    rig.moved(at);
    rig.key(Key::Character('A'), Modifiers::SHIFT);
    assert!(matches!(rig.editor.state.popup, Some(Popup::AddMenu { at: p, .. }) if p == at));
    assert!(rig.editor.editing(EditTarget::Search));
    // Letters now go to the search box, not to the shortcuts.
    rig.key(Key::Character('x'), Modifiers::NONE);
    assert_eq!(rig.graph.node_count(), 3);
}

#[test]
fn the_wheel_zooms_about_the_pointer() {
    let mut rig = rig();
    let at = pos2(300.0, 200.0);
    let under = rig.editor.viewport().to_graph(at);
    // A notch up the wheel is the content moving up.
    rig.event(Event::Scroll {
        at,
        delta: vec2(0.0, -40.0),
        modifiers: Modifiers::NONE,
        continuous: false,
    });
    assert!(rig.editor.state.zoom > 1.0);
    let after = rig.editor.viewport().to_graph(at);
    assert!(
        (after - under).length() < 1e-3,
        "{under:?} moved to {after:?}"
    );
}

#[test]
fn a_trackpad_pans_unless_told_to_zoom() {
    let mut rig = rig();
    let at = pos2(300.0, 200.0);
    let scroll = Event::Scroll {
        at,
        delta: vec2(10.0, 20.0),
        modifiers: Modifiers::NONE,
        continuous: true,
    };
    rig.event(scroll);
    assert_eq!(rig.editor.state.zoom, 1.0);
    assert_eq!(rig.editor.state.pan, vec2(-10.0, -20.0));

    rig.editor.scroll_mode = nodez::ScrollMode::Zoom;
    rig.event(scroll);
    assert!(rig.editor.state.zoom < 1.0);
}

#[test]
fn fitting_centers_the_graph() {
    let mut rig = rig();
    rig.editor.fit_to_graph(&rig.graph, &rig.library);
    let style = &rig.editor.style;
    let bounds = rig
        .graph
        .bounds(|n| node_size(&rig.graph, &rig.library, n, style).y)
        .unwrap();
    let center = rig.editor.viewport().to_screen(bounds.center());
    assert!((center - pos2(500.0, 300.0)).length() < 1e-3, "{center:?}");
}

#[test]
fn a_combo_option_is_stored_as_a_choice() {
    let mut library = NodeLibrary::new();
    let template = library.register(
        NodeTemplate::new("pick", "Pick")
            .param(nodez::ParamSpec::new("mode", Widget::combo(["one", "two"]))),
    );
    let mut graph: Graph = Graph::new();
    let node = graph.add_node(&library, template, pos2(0.0, 0.0));
    let mut editor = NodeEditor::new();
    let field = Field {
        node,
        slot: Slot::Param(0),
        part: 0,
    };
    editor.state.popup = Some(Popup::Combo {
        field,
        rect: nodez::emath::Rect::NOTHING,
    });
    let mut out = Frame::default();
    editor.pick_option(1, &library, &mut graph, &mut out);
    assert_eq!(
        graph.node(node).unwrap().param("mode").as_deref(),
        Some(&Value::Choice("two".into()))
    );
    assert!(out.changed && editor.state.popup.is_none());
}

#[test]
fn alt_g_ungroups_the_selection_and_undo_regroups_it() {
    let mut rig = rig();
    let [a, b, c] = rig.nodes;
    nodez::group::register_pads(&mut rig.library);
    rig.graph
        .connect(&rig.library, (a, "out"), (c, "in"))
        .unwrap();
    let chosen = HashSet::from([c]);
    let group = nodez::group::make_group(
        &mut rig.graph,
        &mut rig.library,
        &chosen,
        "sunk",
        "Sunk",
        "Group",
    )
    .unwrap();
    rig.editor.state.selection = HashSet::from([group, b]);
    let before = rig.graph.node_count();

    // Only the group is opened: the plain node in the selection is left be.
    let response = rig.key(
        Key::Character('g'),
        Modifiers::new(false, false, true, false),
    );
    assert!(response.changed);
    assert!(!rig.graph.contains_node(group));
    assert!(rig.graph.contains_node(b));
    assert_eq!(
        rig.graph.node_count(),
        before,
        "the group node became the sink"
    );
    let sink = rig.graph.nodes().find(|n| n.title == "Sink").unwrap().id;
    assert_eq!(rig.editor.state.selection, HashSet::from([sink]));
    assert!(response.any(|r| matches!(
        r,
        EditorAction::Ungrouped { groups, nodes } if *groups == [group] && *nodes == [sink]
    )));
    assert!(
        rig.graph.is_input_linked(sink, "in"),
        "the wire through the group came back"
    );

    rig.key(Key::Character('z'), Modifiers::CONTROL);
    assert!(rig.graph.contains_node(group));
}
