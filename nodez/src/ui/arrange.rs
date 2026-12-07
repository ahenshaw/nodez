//! Rearranging a whole graph the way an editor draws it: wires steered
//! around nodes, and nodes laid out in columns. Both measure nodes with the
//! editor's own geometry, so what is arranged is what is drawn.

use crate::graph::{CycleError, Graph, NodeData};
use crate::layout::{LayoutOptions, RouteOptions, layered, route_links};
use crate::template::NodeLibrary;

use super::{EditorStyle, node_size, socket_anchor};

/// Steer every wire around the nodes in its way, with the curves `style`
/// draws.
pub fn route_wires<N: NodeData>(
    graph: &mut Graph<N>,
    library: &NodeLibrary,
    style: &EditorStyle,
) -> Result<(), CycleError> {
    route_links(
        graph,
        &RouteOptions {
            curvature: style.wire_curvature,
            min_curve: style.wire_min_curve,
            max_curve: style.wire_max_curve,
            ..RouteOptions::default()
        },
        |graph, node| node_size(graph, library, node, style),
        |graph, socket, kind, slot| {
            let node = graph.node(socket.node)?;
            socket_anchor(graph, library, node, style, kind, &socket.socket, slot)
        },
    )
}

/// Lay the graph out in columns by dependency depth, spaced for an editor
/// drawn with `style`.
pub fn auto_layout<N: NodeData>(
    graph: &mut Graph<N>,
    library: &NodeLibrary,
    style: &EditorStyle,
) -> Result<(), CycleError> {
    layered(
        graph,
        &LayoutOptions {
            column_gap: 70.0,
            row_gap: 22.0,
            ..LayoutOptions::default()
        },
        |graph, node| node_size(graph, library, node, style),
    )
}
