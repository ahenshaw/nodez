//! The quickstart's graph in a blit window.
//!
//!     cargo run -p nodez-blit --example blit_quickstart

use nodez::emath::pos2;
use nodez::{Evaluate, Fold, Graph, NodeError, NodeLibrary, NodeType, Rules, SocketType};
use nodez_blit::NodeEditor;

#[derive(Debug, NodeType)]
#[node(category = "Input", output = String)]
struct Text {
    #[input(hint = "text\u{2026}")]
    value: String,
}

#[derive(Debug, NodeType)]
#[node(category = "Build", output = String, label = "Join Path")]
struct Join {
    #[param(default = "/")]
    separator: String,
    #[input]
    parts: Vec<String>,
}

#[derive(Clone, Debug, SocketType, NodeType)]
#[socket(description = "Where a page lives.")]
#[node(category = "Build", output = Self)]
struct Address {
    #[input(default = "example.com")]
    host: String,
    #[input(default = 443, min = 1, max = 65535)]
    port: i64,
    #[input]
    path: String,
}

#[derive(Debug, NodeType)]
#[node(category = "Output", produces = String)]
struct Collect {
    #[input]
    addresses: Vec<Address>,
}

struct Urls;
impl Fold for Urls {}

impl Evaluate<Urls> for Text {
    fn evaluate(&self) -> Result<String, NodeError> {
        Ok(self.value.clone())
    }
}

impl Evaluate<Urls> for Join {
    fn evaluate(&self) -> Result<String, NodeError> {
        Ok(self.parts.join(&self.separator))
    }
}

impl Evaluate<Urls> for Collect {
    fn evaluate(&self) -> Result<String, NodeError> {
        Ok(self
            .addresses
            .iter()
            .map(|a| format!("{}:{}/{}", a.host, a.port, a.path))
            .collect())
    }
}

fn main() -> Result<(), nodez_blit::RunError> {
    let mut library = NodeLibrary::new();
    Rules::<Urls>::new().register_all::<(Text, Join, Address, Collect)>(&mut library);
    let mut graph = starting_graph(&library);

    let mut editor = NodeEditor::new();
    nodez_blit::run("nodez + blit", move |ui| {
        editor.show(ui, &library, &mut graph);
    })
}

fn starting_graph(library: &NodeLibrary) -> Graph {
    let mut graph = Graph::new();
    let mut add = |id: &str| graph.add_node(library, library.id(id).unwrap(), pos2(0.0, 0.0));
    let docs = add("text");
    let page = add("text");
    let path = add("join");
    let address = add("address");
    let collect = add("collect");

    graph
        .node_mut(docs)
        .unwrap()
        .set_input_value("value", "docs");
    graph
        .node_mut(page)
        .unwrap()
        .set_input_value("value", "quickstart");
    for (from, to, socket) in [
        (docs, path, "parts"),
        (page, path, "parts"),
        (path, address, "path"),
        (address, collect, "addresses"),
    ] {
        graph.connect(library, (from, "out"), (to, socket)).unwrap();
    }
    let _ = nodez::layered(
        &mut graph,
        &nodez::LayoutOptions::default(),
        |graph, node| nodez::node_size(graph, library, node, &nodez::EditorStyle::default()),
    );
    graph
}
