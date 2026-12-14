//! Every kind of value a node can edit, in a vizia window.
//!
//!     cargo run -p nodez-vizia --example vizia_widgets
//!
//! Drag a number sideways, or click it to type one. Click a text field to
//! type, a dropdown to pick, a swatch to mix a color. `Shift+A` adds a node,
//! `Ctrl+Z` takes an edit back.

use nodez::ecolor::Color32;
use nodez::emath::pos2;
use nodez::{Graph, NodeLibrary, NodeTemplate, ParamSpec, SocketSpec, Value, Widget};
use std::cell::RefCell;
use std::rc::Rc;

use nodez_vizia::vizia::prelude::*;
use nodez_vizia::{EditorHost, EditorResponse, NodeEditor, Parts};

fn main() -> Result<(), ApplicationError> {
    let mut library = NodeLibrary::new();
    let number = library
        .types
        .add("Number", Color32::from_rgb(0xA1, 0xA1, 0xA1));
    let text = library
        .types
        .add("Text", Color32::from_rgb(0x70, 0xB2, 0xFF));
    let shape = library
        .types
        .add("Shape", Color32::from_rgb(0x00, 0xD6, 0xA3));

    let value = library.register(
        NodeTemplate::new("value", "Value")
            .category("Input")
            .input(
                SocketSpec::new("amount", number)
                    .editable(Widget::float())
                    .default_value(0.5),
            )
            .output(SocketSpec::new("value", number)),
    );
    let label = library.register(
        NodeTemplate::new("label", "Label")
            .category("Input")
            .input(
                SocketSpec::new("text", text).editable(Widget::text_hint("say something\u{2026}")),
            )
            .param(ParamSpec::new(
                "notes",
                Widget::Text {
                    multiline: true,
                    hint: "notes\u{2026}".into(),
                },
            ))
            .output(SocketSpec::new("text", text)),
    );
    let shape_node = library.register(
        NodeTemplate::new("shape", "Shape")
            .category("Build")
            .input(
                SocketSpec::new("size", number)
                    .editable(Widget::float_range(0.0, 10.0))
                    .default_value(2.0),
            )
            .input(
                SocketSpec::new("sides", number)
                    .editable(Widget::int_range(3, 12))
                    .default_value(6),
            )
            .input(SocketSpec::new("caption", text).editable(Widget::text()))
            .param(ParamSpec::new(
                "kind",
                Widget::combo(["Polygon", "Star", "Ring"]),
            ))
            .param(ParamSpec::new("filled", Widget::Checkbox).default_value(true))
            .param(
                ParamSpec::new("opacity", Widget::Slider { min: 0.0, max: 1.0 }).default_value(0.8),
            )
            .param(
                ParamSpec::new("fill", Widget::Color { alpha: true })
                    .default_value(Value::Color([0.9, 0.4, 0.2, 1.0])),
            )
            .param(ParamSpec::new("offset", Widget::Vec2 { speed: 0.1 }))
            .param(ParamSpec::new("rotation", Widget::Vec3 { speed: 1.0 }))
            .output(SocketSpec::new("shape", shape)),
    );
    let scene = library.register(
        NodeTemplate::new("scene", "Scene")
            .category("Output")
            .input(SocketSpec::new("shapes", shape).multi())
            .input(SocketSpec::new("title", text).editable(Widget::text())),
    );

    let mut graph = Graph::new();
    let v = graph.add_node(&library, value, pos2(0.0, 0.0));
    let l = graph.add_node(&library, label, pos2(0.0, 160.0));
    let s = graph.add_node(&library, shape_node, pos2(260.0, 0.0));
    let o = graph.add_node(&library, scene, pos2(560.0, 60.0));
    let _ = graph.connect(
        &library,
        nodez::SocketRef::new(v, "value"),
        nodez::SocketRef::new(s, "size"),
    );
    let _ = graph.connect(
        &library,
        nodez::SocketRef::new(l, "text"),
        nodez::SocketRef::new(o, "title"),
    );
    let _ = graph.connect(
        &library,
        nodez::SocketRef::new(s, "shape"),
        nodez::SocketRef::new(o, "shapes"),
    );

    let mut editor = NodeEditor::new();
    editor.node_menu = vec!["Say hello".into()];
    let shared = Rc::new(RefCell::new(Logged {
        editor,
        library,
        graph,
    }));
    nodez_vizia::run("nodez + vizia: widgets", move |cx| {
        nodez_vizia::NodeCanvas::new(cx, shared.clone()).size(Stretch(1.0));
    })
}

/// The editor and what it edits, printing everything the editor does.
struct Logged {
    editor: NodeEditor,
    library: NodeLibrary,
    graph: Graph,
}

impl EditorHost for Logged {
    type Node = nodez::DynNode;

    fn parts(&mut self) -> Parts<'_, Self::Node> {
        Parts {
            editor: &mut self.editor,
            library: &self.library,
            graph: &mut self.graph,
        }
    }

    fn respond(&mut self, _: &mut EventContext, response: EditorResponse) {
        for action in &response.actions {
            eprintln!("{action:?}");
        }
    }
}
