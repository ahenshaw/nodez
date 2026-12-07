//! # nodez-blit
//!
//! The [`nodez`] node editor, drawn with [blit], an immediate-mode UI toolkit.
//!
//! The graph, its node types and everything that walks it are `nodez`'s own;
//! this crate only draws them. Node sizes, socket positions and wires come
//! from the same geometry the egui editor uses, so a graph looks the same in
//! either.
//!
//! ```no_run
//! use nodez::emath::pos2;
//! use nodez::{Graph, NodeLibrary, NodeTemplate, SocketSpec};
//! use nodez_blit::NodeEditor;
//!
//! let mut library = NodeLibrary::new();
//! let number = library.types.add("Number", nodez::auto_color("Number"));
//! let source = library.register(NodeTemplate::new("source", "Source").output(SocketSpec::new("out", number)));
//! let sink = library.register(NodeTemplate::new("sink", "Sink").input(SocketSpec::new("in", number)));
//!
//! let mut graph = Graph::new();
//! let a = graph.add_node(&library, source, pos2(0.0, 0.0));
//! let b = graph.add_node(&library, sink, pos2(240.0, 0.0));
//! graph.connect(&library, (a, "out"), (b, "in")).unwrap();
//!
//! let mut editor = NodeEditor::new();
//! nodez_blit::run("nodez", move |ui| {
//!     editor.show(ui, &library, &mut graph);
//! })
//! .unwrap();
//! ```
//!
//! [`NodeEditor::show`] takes any blit [`Ui`](blit::Ui) whose context can draw
//! blit's 2D commands and text, so the editor can sit inside a larger blit
//! app as well as fill a window of its own.
//!
//! [blit]: https://github.com/nicoburniske/blit

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

#[cfg(feature = "desktop")]
mod desktop;
mod editor;
mod paint;

// The blit this crate was built against, for an app that builds more UI
// around the editor.
pub use blit;
pub use blit_gui;

#[cfg(feature = "desktop")]
pub use desktop::{Context, RunError, Ui, run};
pub use editor::{EditorResponse, NodeEditor};
pub use paint::Canvas;
