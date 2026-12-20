//! Rearranging a whole graph the way an editor draws it: wires steered
//! around nodes, and nodes laid out in columns. Both measure nodes with the
//! editor's own geometry, so what is arranged is what is drawn.

use std::collections::{HashMap, HashSet};

use crate::graph::{ConnectionId, CycleError, Graph, Node, NodeData, NodeId};
use crate::layout::{LayoutOptions, RouteOptions, layered, route_links};
use emath::{Vec2, vec2};
use crate::template::NodeLibrary;

use super::geometry::comment_height;
use super::{EditorStyle, node_size, socket_anchor};

/// Steer every wire around the nodes in its way, with the curves `style`
/// draws. A wire drawn as a stub (see [`crate::DataTypeBuilder::stub`]) is
/// not routed: it crosses nothing, and keeps out of nothing's way.
pub fn route_wires<N: NodeData>(
    graph: &mut Graph<N>,
    library: &NodeLibrary,
    style: &EditorStyle,
) -> Result<(), CycleError> {
    let stubs = stubbed(graph, library, style);
    if stubs.is_empty() {
        return route(graph, library, style);
    }
    let mut drawn = without(graph, &stubs);
    route(&mut drawn, library, style)?;
    let ids: Vec<ConnectionId> = graph.connections().map(|c| c.id).collect();
    for id in ids {
        let routed = drawn.connection(id).map(|c| c.waypoints.clone()).unwrap_or_default();
        if let Some(conn) = graph.connection_mut(id) {
            conn.waypoints = routed;
        }
    }
    Ok(())
}

/// A node's size with its comment under it, which wires go round and
/// neighbours keep clear of.
fn with_comment<N: NodeData>(graph: &Graph<N>, library: &NodeLibrary, node: &Node<N>, style: &EditorStyle) -> Vec2 {
    let size = node_size(graph, library, node, style);
    size + vec2(0.0, comment_height(node, size.x, style))
}

fn route<N: NodeData>(graph: &mut Graph<N>, library: &NodeLibrary, style: &EditorStyle) -> Result<(), CycleError> {
    route_links(
        graph,
        &RouteOptions {
            curvature: style.wire_curvature,
            min_curve: style.wire_min_curve,
            max_curve: style.wire_max_curve,
            ..RouteOptions::default()
        },
        |graph, node| with_comment(graph, library, node, style),
        |graph, socket, kind, slot| {
            let node = graph.node(socket.node)?;
            socket_anchor(graph, library, node, style, kind, &socket.socket, slot)
        },
    )
}

/// Lay the graph out in columns by dependency depth, spaced for an editor
/// drawn with `style`.
///
/// Wires drawn as stubs do not pull nodes together, since they are not drawn
/// across the gap; a node wired only by stubs is placed as if unwired. The
/// gaps between columns widen to hold the stubs' labels.
pub fn auto_layout<N: NodeData>(
    graph: &mut Graph<N>,
    library: &NodeLibrary,
    style: &EditorStyle,
) -> Result<(), CycleError> {
    let stubs = stubbed(graph, library, style);
    if stubs.is_empty() {
        return lay_out(graph, library, style);
    }
    let mut drawn = without(graph, &stubs);
    lay_out(&mut drawn, library, style)?;
    for node in graph.nodes_mut() {
        if let Some(placed) = drawn.node(node.id) {
            node.position = placed.position;
        }
    }
    make_room_for_stubs(graph, &stubs, style);
    Ok(())
}

fn lay_out<N: NodeData>(graph: &mut Graph<N>, library: &NodeLibrary, style: &EditorStyle) -> Result<(), CycleError> {
    layered(
        graph,
        &LayoutOptions {
            column_gap: 70.0,
            row_gap: 22.0,
            ..LayoutOptions::default()
        },
        |graph, node| with_comment(graph, library, node, style),
    )
}

/// The wires `style` draws as stubs: those of a type that asks to be (see
/// [`crate::DataTypeBuilder::stub`]) whose output feeds at least
/// `stub_fan_out` inputs, while stubs are switched on. It goes by the wiring
/// alone, so layout and drawing always agree on it.
pub(crate) fn stubbed<N: NodeData>(
    graph: &Graph<N>,
    library: &NodeLibrary,
    style: &EditorStyle,
) -> HashSet<ConnectionId> {
    if !style.stub_wires {
        return HashSet::new();
    }
    let stub_type = |socket: &crate::graph::SocketRef| {
        graph
            .node(socket.node)
            .and_then(|node| library.get(node.template))
            .and_then(|template| template.outputs.iter().find(|s| s.name == socket.socket))
            .and_then(|spec| library.types.get(spec.ty))
            .is_some_and(|ty| ty.stub)
    };
    let mut fan_out: HashMap<&crate::graph::SocketRef, usize> = HashMap::new();
    for conn in graph.connections() {
        *fan_out.entry(&conn.from).or_default() += 1;
    }
    graph
        .connections()
        .filter(|conn| fan_out[&conn.from] >= style.stub_fan_out.max(1) && stub_type(&conn.from))
        .map(|conn| conn.id)
        .collect()
}

/// A copy of `graph` without the given wires.
fn without<N: NodeData>(graph: &Graph<N>, wires: &HashSet<ConnectionId>) -> Graph<N> {
    let mut copy = graph.clone();
    for id in wires {
        copy.disconnect(*id);
    }
    copy
}

/// Widen the gaps between columns to hold the stubs' labels: an output's to
/// the right of its column, an input's to the left of its own. A column is
/// the set of nodes laid out at the same left edge.
fn make_room_for_stubs<N: NodeData>(graph: &mut Graph<N>, stubs: &HashSet<ConnectionId>, style: &EditorStyle) {
    // What the editor draws: a short line, then the label in a pill. The
    // label is measured roughly, by its length, as nothing here has fonts.
    let room = |label: &str| 14.0 + label.chars().count() as f32 * style.body_font_size * 0.6 + 12.0;
    let mut out_room: HashMap<NodeId, f32> = HashMap::new();
    let mut in_room: HashMap<NodeId, f32> = HashMap::new();
    for conn in graph.connections().filter(|c| stubs.contains(&c.id)) {
        let label = graph.node(conn.from.node).map_or("", |n| n.title.as_str());
        let width = room(label);
        let out = out_room.entry(conn.from.node).or_default();
        *out = out.max(width);
        let input = in_room.entry(conn.to.node).or_default();
        *input = input.max(width);
    }

    let column_of = |x: f32| (x * 4.0).round() as i64;
    let mut columns: Vec<i64> = graph.nodes().map(|n| column_of(n.position.x)).collect();
    columns.sort_unstable();
    columns.dedup();
    let widest = |rooms: &HashMap<NodeId, f32>, column: i64| {
        graph
            .nodes()
            .filter(|n| column_of(n.position.x) == column)
            .filter_map(|n| rooms.get(&n.id))
            .fold(0.0_f32, |a, b| a.max(*b))
    };
    // Each column moves right by the room every gap before it needed.
    let mut shift: HashMap<i64, f32> = HashMap::new();
    let mut total = 0.0;
    for (i, &column) in columns.iter().enumerate() {
        if i > 0 {
            total += widest(&out_room, columns[i - 1]) + widest(&in_room, column);
        }
        shift.insert(column, total);
    }
    for node in graph.nodes_mut() {
        node.position.x += shift[&column_of(node.position.x)];
    }
}
