//! Wires of a stub type, drawn as labelled stubs, are left out of routing:
//! they get no route of their own, and take no lanes from the wires that
//! are drawn whole.

use nodez::ecolor::Color32;
use nodez::emath::pos2;
use nodez::ui::route_wires;
use nodez::{ConnectionId, DataTypeBuilder, EditorStyle, Graph, NodeLibrary, NodeTemplate, SocketSpec};

struct Scene {
    library: NodeLibrary,
    graph: Graph,
    /// The stream wire, drawn whole, that has to go round the blocker.
    stream: ConnectionId,
    /// The setting's wires: two from one output, so they are stubs.
    shared: Vec<ConnectionId>,
}

/// A stream that has a node in its way, and a setting shared by two users
/// whose wires would cross the same ground.
fn scene(users: usize) -> Scene {
    let mut library = NodeLibrary::new();
    let stream_ty = library.types.add("Stream", Color32::from_rgb(0xC0, 0x60, 0x40));
    let setting_ty = library.types.register(DataTypeBuilder::new("Setting", Color32::from_rgb(0x80, 0xC0, 0x40)).stub(true));
    let source = library.register(NodeTemplate::new("source", "Source").output(SocketSpec::new("out", stream_ty)));
    let sink = library.register(NodeTemplate::new("sink", "Sink").input(SocketSpec::new("in", stream_ty)));
    let blocker = library.register(NodeTemplate::new("blocker", "Blocker").input(SocketSpec::new("in", stream_ty)));
    let setting = library.register(NodeTemplate::new("setting", "Setting").output(SocketSpec::new("value", setting_ty)));
    let user = library.register(NodeTemplate::new("user", "User").input(SocketSpec::new("value", setting_ty)));

    let mut graph = Graph::new();
    let a = graph.add_node(&library, source, pos2(0.0, 0.0));
    let b = graph.add_node(&library, sink, pos2(700.0, 0.0));
    graph.add_node(&library, blocker, pos2(330.0, -10.0));
    let stream = graph.connect(&library, (a, "out"), (b, "in")).unwrap();

    let s = graph.add_node(&library, setting, pos2(0.0, 120.0));
    let shared = (0..users)
        .map(|i| {
            let u = graph.add_node(&library, user, pos2(700.0, -80.0 + 60.0 * i as f32));
            graph.connect(&library, (s, "value"), (u, "value")).unwrap()
        })
        .collect();
    Scene { library, graph, stream, shared }
}

fn waypoints(graph: &Graph, id: ConnectionId) -> Vec<nodez::emath::Pos2> {
    graph.connection(id).unwrap().waypoints.clone()
}

#[test]
fn stubbed_wires_get_no_route_and_take_no_lanes() {
    let style = EditorStyle::default();
    let Scene { library, mut graph, stream, shared } = scene(2);
    // A route left over from before they were stubs goes.
    for id in &shared {
        graph.connection_mut(*id).unwrap().waypoints = vec![pos2(1.0, 2.0)];
    }
    route_wires(&mut graph, &library, &style).unwrap();
    for id in &shared {
        assert!(waypoints(&graph, *id).is_empty(), "a stubbed wire was routed");
    }

    // The stream is routed exactly as if the stubbed wires were not there.
    let mut alone = graph.clone();
    for id in &shared {
        alone.disconnect(*id);
    }
    route_wires(&mut alone, &library, &style).unwrap();
    assert_eq!(waypoints(&graph, stream), waypoints(&alone, stream));
    assert!(!waypoints(&graph, stream).is_empty(), "the blocker should force a route");
}

#[test]
fn a_wire_to_a_single_user_is_routed_like_any_other() {
    let style = EditorStyle::default();
    let Scene { library, mut graph, shared, .. } = scene(1);
    graph.connection_mut(shared[0]).unwrap().waypoints = vec![pos2(1.0, 2.0)];
    route_wires(&mut graph, &library, &style).unwrap();
    // Routed afresh, so the made-up waypoint is gone either way; what shows
    // it was routed rather than skipped is matching a plain route.
    let mut plain = graph.clone();
    let plain_style = EditorStyle { stub_wires: false, ..EditorStyle::default() };
    route_wires(&mut plain, &library, &plain_style).unwrap();
    assert_eq!(waypoints(&graph, shared[0]), waypoints(&plain, shared[0]));
}

#[test]
fn with_stubs_switched_off_every_wire_is_routed() {
    let style = EditorStyle { stub_wires: false, ..EditorStyle::default() };
    let Scene { library, mut graph, shared, .. } = scene(2);
    route_wires(&mut graph, &library, &style).unwrap();
    // The setting's wires pass the blocker too, so routed they bend.
    assert!(shared.iter().any(|id| !waypoints(&graph, *id).is_empty()), "no shared wire was routed");
}
