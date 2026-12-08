//! What each input does.

use std::collections::HashSet;
use std::time::Duration;

use blit::input::{Key, Modifiers, MouseButton};
use nodez::emath::{Pos2, Rect, Vec2};
use nodez::ui::{NodeGeometry, SocketGeometry, distance_to_bezier, wire_path};
use nodez::{
    ConnectError, ConnectionId, EditorAction, Graph, NodeData, NodeId, NodeLibrary, ScrollMode,
    SocketKind, SocketRef, Value, Widget,
};

use super::input::Event;
use super::ops::{field_spec, field_value, number, number_text, set_field, with_number};
use super::{
    EditTarget, Editing, Field, Frame, Interaction, LinkFilter, NodeEditor, Popup, Step, Target,
};

/// Presses closer together than this, in time and in distance, are a
/// double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const DOUBLE_CLICK_SLOP: f32 = 6.0;
/// How far a number must be dragged before it counts as a drag, not a click.
const DRAG_SLOP: f32 = 2.0;

impl NodeEditor {
    pub(super) fn handle<N: NodeData>(
        &mut self,
        event: Event,
        hovered: bool,
        now: Duration,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        match event {
            Event::Down {
                at,
                button,
                modifiers,
            } => {
                self.state.pointer = Some(at);
                self.state.pointer_down = true;
                if !hovered && matches!(self.state.interaction, Interaction::Idle) {
                    return;
                }
                // A click away from the text being typed ends the typing.
                if self
                    .state
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.target != EditTarget::Search)
                    && self.edit_rect.is_none_or(|r| !r.contains(at))
                    && let Some(editing) = self.state.editing.take()
                {
                    self.finish_edit(editing, false, graph, library, out);
                }
                match button {
                    MouseButton::Primary => {
                        let double = self.state.last_press.is_some_and(|(t, p)| {
                            now.saturating_sub(t) < DOUBLE_CLICK
                                && (p - at).length() < DOUBLE_CLICK_SLOP
                        });
                        self.state.last_press = if double { None } else { Some((now, at)) };
                        self.press(at, modifiers, double, library, graph, out);
                    }
                    MouseButton::Secondary => self.secondary(at, library, graph),
                    MouseButton::Middle => {
                        if matches!(self.state.interaction, Interaction::Idle) {
                            self.state.interaction = Interaction::Pan;
                        }
                    }
                    _ => {}
                }
            }
            Event::Move { at, .. } => {
                let delta = self.state.pointer.map_or(Vec2::ZERO, |last| at - last);
                self.state.pointer = Some(at);
                self.state.moved_at = now;
                self.drag(at, delta, library, graph, out);
            }
            Event::Up { at, button } => {
                self.state.pointer = Some(at);
                self.state.pointer_down = false;
                self.release(at, button, library, graph, out);
            }
            Event::Leave => self.state.pointer = None,
            Event::Scroll {
                at,
                delta,
                modifiers,
                continuous,
            } => {
                if hovered {
                    self.scroll(at, delta, modifiers, continuous);
                }
            }
            Event::Key { key, modifiers } => self.key(key, modifiers, library, graph, out),
            Event::Cancel => {
                self.state.pointer_down = false;
                self.cancel_grab(graph);
                self.state.interaction = Interaction::Idle;
            }
        }
    }

    // ---------------------------------------------------------------- press

    fn press<N: NodeData>(
        &mut self,
        at: Pos2,
        modifiers: Modifiers,
        double: bool,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        // `G` in flight: a click puts the nodes down.
        if let Interaction::Grab { origins, .. } = &self.state.interaction {
            let moved = origins.iter().map(|(id, _)| *id).collect();
            out.actions.push(EditorAction::NodesMoved(moved));
            self.state.interaction = Interaction::Idle;
            return;
        }
        if !matches!(self.state.interaction, Interaction::Idle) {
            return;
        }
        let target = self.hit(at).cloned();

        // A popup takes clicks inside it; one outside closes it.
        if self.state.popup.is_some() {
            match target {
                Some(Target::MenuEntry(template)) => self.pick(template, graph, library, out),
                Some(Target::Item(item)) => self.menu_item(item, library, graph, out),
                Some(Target::ComboOption(index)) => self.pick_option(index, library, graph, out),
                Some(Target::ColorChannel(channel)) => {
                    self.press_color(channel, at, library, graph, out)
                }
                Some(Target::Popup | Target::Search) => {}
                _ => {
                    self.state.popup = None;
                    if matches!(
                        self.state.editing.as_ref().map(|e| e.target),
                        Some(EditTarget::Search)
                    ) {
                        self.state.editing = None;
                    }
                }
            }
            return;
        }

        let geoms = self.geometries(library, graph);
        if let Some((node, socket)) = self.socket_at(&geoms, at) {
            if double {
                // The first click of the pair picked a wire up off an input;
                // put it back where it was taken from before disconnecting.
                self.state.interaction = Interaction::Idle;
                self.disconnect_socket(SocketRef::new(node, socket.name.clone()), graph, out);
            } else {
                self.start_link(graph, library, node, &socket, out);
            }
            return;
        }

        if let Some(target) = target {
            match target {
                Target::Arrow(node) => {
                    self.toggle_collapse(&HashSet::from([node]), graph, out);
                    return;
                }
                Target::Grip(node) => {
                    if let Some(n) = graph.node(node) {
                        self.state.interaction = Interaction::Resize {
                            node,
                            start_width: n.width,
                            start_x: at.x,
                        };
                    }
                    return;
                }
                Target::Field(field) => {
                    self.press_field(field, at, library, graph, out);
                    return;
                }
                _ => {}
            }
        }

        if let Some(geom) = geoms.iter().rev().find(|g| g.rect.contains(at)) {
            let id = geom.id;
            if double {
                if geom.header.contains(at) {
                    self.start_rename(id, graph);
                } else {
                    out.actions.push(EditorAction::EnterGroup(id));
                }
                return;
            }
            self.click_node(id, modifiers, graph, out);
            if self.state.selection.contains(&id) {
                self.state.interaction = Interaction::DragNodes { moved: false };
            }
            return;
        }

        if double && let Some(id) = self.wire_at(graph, &geoms, at) {
            if let Some(conn) = graph.disconnect(id) {
                out.actions.push(EditorAction::Disconnected(conn));
                out.changed = true;
            }
            return;
        }

        self.state.interaction = if modifiers.control() || modifiers.super_key() {
            Interaction::CutLinks {
                start: at,
                cursor: at,
            }
        } else {
            if !modifiers.shift()
                && (!self.state.selection.is_empty() || self.state.active.is_some())
            {
                self.state.clear_selection();
                out.actions.push(EditorAction::SelectionChanged);
            }
            Interaction::BoxSelect {
                start: at,
                cursor: at,
                additive: modifiers.shift(),
            }
        };
    }

    fn click_node<N: NodeData>(
        &mut self,
        node: NodeId,
        modifiers: Modifiers,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        if modifiers.shift() || modifiers.control() || modifiers.super_key() {
            if !self.state.selection.insert(node) {
                self.state.selection.remove(&node);
            }
        } else if !self.state.selection.contains(&node) {
            self.state.selection.clear();
            self.state.selection.insert(node);
        }
        self.state.active = self.state.selection.contains(&node).then_some(node);
        graph.raise_node(node);
        out.actions.push(EditorAction::SelectionChanged);
    }

    /// Right-click: the node's menu over a node, the add menu elsewhere.
    fn secondary<N: NodeData>(&mut self, at: Pos2, library: &NodeLibrary, graph: &mut Graph<N>) {
        if let Interaction::Grab { .. } = self.state.interaction {
            self.cancel_grab(graph);
            self.state.interaction = Interaction::Idle;
            return;
        }
        if !matches!(self.state.interaction, Interaction::Idle) {
            return;
        }
        self.state.editing = None;
        let geoms = self.geometries(library, graph);
        self.state.popup = match geoms.iter().rev().find(|g| g.rect.contains(at)) {
            Some(geom) => {
                // The menu acts on the selection, which this node joins.
                if !self.state.selection.contains(&geom.id) {
                    self.state.select_only(geom.id);
                }
                Some(Popup::NodeMenu {
                    node: geom.id,
                    at,
                    align_open: false,
                    group: graph
                        .node(geom.id)
                        .is_some_and(|n| library.is_group(n.template)),
                })
            }
            None => {
                self.open_add_menu(at, None);
                return;
            }
        };
    }

    pub(super) fn open_add_menu(&mut self, at: Pos2, link: Option<LinkFilter>) {
        let graph_pos = self.viewport().to_graph(at);
        self.state.popup = Some(Popup::AddMenu {
            at,
            graph_pos,
            link,
            highlighted: 0,
            scroll: 0.0,
        });
        self.state.editing = Some(Editing::new(EditTarget::Search, "", false, false));
    }

    fn start_rename<N: NodeData>(&mut self, node: NodeId, graph: &Graph<N>) {
        if let Some(n) = graph.node(node) {
            self.state.editing = Some(Editing::new(
                EditTarget::Rename(node),
                &n.title,
                false,
                true,
            ));
        }
    }

    fn press_field<N: NodeData>(
        &mut self,
        field: Field,
        at: Pos2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let (Some(spec), Some(value)) = (
            field_spec(graph, library, field.node, field.slot),
            field_value(graph, library, field),
        ) else {
            return;
        };
        let widget = spec.widget.clone();
        match &widget {
            Widget::Checkbox => {
                set_field(
                    graph,
                    library,
                    field,
                    Value::Bool(!value.as_bool().unwrap_or(false)),
                    out,
                );
            }
            Widget::Int { .. }
            | Widget::Float { .. }
            | Widget::Vec2 { .. }
            | Widget::Vec3 { .. } => {
                self.state.interaction = Interaction::DragValue {
                    field,
                    start_x: at.x,
                    start: number(&widget, &value, field.part),
                    moved: false,
                };
            }
            Widget::Slider { .. } => {
                if let Some(track) = self.slider_track(field) {
                    self.state.interaction = Interaction::Slider { field, track };
                    self.slide(field, track, at, library, graph, out);
                }
            }
            Widget::Text { multiline, .. } => {
                let text = value.as_str().unwrap_or_default();
                self.state.editing = Some(Editing::new(
                    EditTarget::Text(field),
                    text,
                    *multiline,
                    false,
                ));
            }
            Widget::Combo { .. } => {
                if let Some(rect) = self.field_rect(field) {
                    self.state.popup = Some(Popup::Combo { field, rect });
                }
            }
            Widget::Color { .. } => {
                if let Some(rect) = self.field_rect(field) {
                    self.state.popup = Some(Popup::Color { field, rect });
                }
            }
            Widget::None => {}
        }
    }

    fn field_rect(&self, field: Field) -> Option<Rect> {
        self.hits
            .iter()
            .find(|(_, t)| *t == Target::Field(field))
            .map(|(r, _)| *r)
    }

    /// Where a slider's track runs: the field less the room for its number.
    pub(super) fn slider_track(&self, field: Field) -> Option<Rect> {
        self.field_rect(field)
    }

    fn slide<N: NodeData>(
        &mut self,
        field: Field,
        track: Rect,
        at: Pos2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some(Widget::Slider { min, max }) =
            field_spec(graph, library, field.node, field.slot).map(|s| s.widget.clone())
        else {
            return;
        };
        let t = f64::from(((at.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0));
        set_field(
            graph,
            library,
            field,
            Value::Float(min + (max - min) * t),
            out,
        );
    }

    // ---------------------------------------------------------------- drag

    fn drag<N: NodeData>(
        &mut self,
        at: Pos2,
        delta: Vec2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let zoom = self.state.zoom;
        match &mut self.state.interaction {
            Interaction::Idle => {}
            Interaction::Pan => self.state.pan += delta / zoom,
            Interaction::DragNodes { moved } => {
                if delta != Vec2::ZERO {
                    *moved = true;
                    for id in &self.state.selection {
                        if let Some(node) = graph.node_mut(*id) {
                            node.position += delta / zoom;
                        }
                    }
                }
            }
            Interaction::Grab { start, origins } => {
                let offset = (at - *start) / zoom;
                for (id, origin) in origins.iter() {
                    if let Some(node) = graph.node_mut(*id) {
                        node.position = *origin + offset;
                    }
                }
            }
            Interaction::DragLink { cursor, .. }
            | Interaction::BoxSelect { cursor, .. }
            | Interaction::CutLinks { cursor, .. } => *cursor = at,
            Interaction::Resize {
                node,
                start_width,
                start_x,
            } => {
                let width = (*start_width + (at.x - *start_x) / zoom)
                    .clamp(self.style.min_node_width, self.style.max_node_width);
                if let Some(n) = graph.node_mut(*node)
                    && n.width != width
                {
                    n.width = width;
                    out.restyled = true;
                }
            }
            Interaction::DragValue {
                field,
                start_x,
                start,
                moved,
            } => {
                let dx = at.x - *start_x;
                if !*moved && dx.abs() < DRAG_SLOP {
                    return;
                }
                *moved = true;
                let (field, start) = (*field, *start);
                let Some(spec) = field_spec(graph, library, field.node, field.slot) else {
                    return;
                };
                let widget = spec.widget.clone();
                let speed = match &widget {
                    Widget::Int { speed, .. } | Widget::Float { speed, .. } => *speed,
                    Widget::Vec2 { speed } | Widget::Vec3 { speed } => *speed,
                    _ => 1.0,
                };
                if let Some(value) = field_value(graph, library, field) {
                    // The drag is in screen points, as egui's is: zooming in
                    // does not make a number harder to move.
                    let x = start + f64::from(dx) * speed;
                    set_field(
                        graph,
                        library,
                        field,
                        with_number(&widget, &value, field.part, x),
                        out,
                    );
                }
            }
            Interaction::Slider { field, track } => {
                let (field, track) = (*field, *track);
                self.slide(field, track, at, library, graph, out);
            }
            Interaction::ColorChannel {
                field,
                channel,
                track,
            } => {
                let (field, channel, track) = (*field, *channel, *track);
                self.set_channel(field, channel, track, at, library, graph, out);
            }
        }
    }

    // -------------------------------------------------------------- release

    fn release<N: NodeData>(
        &mut self,
        at: Pos2,
        button: MouseButton,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let interaction = std::mem::take(&mut self.state.interaction);
        match (interaction, button) {
            (Interaction::Pan, MouseButton::Middle) => {}
            (Interaction::DragNodes { moved }, MouseButton::Primary) => {
                if moved {
                    let mut ids: Vec<NodeId> = self.state.selection.iter().copied().collect();
                    ids.sort_unstable();
                    out.actions.push(EditorAction::NodesMoved(ids));
                }
            }
            (
                Interaction::DragLink {
                    anchor,
                    anchor_is_output,
                    ty,
                    ..
                },
                MouseButton::Primary,
            ) => {
                let geoms = self.geometries(library, graph);
                match self.socket_at(&geoms, at) {
                    Some((node, socket)) => self.connect(
                        &anchor,
                        anchor_is_output,
                        node,
                        &socket,
                        library,
                        graph,
                        out,
                    ),
                    // Dropped on nothing: offer the nodes that could take it,
                    // as Blender's link-drag search does.
                    None => self.open_add_menu(
                        at,
                        Some(LinkFilter {
                            anchor,
                            anchor_is_output,
                            ty,
                        }),
                    ),
                }
            }
            (
                Interaction::BoxSelect {
                    start, additive, ..
                },
                MouseButton::Primary,
            ) => {
                let rect = Rect::from_two_pos(start, at);
                if !additive {
                    self.state.selection.clear();
                }
                for geom in self.geometries(library, graph) {
                    if rect.intersects(geom.rect) {
                        self.state.selection.insert(geom.id);
                    }
                }
                out.actions.push(EditorAction::SelectionChanged);
            }
            (Interaction::CutLinks { start, .. }, MouseButton::Primary) => {
                self.cut(start, at, library, graph, out)
            }
            (Interaction::Resize { .. }, MouseButton::Primary) => {}
            (Interaction::DragValue { field, moved, .. }, MouseButton::Primary) => {
                // A click rather than a drag: type the number in instead.
                if !moved
                    && let (Some(spec), Some(value)) = (
                        field_spec(graph, library, field.node, field.slot),
                        field_value(graph, library, field),
                    )
                {
                    let text = number_text(spec.widget, &value, field.part);
                    self.state.editing =
                        Some(Editing::new(EditTarget::Number(field), &text, false, true));
                }
            }
            (
                Interaction::Slider { .. } | Interaction::ColorChannel { .. },
                MouseButton::Primary,
            ) => {}
            // Some other button let go: carry on with what was in flight.
            (interaction, _) => self.state.interaction = interaction,
        }
    }

    #[allow(clippy::too_many_arguments)] // each is a distinct part of the drop
    fn connect<N: NodeData>(
        &mut self,
        anchor: &SocketRef,
        anchor_is_output: bool,
        node: NodeId,
        socket: &SocketGeometry,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some((from, to)) = link_ends(anchor, anchor_is_output, node, socket) else {
            out.actions
                .push(EditorAction::ConnectionRejected(ConnectError::SelfLink));
            return;
        };
        let result = match socket.slot {
            // Dropped on one slot of a multi-input: that is where it goes.
            Some(slot) if anchor_is_output => graph.connect_at(library, from, to, slot),
            _ => graph.connect(library, from, to),
        };
        match result {
            Ok(id) => {
                out.actions.push(EditorAction::Connected(id));
                out.changed = true;
            }
            Err(ConnectError::AlreadyConnected) => {}
            Err(e) => out.actions.push(EditorAction::ConnectionRejected(e)),
        }
    }

    /// Sever every wire the stroke from `start` to `end` crosses.
    fn cut<N: NodeData>(
        &mut self,
        start: Pos2,
        end: Pos2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let geoms = self.geometries(library, graph);
        let viewport = self.viewport();
        let crossed: Vec<ConnectionId> = graph
            .connections()
            .filter(|conn| {
                let (Some(from), Some(to)) = (
                    find_socket(&geoms, &conn.from, SocketKind::Output, None),
                    find_socket(&geoms, &conn.to, SocketKind::Input, Some(conn.order)),
                ) else {
                    return false;
                };
                let waypoints: Vec<Pos2> = conn
                    .waypoints
                    .iter()
                    .map(|p| viewport.to_screen(*p))
                    .collect();
                wire_path(
                    from.center,
                    to.center,
                    &waypoints,
                    &self.style,
                    self.state.zoom,
                )
                .iter()
                .any(|curve| crosses(curve, start, end))
            })
            .map(|conn| conn.id)
            .collect();
        for id in crossed {
            if let Some(conn) = graph.disconnect(id) {
                out.actions.push(EditorAction::Disconnected(conn));
                out.changed = true;
            }
        }
    }

    // --------------------------------------------------------------- scroll

    fn scroll(&mut self, at: Pos2, delta: Vec2, modifiers: Modifiers, continuous: bool) {
        if let Some(Popup::AddMenu { scroll, .. }) = &mut self.state.popup
            && self
                .hits
                .iter()
                .rev()
                .any(|(r, t)| r.contains(at) && *t != Target::Search && is_popup(t))
        {
            *scroll = (*scroll + delta.y).max(0.0);
            return;
        }
        if self.state.popup.is_some() {
            return;
        }
        // blit reports how far content moves, so up the wheel is negative.
        let zooms = modifiers.control()
            || match self.scroll_mode {
                ScrollMode::Zoom => true,
                ScrollMode::Pan => false,
                // A trackpad pans; a wheel zooms, as in Blender. X11 often
                // reports a trackpad as wheel notches, which then zoom.
                ScrollMode::Auto => !continuous,
            };
        if modifiers.shift() {
            // Shift turns a wheel sideways.
            self.state.pan.x -= (delta.x + delta.y) / self.state.zoom;
        } else if zooms && !modifiers.alt() {
            self.zoom_about(at, (-delta.y * self.style.zoom_speed).exp());
        } else {
            self.state.pan -= delta / self.state.zoom;
        }
    }

    // ------------------------------------------------------------------ keys

    fn key<N: NodeData>(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        // A text field being typed into has the keys; those it passes on are
        // not shortcuts. The add menu's search box passes on the arrows.
        if let Some(editing) = &self.state.editing {
            if editing.target == EditTarget::Search
                && let Some(Popup::AddMenu { highlighted, .. }) = &mut self.state.popup
            {
                match key {
                    Key::ArrowDown => *highlighted += 1,
                    Key::ArrowUp => *highlighted = highlighted.saturating_sub(1),
                    _ => {}
                }
            }
            return;
        }
        if self.state.popup.is_some() {
            if key == Key::Escape {
                self.state.popup = None;
            }
            return;
        }
        let shortcut = modifiers.control() || modifiers.super_key();
        let letter = match key {
            Key::Character(c) => Some(c.to_ascii_lowercase()),
            _ => None,
        };
        let idle = matches!(self.state.interaction, Interaction::Idle);
        match (letter, key) {
            (Some('z'), _) if shortcut && idle => {
                out.steps.push(if modifiers.shift() {
                    Step::Redo
                } else {
                    Step::Undo
                });
            }
            (Some('y'), _) if shortcut && idle => out.steps.push(Step::Redo),
            (Some('g'), _) if shortcut => {
                let mut chosen: Vec<NodeId> = self.state.selection.iter().copied().collect();
                chosen.sort_unstable();
                if !chosen.is_empty() {
                    out.actions.push(EditorAction::GroupSelection(chosen));
                }
            }
            _ if shortcut => {}
            (Some('g'), _) if modifiers.alt() => {
                let mut chosen: Vec<NodeId> = self.state.selection.iter().copied().collect();
                chosen.sort_unstable();
                self.ungroup(&chosen, library, graph, out);
            }
            (Some('a'), _) if modifiers.shift() => {
                let at = self
                    .state
                    .pointer
                    .unwrap_or_else(|| (self.size * 0.5).to_pos2());
                self.open_add_menu(at, None);
                if let Some(editing) = &mut self.state.editing {
                    editing.swallow = true;
                }
            }
            (Some('a'), _) if modifiers.alt() => {
                self.state.clear_selection();
                out.actions.push(EditorAction::SelectionChanged);
            }
            (Some('a'), _) => {
                self.state.selection = graph.node_ids().collect();
                out.actions.push(EditorAction::SelectionChanged);
            }
            (Some('d'), _) if modifiers.shift() => self.duplicate(graph, out),
            (Some('g'), _) if idle => {
                if let Some(start) = self.state.pointer {
                    let origins: Vec<(NodeId, Pos2)> = self
                        .state
                        .selection
                        .iter()
                        .filter_map(|id| graph.node(*id).map(|n| (n.id, n.position)))
                        .collect();
                    if !origins.is_empty() {
                        self.state.interaction = Interaction::Grab { start, origins };
                    }
                }
            }
            (Some('h'), _) => {
                let ids = self.state.selection.clone();
                self.toggle_collapse(&ids, graph, out);
            }
            (Some('m'), _) => {
                let ids = self.state.selection.clone();
                self.toggle_mute(&ids, graph, out);
            }
            (Some('x'), _) | (_, Key::Delete) => self.delete_selected(graph, out),
            (Some('.'), _) => {
                let selection = self.state.selection.clone();
                self.frame(graph, library, Some(&selection));
            }
            (_, Key::Home) => self.frame(graph, library, None),
            (_, Key::Enter) => {
                if let Interaction::Grab { origins, .. } = &self.state.interaction {
                    out.actions.push(EditorAction::NodesMoved(
                        origins.iter().map(|(id, _)| *id).collect(),
                    ));
                    self.state.interaction = Interaction::Idle;
                }
            }
            (_, Key::Escape) => {
                // With nothing in flight, Escape is the way back out of a group.
                if idle {
                    out.actions.push(EditorAction::LeaveGroup);
                }
                self.cancel_grab(graph);
                self.state.cancel_interaction();
            }
            _ => {}
        }
    }

    fn cancel_grab<N: NodeData>(&mut self, graph: &mut Graph<N>) {
        if let Interaction::Grab { origins, .. } = &self.state.interaction {
            for (id, origin) in origins {
                if let Some(node) = graph.node_mut(*id) {
                    node.position = *origin;
                }
            }
        }
    }

    // ------------------------------------------------------------ sockets

    /// The socket under `at`, nearest first, topmost node winning a tie.
    pub(super) fn socket_at(
        &self,
        geoms: &[NodeGeometry],
        at: Pos2,
    ) -> Option<(NodeId, SocketGeometry)> {
        let radius = self.style.socket_radius * self.state.zoom + self.style.socket_grab_padding;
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

    /// The wire nearest `at`, within a few points of it.
    pub(super) fn wire_at<N: NodeData>(
        &self,
        graph: &Graph<N>,
        geoms: &[NodeGeometry],
        at: Pos2,
    ) -> Option<ConnectionId> {
        let zoom = self.state.zoom;
        let threshold = (self.style.wire_width * zoom).max(2.0) + 3.0;
        let viewport = self.viewport();
        let mut best: Option<(f32, ConnectionId)> = None;
        for conn in graph.connections() {
            let (Some(from), Some(to)) = (
                find_socket(geoms, &conn.from, SocketKind::Output, None),
                find_socket(geoms, &conn.to, SocketKind::Input, Some(conn.order)),
            ) else {
                continue;
            };
            let waypoints: Vec<Pos2> = conn
                .waypoints
                .iter()
                .map(|p| viewport.to_screen(*p))
                .collect();
            let distance = wire_path(from.center, to.center, &waypoints, &self.style, zoom)
                .iter()
                .map(|curve| distance_to_bezier(curve, at, 32))
                .fold(f32::INFINITY, f32::min);
            if distance <= threshold && best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, conn.id));
            }
        }
        best.map(|(_, id)| id)
    }

    fn start_link<N: NodeData>(
        &mut self,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        node: NodeId,
        socket: &SocketGeometry,
        out: &mut Frame,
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
            let ty = graph
                .template_of(library, anchor.node)
                .and_then(|t| t.output_spec(&anchor.socket))
                .map_or(socket.ty, |s| s.ty);
            if let Some(conn) = graph.disconnect(id) {
                out.actions.push(EditorAction::Disconnected(conn));
                out.changed = true;
            }
            self.state.interaction = Interaction::DragLink {
                anchor,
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
}

pub(super) fn is_popup(target: &Target) -> bool {
    matches!(
        target,
        Target::Popup
            | Target::Search
            | Target::MenuEntry(_)
            | Target::Item(_)
            | Target::ComboOption(_)
            | Target::ColorChannel(_)
    )
}

/// Which end of a new link is which, given the end it started from and the
/// socket it was dropped on; `None` when both are the same kind.
pub(super) fn link_ends(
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
pub(super) fn find_socket<'a>(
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

/// Whether a stroke from `start` to `end` crosses a cubic.
fn crosses(curve: &[Pos2; 4], start: Pos2, end: Pos2) -> bool {
    const SAMPLES: usize = 24;
    let mut previous = curve[0];
    (1..=SAMPLES).any(|i| {
        let current = nodez::ui::bezier_point(curve, i as f32 / SAMPLES as f32);
        let hit = segments_intersect(previous, current, start, end);
        previous = current;
        hit
    })
}

fn segments_intersect(a1: Pos2, a2: Pos2, b1: Pos2, b2: Pos2) -> bool {
    let d = |p: Pos2, q: Pos2, r: Pos2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let (d1, d2, d3, d4) = (d(b1, b2, a1), d(b1, b2, a2), d(a1, a2, b1), d(a1, a2, b2));
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0))
}
