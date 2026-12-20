//! The editor.
//!
//! [`EditorStyle`] and the geometry here say where everything an editor draws
//! goes, worked out from the graph alone. They are shared by every front end;
//! the egui one, [`NodeEditor`], is behind the `egui` feature.

mod action;
mod arrange;
pub mod history;
mod geometry;
mod style;
mod wire;

#[cfg(feature = "egui")]
mod draw;
#[cfg(feature = "egui")]
mod editor;
#[cfg(feature = "egui")]
mod menu;
#[cfg(feature = "egui")]
mod widgets;
#[cfg(test)]
mod route_check;
#[cfg(test)]
mod stack_check;

#[cfg(feature = "egui")]
pub use editor::{EditorResponse, EditorState, NodeEditor};
pub use action::EditorAction;
pub use arrange::{auto_layout, route_wires};
pub use geometry::{
    NodeGeometry, RowGeometry, RowKind, SocketGeometry, Viewport, bezier_point, free_position,
    comment_height, distance_to_bezier, node_geometry, node_size, socket_anchor, wire_path,
};
pub use style::{EditorStyle, ScrollMode};
pub use wire::{WireMesh, lerp_color, wire_mesh};
