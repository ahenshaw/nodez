//! # nodez-vizia
//!
//! The [`nodez`] node editor, drawn with [vizia], a retained-mode GUI
//! framework that renders through Skia.
//!
//! The graph, its node types and everything that walks it are `nodez`'s own;
//! this crate only draws them. Node sizes, socket positions and wires come
//! from the same geometry the egui and blit editors use, so a graph looks the
//! same in all three.
//!
//! ```no_run
//! use std::{cell::RefCell, rc::Rc};
//! use nodez::emath::pos2;
//! use nodez::{Graph, NodeLibrary, NodeTemplate, SocketSpec};
//! use nodez_vizia::{GraphEditor, NodeCanvas, vizia::prelude::*};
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
//! let shared = Rc::new(RefCell::new(GraphEditor::new(library, graph)));
//! nodez_vizia::run("nodez", move |cx| {
//!     NodeCanvas::new(cx, shared.clone()).size(Stretch(1.0));
//! })
//! .unwrap();
//! ```
//!
//! [`NodeCanvas`] is a vizia view, so it sits in a vizia layout like any
//! other. It takes the egui editor's mouse and keys, listed on
//! [`NodeEditor`]; values are edited in place, with vizia's own text box for
//! typing, and every edit can be undone.
//!
//! [vizia]: https://github.com/vizia/vizia

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

mod app;
mod editor;
mod paint;
mod view;

// The vizia this crate was built against, for an app that builds more UI
// around the editor.
pub use vizia;

pub use app::{Command, EditorApp, Pieces, Preview};
pub use editor::{EditorResponse, EditorState, NodeEditor};
pub use view::{EditorHost, GraphEditor, NodeCanvas, Parts, Refresh};

use vizia::prelude::*;

/// Open a window titled `title`, built by `content`, and block until it is
/// closed.
///
/// ```no_run
/// use nodez_vizia::vizia::prelude::*;
///
/// nodez_vizia::run("hello", |cx| {
///     Label::new(cx, "a window");
/// })
/// .unwrap();
/// ```
pub fn run(title: &str, content: impl Fn(&mut Context) + 'static) -> Result<(), ApplicationError> {
    run_sized(title, (1280, 800), content)
}

/// [`run`], in a window of `size` logical pixels.
pub(crate) fn run_sized(
    title: &str,
    size: (u32, u32),
    content: impl Fn(&mut Context) + 'static,
) -> Result<(), ApplicationError> {
    let title = title.to_owned();
    Application::new(move |cx| {
        Window::new(cx, content).title(title).inner_size(size);
    })
    .run()
}
