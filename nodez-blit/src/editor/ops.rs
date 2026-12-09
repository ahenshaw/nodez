//! Edits to the graph, and to the values in its nodes.

use std::collections::HashSet;

use nodez::emath::{Pos2, vec2};
use nodez::ui::{free_position, node_size};
use nodez::{
    ConnectError, EditorAction, Graph, NodeData, NodeId, NodeLibrary, SocketRef, TemplateId, Value,
    Widget,
};

use super::{EditTarget, Editing, Field, Frame, LinkFilter, NodeEditor, Slot};

/// An editable value's spec, as the template states it.
pub(super) struct FieldSpec<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub widget: &'a Widget,
    pub default: &'a Value,
    pub show_label: bool,
}

pub(super) fn field_spec<'a, N: NodeData>(
    graph: &Graph<N>,
    library: &'a NodeLibrary,
    node: NodeId,
    slot: Slot,
) -> Option<FieldSpec<'a>> {
    let template = graph.template_of(library, node)?;
    Some(match slot {
        Slot::Input(i) => {
            let spec = template.inputs.get(i)?;
            FieldSpec {
                name: &spec.name,
                label: spec.display(),
                widget: &spec.widget,
                default: &spec.default,
                show_label: true,
            }
        }
        Slot::Param(i) => {
            let spec = template.params.get(i)?;
            FieldSpec {
                name: &spec.name,
                label: spec.display(),
                widget: &spec.widget,
                default: &spec.default,
                show_label: spec.show_label,
            }
        }
    })
}

/// The value in a field, or its default.
pub(super) fn field_value<N: NodeData>(
    graph: &Graph<N>,
    library: &NodeLibrary,
    field: Field,
) -> Option<Value> {
    let spec = field_spec(graph, library, field.node, field.slot)?;
    let node = graph.node(field.node)?;
    let value = match field.slot {
        Slot::Input(_) => node.input_value(spec.name),
        Slot::Param(_) => node.param(spec.name),
    };
    Some(value.map_or_else(|| spec.default.clone(), std::borrow::Cow::into_owned))
}

/// Write a field's value and report it.
pub(super) fn set_field<N: NodeData>(
    graph: &mut Graph<N>,
    library: &NodeLibrary,
    field: Field,
    value: Value,
    out: &mut Frame,
) {
    let Some(name) = field_spec(graph, library, field.node, field.slot).map(|s| s.name.to_owned())
    else {
        return;
    };
    if field_value(graph, library, field).as_ref() == Some(&value) {
        return;
    }
    let Some(node) = graph.node_mut(field.node) else {
        return;
    };
    match field.slot {
        Slot::Input(_) => {
            node.set_input_value(&name, value);
            out.actions.push(EditorAction::InputChanged {
                node: field.node,
                socket: name,
            });
        }
        Slot::Param(_) => {
            node.set_param(&name, value);
            out.actions.push(EditorAction::ParamChanged {
                node: field.node,
                param: name,
            });
        }
    }
    out.changed = true;
}

/// A number as a field shows it and as typing one in starts from.
pub(super) fn number_text(widget: &Widget, value: &Value, part: usize) -> String {
    match widget {
        Widget::Int { .. } => value.as_i64().unwrap_or(0).to_string(),
        Widget::Vec2 { .. } => trim(f64::from(value.as_vec2().unwrap_or_default()[part.min(1)])),
        Widget::Vec3 { .. } => trim(f64::from(value.as_vec3().unwrap_or_default()[part.min(2)])),
        _ => trim(value.as_f64().unwrap_or(0.0)),
    }
}

/// Up to four decimals, without trailing zeros.
pub(super) fn trim(x: f64) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// A field's numeric value: the component for a vector.
pub(super) fn number(widget: &Widget, value: &Value, part: usize) -> f64 {
    match widget {
        Widget::Int { .. } => value.as_i64().unwrap_or(0) as f64,
        Widget::Vec2 { .. } => f64::from(value.as_vec2().unwrap_or_default()[part.min(1)]),
        Widget::Vec3 { .. } => f64::from(value.as_vec3().unwrap_or_default()[part.min(2)]),
        _ => value.as_f64().unwrap_or(0.0),
    }
}

/// `value` with its number, or one component of it, set to `x`, clamped to
/// what the widget allows.
pub(super) fn with_number(widget: &Widget, value: &Value, part: usize, x: f64) -> Value {
    match widget {
        Widget::Int { min, max, .. } => Value::Int((x.round() as i64).clamp(*min, *max)),
        Widget::Float { min, max, .. } | Widget::Slider { min, max } => {
            Value::Float(x.clamp(*min, *max))
        }
        Widget::Vec2 { .. } => {
            let mut v = value.as_vec2().unwrap_or_default();
            v[part.min(1)] = x as f32;
            Value::Vec2(v)
        }
        Widget::Vec3 { .. } => {
            let mut v = value.as_vec3().unwrap_or_default();
            v[part.min(2)] = x as f32;
            Value::Vec3(v)
        }
        _ => value.clone(),
    }
}

impl NodeEditor {
    pub(super) fn edit_target_exists<N: NodeData>(
        &self,
        target: &EditTarget,
        graph: &Graph<N>,
        library: &NodeLibrary,
    ) -> bool {
        match target {
            EditTarget::Text(f) | EditTarget::Number(f) => {
                field_spec(graph, library, f.node, f.slot).is_some()
            }
            EditTarget::Rename(node) => graph.contains_node(*node),
            EditTarget::Search => matches!(self.state.popup, Some(super::Popup::AddMenu { .. })),
        }
    }

    /// Text typed into a field: a text value takes it at once.
    pub(super) fn typed<N: NodeData>(
        &mut self,
        target: EditTarget,
        text: String,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        out: &mut Frame,
    ) {
        match target {
            EditTarget::Text(field) => set_field(graph, library, field, Value::Text(text), out),
            EditTarget::Search => {
                if let Some(super::Popup::AddMenu {
                    highlighted,
                    scroll,
                    ..
                }) = &mut self.state.popup
                {
                    *highlighted = 0;
                    *scroll = 0.0;
                }
            }
            EditTarget::Number(_) | EditTarget::Rename(_) => {}
        }
    }

    /// Typing is over: keep what was typed.
    pub(super) fn finish_edit<N: NodeData>(
        &mut self,
        editing: Editing,
        submitted: bool,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        out: &mut Frame,
    ) {
        let text = editing.text.value().trim().to_owned();
        match editing.target {
            EditTarget::Text(_) => {}
            EditTarget::Number(field) => {
                let Some(spec) = field_spec(graph, library, field.node, field.slot) else {
                    return;
                };
                let widget = spec.widget.clone();
                if let (Ok(x), Some(value)) =
                    (text.parse::<f64>(), field_value(graph, library, field))
                {
                    let value = with_number(&widget, &value, field.part, x);
                    set_field(graph, library, field, value, out);
                }
            }
            EditTarget::Rename(node) => {
                if !text.is_empty()
                    && let Some(n) = graph.node_mut(node)
                    && n.title != text
                {
                    n.title = text;
                    out.actions.push(EditorAction::NodeRenamed(node));
                    out.changed = true;
                }
            }
            EditTarget::Search => {
                // Enter picks what is highlighted; focus leaving otherwise
                // means the menu is done with.
                if submitted {
                    self.pick_highlighted(&text, graph, library, out);
                } else {
                    self.state.popup = None;
                }
            }
        }
    }

    /// Escape while typing: put back what was there.
    pub(super) fn cancel_edit<N: NodeData>(
        &mut self,
        editing: Editing,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        out: &mut Frame,
    ) {
        match editing.target {
            EditTarget::Text(field) => {
                set_field(graph, library, field, Value::Text(editing.original), out)
            }
            EditTarget::Search => self.state.popup = None,
            EditTarget::Number(_) | EditTarget::Rename(_) => {}
        }
    }

    pub(super) fn delete_selected<N: NodeData>(&mut self, graph: &mut Graph<N>, out: &mut Frame) {
        let mut ids: Vec<NodeId> = self.state.selection.iter().copied().collect();
        if ids.is_empty() {
            return;
        }
        ids.sort_unstable();
        for id in &ids {
            graph.remove_node(*id);
        }
        self.state.clear_selection();
        out.actions.push(EditorAction::NodesRemoved(ids));
        out.changed = true;
    }

    pub(super) fn duplicate<N: NodeData>(&mut self, graph: &mut Graph<N>, out: &mut Frame) {
        if self.state.selection.is_empty() {
            return;
        }
        let mapping = graph.duplicate_subgraph(&self.state.selection, vec2(30.0, 30.0));
        if mapping.is_empty() {
            return;
        }
        self.state.selection = mapping.values().copied().collect();
        self.state.active = mapping.values().copied().min();
        let mut added: Vec<NodeId> = mapping.values().copied().collect();
        added.sort_unstable();
        out.actions
            .extend(added.into_iter().map(EditorAction::NodeAdded));
        out.changed = true;
    }

    /// Put the insides of these nodes back in their places, those that are
    /// groups, and select what came out.
    pub(super) fn ungroup<N: NodeData>(
        &mut self,
        ids: &[NodeId],
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let mut groups = Vec::new();
        let mut came_out = Vec::new();
        for &id in ids {
            let inside = graph.ungroup(library, id);
            if !inside.is_empty() {
                out.actions.push(EditorAction::NodesRemoved(vec![id]));
                groups.push(id);
                came_out.extend(inside);
            }
        }
        if came_out.is_empty() {
            return;
        }
        self.state.selection = came_out.iter().copied().collect();
        self.state.active = came_out.first().copied();
        out.actions
            .extend(came_out.iter().copied().map(EditorAction::NodeAdded));
        out.actions.push(EditorAction::Ungrouped {
            groups,
            nodes: came_out,
        });
        out.changed = true;
    }

    /// Collapse the nodes unless all already are, then expand them.
    pub(super) fn toggle_collapse<N: NodeData>(
        &mut self,
        ids: &HashSet<NodeId>,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let collapse = ids
            .iter()
            .filter_map(|id| graph.node(*id))
            .any(|n| !n.collapsed);
        for id in ids {
            if let Some(node) = graph.node_mut(*id) {
                node.collapsed = collapse;
                out.changed = true;
            }
        }
    }

    pub(super) fn toggle_mute<N: NodeData>(
        &mut self,
        ids: &HashSet<NodeId>,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let mute = ids
            .iter()
            .filter_map(|id| graph.node(*id))
            .any(|n| !n.muted);
        for id in ids {
            if let Some(node) = graph.node_mut(*id) {
                node.muted = mute;
                out.changed = true;
            }
        }
    }

    pub(super) fn disconnect_node<N: NodeData>(
        &mut self,
        node: NodeId,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let removed = graph.disconnect_node(node);
        out.changed |= !removed.is_empty();
        out.actions
            .extend(removed.into_iter().map(EditorAction::Disconnected));
    }

    pub(super) fn disconnect_socket<N: NodeData>(
        &mut self,
        socket: SocketRef,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let removed = graph.disconnect_socket(&socket);
        out.changed |= !removed.is_empty();
        out.actions
            .extend(removed.into_iter().map(EditorAction::Disconnected));
    }

    pub(super) fn arrange<N: NodeData>(
        &mut self,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        how: super::Item,
        out: &mut Frame,
    ) {
        let style = &self.style;
        let size = |graph: &Graph<N>, node: &nodez::Node<N>| node_size(graph, library, node, style);
        let selection = self.state.selection.iter().copied();
        let moved = match how {
            super::Item::AlignTo(to) => nodez::align(graph, selection, to, size),
            super::Item::Distribute(axis, spacing) => {
                nodez::distribute(graph, selection, axis, spacing, size)
            }
            _ => return,
        };
        if !moved.is_empty() {
            out.actions.push(EditorAction::NodesMoved(moved));
        }
    }

    /// Add a node centered on `position`, clear of what is there, and wire it
    /// to the dropped wire it was asked for with, if any.
    pub(super) fn add_node<N: NodeData>(
        &mut self,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        template: TemplateId,
        position: Pos2,
        link: Option<&LinkFilter>,
        out: &mut Frame,
    ) {
        let id = graph.add_node(library, template, position);
        if let Some(node) = graph.node_mut(id) {
            node.position.x -= node.width * 0.5;
        }
        if let Some((preferred, size)) = graph
            .node(id)
            .map(|node| (node.position, node_size(graph, library, node, &self.style)))
        {
            let free = free_position(graph, library, &self.style, size, preferred, Some(id));
            if let Some(node) = graph.node_mut(id) {
                node.position = free;
            }
        }
        out.actions.push(EditorAction::NodeAdded(id));
        out.changed = true;
        self.state.select_only(id);
        graph.raise_node(id);
        if let Some(link) = link {
            self.auto_connect(graph, library, id, link, out);
        }
    }

    /// Wire a freshly added node to whatever the dropped wire came from.
    fn auto_connect<N: NodeData>(
        &self,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        node: NodeId,
        link: &LinkFilter,
        out: &mut Frame,
    ) {
        let Some(template) = graph.template_of(library, node) else {
            return;
        };
        let socket = if link.anchor_is_output {
            template
                .inputs
                .iter()
                .find(|s| !s.hidden && library.types.compatible(link.ty, s.ty))
        } else {
            template
                .outputs
                .iter()
                .find(|s| !s.hidden && library.types.compatible(s.ty, link.ty))
        };
        let Some(socket) = socket.map(|s| s.name.clone()) else {
            return;
        };
        let (from, to) = if link.anchor_is_output {
            (link.anchor.clone(), SocketRef::new(node, socket))
        } else {
            (SocketRef::new(node, socket), link.anchor.clone())
        };
        match graph.connect(library, from, to) {
            Ok(id) => out.actions.push(EditorAction::Connected(id)),
            Err(ConnectError::AlreadyConnected) => {}
            Err(e) => out.actions.push(EditorAction::ConnectionRejected(e)),
        }
    }
}
