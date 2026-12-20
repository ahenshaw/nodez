# nodez
> [!NOTE]
> This code (and documentation) are created with a great deal of
> AI assistance.  However, this is a library that I needed and I didn't
> like the look-and-feel, nor the usage model, of the existing node-editing
> libraries. This library will be maintained, as it is needed for another
> (non-AI) project.


A Blender-style node editor for [egui](https://github.com/emilk/egui), with a
typed graph you can walk. The same editor and app also come drawn with
[blit](#drawing-it-with-blit) and with [vizia](#drawing-it-with-vizia), for a
program without egui.

Sockets are color-coded and typed: the editor refuses a drag between
incompatible sockets, and so does the API, so a graph on disk is always
well-typed. You describe your nodes as Rust structs and the rest is generated.

**[Try the demo in your browser →](https://ahenshaw.github.io/nodez/)**

[![The demo app: a node graph on the left, the config it generates on the right](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/screenshot.png)](https://ahenshaw.github.io/nodez/)

## Quickstart

```toml
[dependencies]
nodez = { version = "0.9", features = ["derive", "app"] }
```

There is no need to add `egui` or `eframe` yourself: use `nodez::egui` and
`nodez::eframe`, which are the versions nodez was built against. A separate
`cargo add egui` takes the newest egui, and once that moves past nodez's, the
two copies' types no longer fit together.

Four kinds of node that build URLs. This is a whole program:

```rust
use nodez::app::{EditorApp, Preview};
use nodez::eframe;
use nodez::{Evaluate, Fold, Graph, NodeError, NodeLibrary, NodeType, Payload, Rules,
            SocketType};

// 1. Kinds of node. A field with #[input] is a socket, a bare field is a
//    parameter drawn in the body, and the field's type does the rest.
#[derive(Debug, NodeType)]
#[node(category = "Input", output = String)]
struct Text {
    #[input(hint = "text…")]
    value: String,
}

#[derive(Debug, NodeType)]
#[node(category = "Build", output = String, label = "Join Path")]
struct Join {
    #[param(default = "/")]
    separator: String,
    #[input]
    parts: Vec<String>,            // Vec: accepts any number of links
}

// A struct of plain data can be its own node and its own wire type. Its
// inputs fill its fields and it is what comes out, so it needs no evaluate.
#[derive(Clone, Debug, SocketType, NodeType)]
#[node(category = "Build", output = Self)]
struct Address {
    #[input(default = "example.com")]
    host: String,
    #[input(default = 443, min = 1, max = 65535)]
    port: i64,                     // i64 is editable, so it gets a drag box
    #[input]
    path: String,
}

#[derive(Debug, NodeType)]
#[node(category = "Output", produces = String)]
struct Collect {
    #[input]
    addresses: Vec<Address>,       // Address has no editor: link-only
}

// 2. What the other kinds do. A `Fold` names one way of walking the graph. It
//    is unrelated to a category, which only groups nodes in the menu.
struct Urls;
impl Fold for Urls {}

impl Evaluate<Urls> for Text {
    fn evaluate(&self) -> Result<String, NodeError> { Ok(self.value.clone()) }
}
impl Evaluate<Urls> for Join {
    fn evaluate(&self) -> Result<String, NodeError> {
        Ok(self.parts.join(&self.separator))
    }
}
impl Evaluate<Urls> for Collect {
    fn evaluate(&self) -> Result<String, NodeError> {
        Ok(self.addresses.iter().map(Address::url).collect::<Vec<_>>().join("\n"))
    }
}

impl Address {
    fn url(&self) -> String {
        let scheme = if self.port == 443 { "https" } else { "http" };
        format!("{scheme}://{}:{}/{}", self.host, self.port, self.path)
    }
}

// 3. A window.
fn main() -> eframe::Result {
    let mut library = NodeLibrary::new();
    let mut rules = Rules::<Urls>::new();
    rules.register_all::<(Text, Join, Address, Collect)>(&mut library);

    EditorApp::new(library)
        .title("nodez quickstart")
        .preview(move |graph, library| Preview::text(run(graph, library, &rules)))
        .run()
}

fn run(graph: &Graph, library: &NodeLibrary, rules: &Rules<Urls>) -> String {
    let graph = &graph.flatten(library); // open any groups made in the editor
    let Some(target) = graph.nodes_of_template(library.id("collect").unwrap()).next()
    else { return "add a Collect node".to_owned() };
    match graph.evaluate::<Payload, NodeError>(library, target.id, |ctx| rules.run(&ctx)) {
        Ok(payload) => *payload.downcast::<String>().unwrap_or_default(),
        Err(e) => e.to_string(),
    }
}
```

```
cargo run -p nodez --features derive,app --example quickstart
```

Or [run it in your browser](https://ahenshaw.github.io/nodez/quickstart/).

[![The quickstart: five nodes building a URL](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/quickstart.png)](https://ahenshaw.github.io/nodez/quickstart/)

## The derive, at a glance

Everything is optional; the second column is what you get if you say nothing.

**`#[derive(SocketType)]` — a value that travels along a wire**

| `#[socket(…)]` | default | |
|---|---|---|
| `color = "#RRGGBB"` | hashed from the name | the socket and the wires leaving it |
| `shape = "…"` | `circle` | `circle`, `diamond`, `diamond_dot`, `square` |
| `widget = …` | none | `text`, `int`, `float`, `checkbox`, `choice` |
| `name = "…"` | the type's own name | what it registers and displays as |
| `description = "…"` | — | socket tooltip |
| `wildcard` | off | connects to every other type |
| `rename = "…"` | variant name, kebab-cased | on an enum variant: its spelling in the dropdown |

A type with a `widget` can be typed into when nothing is wired to it; one
without is link-only. `choice` wants a fieldless enum, the rest a one-field
tuple struct: `text` over `String`, `checkbox` over `bool`, `int` over any
integer and `float` over `f32` or `f64`. The newtype takes its field's editor,
so `struct Level(u8)` is clamped to 0–255. Those field types are wire types
already, so a field that is just a string or a number needs no wrapper. Each
width is its own type: `f64` is Float and `f32` is Float32, and the two do not
connect.

So is a `Vec` of any wire type: `Vec<String>` registers as `List<Text>`, in
Text's color with a square socket, and is link-only. A node can say
`output = Vec<String>` without declaring a list type of its own. A map is the
same: `HashMap<String, f64>` registers as `Map<Text, Float>` and
`BTreeMap<String, f64>` as `SortedMap<Text, Float>`, in the value's color, and
the two do not connect.

**`#[derive(NodeType)]` — a kind of node**

| `#[node(…)]` | default | |
|---|---|---|
| `id = "…"` | struct name, snake_cased | what saved files refer to |
| `label = "…"` | struct name, title-cased | shown in the header and the menu |
| `category = "…"` | `Misc` | menu grouping and header tint |
| `description = "…"` | — | tooltip in the add menu |
| `keywords = "a, b"` | — | extra terms the add-menu search matches |
| `width = …` | `150.0` | starting body width; rarely worth setting |
| `output = T` | none | an output socket carrying `T`, **and** `Output = T` |
| `produces = T` | `()` | `Output = T` with no socket, for a sink |
| `output_name = "…"` | `out` | renames the output socket |
| `header_color = "#RRGGBB"` | from the category | overrides the tint for this kind alone |

`output` and `produces` both fix the type your `evaluate` returns; only `output`
also puts a socket on the node. A node with nothing downstream — the root of a
document, say — uses `produces`. Giving both is a compile error, and so is
returning anything else from `evaluate`.

A struct of plain data can be its own node. Say `output = Self` (and derive
`SocketType` too, so it can travel along a wire) or `produces = Self` at the
root, and the derive writes `evaluate` for you, in every fold: the node's
inputs fill the struct's fields, and the struct is what comes out. A tree of
config structs then needs no code beyond the derives:

```rust
#[derive(Clone, Debug, SocketType, NodeType)]
#[node(output = Self)]
struct Vehicle {
    #[input(default = "uav-1")]
    name: String,
    #[input(default = 12.0)]
    max_speed: f64,
}

#[derive(Clone, Debug, NodeType)]
#[node(produces = Self)]
struct MissionConfig {
    #[input]
    vehicles: Vec<Vehicle>,
}
```

Such a node cannot have an `evaluate` of its own; one that must check its
inputs names a different output type.

A struct of plain data can be its own node. Say `output = Self` (and derive
`SocketType` too, so it can travel along a wire) or `produces = Self` at the
root, and the derive writes `evaluate` for you, in every fold: the node's
inputs fill the struct's fields, and the struct is what comes out. A tree of
config structs then needs no code beyond the derives:

```rust
#[derive(Clone, Debug, SocketType, NodeType)]
#[node(output = Self)]
struct Vehicle {
    #[input(default = "uav-1")]
    name: String,
    #[input(default = 12.0)]
    max_speed: f64,
}

#[derive(Clone, Debug, NodeType)]
#[node(produces = Self)]
struct MissionConfig {
    #[input]
    vehicles: Vec<Vehicle>,
}
```

Such a node cannot have an `evaluate` of its own; one that must check its
inputs names a different output type.

**Fields**

| you write | you get |
|---|---|
| `#[input] x: T` | a socket that must be wired |
| `#[input] x: Option<T>` | a link-only socket that may be wired |
| `#[input] x: Vec<T>` | a socket accepting any number of links, in order |
| `#[input] x: Multi<T>` | the same, also remembering which node each value came from |
| `#[input(one)] x: Vec<T>` | a socket that must be wired, by one link carrying a list |
| `#[input] x: Vec<Vec<T>>` | any number of links, each carrying a list |
| `x: T` (no attribute) | a parameter, drawn in the body, never wired |

| `#[input(…)]`, `#[param(…)]` | |
|---|---|
| `default = …` | what a new node starts with |
| `label = "…"` | the row's label; `""` hides it |
| `hint = "…"` | placeholder shown in an empty text box |
| `description = "…"` | socket tooltip |
| `min = …`, `max = …` | clamp a numeric widget, per socket rather than per type |
| `hide_label` | parameters only: let the widget fill the row |

A `Vec` socket draws one attachment point per link plus an empty one below
them, so where you drop a wire decides where it lands in the order, and dragging
a link up or down reorders it. The order is stored per link, not inferred from
when it was made.

`Option` only says something on a link-only socket. An editable one always has a
value, whether or not anything is wired to it, so an `Option<String>` would
never be `None`; a debug assertion says so when a template is built.

## What a fold is

`Fold` names one way of walking the graph. It is a marker type holding nothing:

```rust
struct Urls;
impl Fold for Urls {}
```

It exists so a node kind can be evaluated more than one way without having to
pick one — the real thing and a redacted preview, say. `Rules<F>` holds the
rules for one fold, and you can build several over the same library:

```rust
impl Evaluate<Urls>    for Address { .. }
impl Evaluate<Preview> for Address { .. }
```

A fold varies *how* each node computes, not what it produces: every node still
yields whatever its output socket declares, because that is what the nodes
downstream read back. If you only ever walk the graph one way — and most
projects do — one marker type is all you will write, and it costs two lines.

## What a category is

`category` is a string you invent. It does three things, all cosmetic:

- groups nodes under a heading in the `Shift+A` menu and in the palette
- gives every node in it the same header tint
- is matched by the add-menu search, so typing `build` finds the whole group

Nothing in the library knows the names. `Input`, `Build` and `Output` in the
quickstart are only what that example chose, and they are unrelated to the fold
marker beside them. Categories appear in the menu in the order you register
them, and exist as soon as a node names one.

A node naming no category lands in `Misc` and takes a header color derived from
its own id, so uncategorised nodes stay distinguishable from each other.

## Controls

| | |
|---|---|
| `LMB` | select; drag on empty canvas to box-select |
| `Shift`+`LMB` | add to the selection |
| `MMB` drag, trackpad scroll | pan |
| Wheel, `Ctrl`+scroll, pinch | zoom about the cursor |
| `Shift`+`A` | add-node search |
| Drag a wire into empty space | add-node search, filtered to what can take it |
| Drag off a wired input | pick the wire up and move it |
| `Ctrl`+drag, double-click a wire | cut wires |
| `G` | grab: the selection follows the pointer, `Esc` cancels |
| `Shift`+`D` | duplicate, keeping the wires between the copies |
| `X` / `Del` | delete the selection |
| `H` / `M` | collapse / mute |
| `Ctrl`+`G` / `Alt`+`G` | make a group of the selection / ungroup the selected groups |
| `Ctrl`+`Z` / `Ctrl`+`Shift`+`Z` | undo / redo any edit: a value, a wire, a node, a move |
| `A` / `Alt`+`A` | select all / none |
| `Home` / `.` | frame everything / the selection |
| Double-click a header | rename |
| `RMB` › Comment…, double-click a comment | write or edit the comment under a node |
| `RMB` on a node | context menu, including align and spacing |

## Making the app your own

`EditorApp` is built from pieces, and every one of them is yours to place,
leave out, or add to. Small changes are a call each:

```rust
EditorApp::new(library)
    // A button after the built-in ones.
    .toolbar(|ui, app| {
        if ui.button("Copy JSON").clicked()
            && let Ok(json) = app.graph.to_json(&app.library)
        {
            ui.ctx().copy_text(json);
        }
    })
    // An entry in every node's right-click menu.
    .node_menu("Reset to defaults", |app, node| {
        app.edit(|graph, library| {
            let node = graph.node_mut(node).unwrap();
            node.data = NodeData::new(library.expect(node.template));
        });
    })
```

`app.edit` is how a change made from outside the canvas joins in: it can be
undone like any other, and the preview and the wires keep up with it.

For more than that, `.layout` arranges the window yourself. It is called
every frame with the app, whose pieces each draw into whatever `Ui` they are
given: `show_canvas`, `show_toolbar`, `show_palette`, `show_inspector`,
`show_preview` and `show_status`. Leave one out and it is gone; put your own
panels beside them.

```rust
EditorApp::new(library)
    .layout(|ui, app| {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| app.show_toolbar(ui));
        });
        egui::Panel::left("palette").show(ui, |ui| app.show_palette(ui));
        egui::Panel::right("mine").show(ui, |ui| {
            ui.heading("Mine");
            ui.label(format!("{} nodes", app.graph.node_count()));
        });
        egui::CentralPanel::no_frame().show(ui, |ui| app.show_canvas(ui));
    })
```

`show_canvas` is the one every layout needs: it is the editor, and it is what
regenerates the preview, routes the wires, opens groups and asks before
unsaved work is lost.

[`custom_app`](nodez/examples/custom_app.rs) does all of this, with a panel
showing the graph as it would be saved —
[run it in your browser](https://ahenshaw.github.io/nodez/custom_app/).

```
cargo run -p nodez --features derive,app --example custom_app
```

## Saving a graph

```rust
let json = graph.to_json(&library)?;
let (graph, repairs) = Graph::from_json(&json, &library)?;
```

What is saved is everything the graph looks like: each node's position,
width, title, collapsed and muted state, values and parameters; each wire and
the route it takes; the drawing order; and, if one is set with
`graph.set_view`, where the editor was looking. `EditorApp`'s Save sets the
view, so a graph opens the way it was left.

Node kinds are written by name, so a file reads back with a library that
registers them in another order or has gained some since. Anything that
cannot be matched — a node kind that has gone, a wire into a socket that has
— is dropped, and `repairs` counts it. Groups are not inside the file: they
live in the library, and a graph that uses one needs it loaded, which
`groups_dir` does.

## Reading a graph

`Graph` is a DAG, and everything below is on it.

| | |
|---|---|
| `nodes()`, `connections()`, `nodes_of_template()` | contents |
| `incoming()`, `outgoing()`, `links_into()`, `links_from()` | wires at a node or socket |
| `predecessors()`, `successors()` | immediate neighbors |
| `ancestors()`, `descendants()`, `walk()` | transitive walks, as iterators |
| `roots()`, `sinks()`, `isolated()` | ends of the graph |
| `topological_order()`, `dependency_order()` | evaluation order |
| `components()`, `depths()`, `find_cycle()` | shape |
| `evaluate()`, `evaluate_all()` | folds |

`evaluate` visits only what the target depends on; `evaluate_all` visits
everything. Both hand each node the results of everything upstream.

```rust
graph.connect(&library, (a, "out"), (b, "parts"))?;      // Ok
graph.connect(&library, (b, "out"), (a, "parts"))        // Err(WouldCycle)
graph.can_connect(&library, &from, &to)                   // Err: "Text cannot drive Int"
```

Graphs serialize with serde, and `Graph::validate` repairs one loaded against a
library that has since changed.

## Arranging nodes

`nodez::layered` arranges a whole graph into columns — good for one built in
code, or for tidying up after a load. `align` and `distribute` work on a
handful of nodes instead, and are what the editor's `RMB` → Align menu calls.

Dependency fixes which column a node *may* be in, not which one it is in.
Taking depth at its word puts every source node in one tall first column, a
whole graph away from the one node each of them feeds. What `layered` picks
instead is the assignment that makes the wires as short as they can be in
total — solved exactly, by network simplex, not approached by sliding nodes
about — so an image node ends up beside the service that uses it. Heights are
settled separately and by eye: each node wants to be level with the average of
its neighbours, and each column is packed in that order, so a wire between two
columns is close to straight. `sweeps` says how many passes to spend on the
ordering and the heights; zero leaves nodes in id order with each column
centred.

```rust
nodez::align(&mut graph, editor.state.selection(), nodez::Align::Left, size_of);
nodez::distribute(&mut graph, ids, nodez::Axis::Y, nodez::Spacing::Even, size_of);
```

`Spacing::Even` equalizes the gaps and leaves the outermost two nodes where
they are; `Spacing::Fixed(gap)` stacks everything a set distance apart. Gaps go
between bounding boxes, so nodes of different heights come out evenly spaced
rather than evenly staggered. Both return the nodes that actually moved.

All three take a `size_of` closure so they can measure what the editor draws:

```rust
|graph, node| nodez::node_size(graph, library, node, style)
```

## Keeping wires out from under nodes

Columns alone do not stop a wire from crossing whatever stands between its
ends, so `route_links` steers those around. Run it after `layered` — the
demo's Auto layout button does both:

```rust
nodez::layered(&mut graph, &LayoutOptions::default(), size_of)?;
nodez::route_links(&mut graph, &RouteOptions::default(), size_of, anchor_of)?;
```

`anchor_of` says where a wire attaches, which `socket_anchor` answers:

```rust
|graph, socket, kind, slot| {
    let node = graph.node(socket.node)?;
    nodez::socket_anchor(graph, library, node, style, kind, &socket.socket, slot)
}
```

`slot` is the link's `order`, which is what picks the attachment point on a
multi-input. Ignore it and every wire past the first is routed to the wrong
one.

A wire whose own curve already clears every node and goes over no other wire
is left alone, so simple graphs keep their plain noodles. Anything else is
given an orthogonal path, found by searching the grid of lines a clearance out
from every node's sides for the cheapest way through. Three things cost: the
ground the wire covers, each corner it turns (`bend`), and each wire already
drawn that it goes over (`cross`). The curve is priced in the same pixels, so
a wire keeps its noodle unless a route works out cheaper — which is what stops
a long diagonal being drawn straight across five other wires when dropping to
its socket's height first would cross two.

Every wire is routed twice: once against the wires before it, and again
against the finished picture, so a wire that went the long way round to dodge
three crossings is not left sitting in front of six that had not been placed
yet.

Wires sharing a height are fanned apart across the run, and wires sharing a
channel each get their own line down it, as far as the channel allows. A
narrow channel crowds them rather than overflowing into the columns either
side, so widen `column_gap` if a graph needs more room than it has.

It writes `Connection::waypoints`, points the wire bends through. Those are
only how the wire is drawn: traversal, evaluation and the config you generate
see exactly what they would have seen unrouted. An unrouted graph serializes
without the field at all.

`RouteOptions` carries a copy of the wire shape (`curvature`, `min_curve`,
`max_curve`) so the router can judge where a wire really goes. If you change
those on `EditorStyle`, change them here too.

Routing is a choice, not the house style. `Graph::clear_routing` straightens
every wire again, and `EditorApp` carries the toggle for you:

```rust
EditorApp::new(library).routing(false)   // plain noodles
```

The editor's Route box flips it live, and while it is on the wires are
re-routed as the graph changes, so moving a node does not leave its wires
bent around where it used to be. Routing runs once an edit or a drag finishes,
never while one is in flight.

`clear_routing` returns how many wires were carrying a bend, and clearing
`waypoints` on a single connection straightens just that one.

## Which way a wire flows

A wire narrows on its way to the input it feeds, so which end is which can be
read without following it. `EditorStyle::wire_taper` is how far its width
swings either side of `wire_width` — an amount rather than a switch, the way
`wire_width` is, and 0.6 by default.

Either side, not all of it below. A wire is two pixels across and taking a
fraction off two pixels is a difference nobody can see, so the near end is
fattened as much as the far end is thinned. That buys twice the contrast and
leaves `wire_width` meaning the average, as it did.

egui strokes one width at a time, so a wire that changes width cannot be a
stroke: each one is a mesh of three quads per step, a core at full color with
a band either side fading out, which is how egui's own tessellator keeps an
edge from looking like stairs. Below a pixel the core stops shrinking and
starts fading instead, or the thin end would turn from thin into blurry.

The color gradient from the output's type to the input's is still there, so
direction is said twice.

## Marking what is still to be wired

An input that has to be wired and is not gets marked: the node's outline, a
halo behind the socket, and the row's label, all in `EditorStyle`'s
`missing_input`. The socket's own fill is left alone — that color means its
data type, and it is the only thing that does.

Which inputs those are is read off the schema rather than declared. An input
with an inline editor has a value to fall back on, a `Vec<T>` may be empty,
and an `Option<T>` says outright that the node works without it. What is left
is an input with nowhere else to look, which is what `SocketSpec::required`
answers and what the mark is about.

```rust
graph.missing_inputs(&library)                        // every one, as SocketRefs
graph.is_input_missing(&library, node, "image")       // one of them
```

The editor and a generator can then disagree about nothing: the demo's
`--print` refuses the same graph the editor is already marking up. A muted node
is deliberately switched off rather than unfinished, so it is never marked.

`EditorStyle::show_missing_inputs` turns it off, and the demo's Unfilled box
flips it live.

## Comments

A node can carry a comment, drawn under it as GNU Radio Companion draws a
block's. It is `Node::comment`, saved with the graph only when there is one,
so older files load unchanged. Right-click › **Comment…** or a double-click
on the comment edits it. Ctrl+Enter or a click elsewhere finishes, Esc
cancels, and it is one undo step.

A line that starts with ⚠ is drawn in amber. That is how an app can flag
something on a node for someone to look at. The FutureSDR companion uses it
to mark what an imported flowgraph lost. Auto layout and wire routing leave
room under a node for its comment.

## Reusable node groups

A group is a graph used as a node — Blender's node groups, GNU Radio's hier
blocks. It is a *template*, not a node, so it lives in the library rather than
in the document: register it once and every graph that loads the library can
use it, the way a hier block is installed into the block tree.

```rust
nodez::group::register_pads(&mut library);
library.register_group("audio_chain", "Audio Chain", "Flow", inside)?;
```

The interface is read off the inside. A group's inputs are the Group Input
pads in it and its outputs are the Group Output pads, ordered down the canvas,
each contributing the socket it is named after — so moving a pad moves the
socket, and nothing about the interface is written down twice. A pad carries a
wildcard socket, so the group's outer socket takes the type of whatever the
pad is wired to.

Nothing downstream has to know any of this:

```rust
let flat = graph.flatten(&library);   // every group node replaced by its interior
```

Evaluation, traversal and every generator go on seeing one flat graph — which
is what a hier block is once it runs and what a node group is once it renders.
The `gnuradio` example carries one, and its generator needed exactly that one
line.

A group that would contain itself is refused when it is registered, so nothing
downstream has to guard against it.

Groups are written out as ordinary graph documents wrapped in what a graph
cannot say about itself — what the group is called and where it belongs in the
menu:

```json
{ "id": "audio_chain", "label": "Audio Chain", "category": "Flow",
  "graph": { "nodes": { ... } } }
```

The sockets are deliberately *not* in there. They are read off the pads, and
writing them down as well would only give them somewhere to drift from. The
`id` is deliberately not the file's name either: saved graphs refer to a
template by id, so taking it from the filename would mean renaming a file
quietly unmade every document that used what was in it.

```rust
EditorApp::new(library).groups_dir("groups")   // read at startup, written by Ctrl+G
library.load_groups("groups")                  // or do it yourself
```

Reading a directory takes more than one pass. A group built from another has
to be read second and nothing in a file says which, so they are read until a
pass registers nothing; what is left is missing a template or stands in a
circle with another file, and is reported rather than half-registered. A group
short of a template is refused outright rather than read with those nodes
quietly dropped.

In the editor, `Ctrl+G` makes a group of the selection and leaves one node in
its place, double-clicking a group node below its header opens what is inside,
and `Escape` comes back out. `Alt+G`, or Ungroup in a group node's right-click
menu, does the reverse: the nodes inside come back where the group node was,
wired as they were through it, and the group stays in the library for any
other node of it. In code that is `graph.ungroup(&library, node)`. A
breadcrumb in the toolbar says where you are and takes you back. Leaving
re-reads the interface off the pads, so adding a pad while you are inside adds
a socket to every instance.

Not `Tab`, which is what Blender uses and what this wanted to be: egui moves
focus when it sees a Tab, before any widget is asked about it, so a Tab pressed
over the canvas is spent before the canvas can hear it.

## Just the widget

`EditorApp` is a window; `NodeEditor` is the canvas alone, for dropping into an
app you already have.

```rust
let response = self.editor.show(ui, &self.library, &mut self.graph);
if response.changed {
    self.regenerate();
}
```

`response.actions` reports what happened — `NodeAdded`, `Connected`,
`InputChanged`, `ConnectionRejected(..)` — and `editor.state` holds pan, zoom
and selection. `EditorStyle` holds every color and metric, defaulting to
Blender's dark theme; `EditorStyle::light()` is the other preset.

Undo and redo come with it. The editor records its own edits, a drag or a
run of typing into one field as a single step; for a change your app makes
to the graph, call `editor.checkpoint(&graph)` first and `Ctrl`+`Z` takes
that back too. `editor.clear_history()` is for when a different graph is
loaded in its place.

## Drawing it with blit

[blit](https://github.com/nicoburniske/blit) is a newer immediate-mode UI
toolkit for Rust. Like egui, you rebuild the UI from your own state every
frame; unlike egui, each build makes a tree that blit lays out (flex, grid,
absolute) before anything is painted, and its desktop runner draws on the CPU.
[`nodez-blit`](nodez-blit) is nodez drawn with blit instead of egui: the same
graph, the same node types and folds, the same editor and the same app window.

![The quickstart's app in a blit window](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/blit.png)

```
cargo run -p nodez-blit --example blit_quickstart
```

### Which to use

egui is the default and the safer choice. It is mature, runs in a browser (the
demo above is the egui build), and nodez-blit is not on crates.io.

blit is worth a look when you would rather not have egui in your program, when
you are building the rest of your UI in blit anyway, or when size matters. On
the quickstart app, release builds on Linux:

| | egui | blit |
|---|---|---|
| binary, stripped | 11.4 MB | 9.3 MB |
| resident memory, after some use | 153 MB | 30 MB |

The memory figures were taken without a GPU, where egui's OpenGL runs in
software and costs more than it would on a desktop with a graphics driver.
[`docs/blit-vs-egui.md`](docs/blit-vs-egui.md) has the full comparison of the
two toolkits, from porting nodez between them.

### Using it

blit is taken from git rather than crates.io, so nodez-blit is too. Take
`nodez` from the same repository, so that both are one copy of it, and leave
out its default `egui` feature:

```toml
[dependencies]
nodez = { git = "https://github.com/ahenshaw/nodez", default-features = false, features = ["derive", "serde"] }
nodez-blit = { git = "https://github.com/ahenshaw/nodez" }
```

Your node types, `Fold`s and `Evaluate` impls do not change. The
[quickstart](#quickstart) runs under blit with three edits: `EditorApp` and
`Preview` come from `nodez_blit`, `main` returns `nodez_blit::RunError`, and
`pos2` comes from `nodez::emath`, as egui is not there to provide it.

```rust
use nodez::emath::pos2;
use nodez_blit::{EditorApp, Preview};

fn main() -> Result<(), nodez_blit::RunError> {
    // ... the library and graph exactly as before ...
    EditorApp::new(library)
        .graph(graph)
        .title("nodez quickstart")
        .preview(move |graph, library| Preview::text(run(graph, library, &rules)))
        .run()
}
```

`EditorApp` has the egui app's builder: `json_files`, `file`, `groups_dir`,
`style`, `scroll_mode`, `node_menu`, `toolbar`, `edit`, `status` and the rest
mean the same thing, and the window has the same toolbar, palette, inspector,
preview, save and load, and groups. The editor takes the same mouse and keys
(see [Controls](#controls)): every kind of value is edited in place, `Shift+A`
and a dropped wire open the add menu, a right-click opens a node's menu, and
`Ctrl+Z` undoes.

![Every kind of value, edited in a blit window](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/blit-widgets.png)

```
cargo run -p nodez-blit --example blit_widgets
```

### Arranging it yourself

`layout` replaces the default arrangement. Its closure gets a blit `Ui` and the
app, whose pieces (`show_canvas`, `show_toolbar`, `show_palette`,
`show_inspector`, `show_preview`, `show_status`) each fill whatever space they
are given. The blit crates nodez-blit was built against are re-exported, as
`nodez_blit::blit`, `blit_gui` and `blit_gui_widget`:

```rust
use nodez_blit::blit_gui_widget::layout::{Align, flex};

EditorApp::new(library)
    .layout(|ui: nodez_blit::Ui<'_>, app| {
        let mut row = ui.layout(flex::row().align(Align::Stretch));
        app.show_palette(row.child().item(flex::item().width(240.0)));
        app.show_canvas(row.child().item(flex::item().grow()));
    })
    .run()
```

Or skip the app, and put the editor alone in a window, or anywhere in a blit
UI of your own:

```rust
let mut editor = nodez_blit::NodeEditor::new();
nodez_blit::run("my graph", move |ui| {
    editor.show(ui, &library, &mut graph);
})
```

### What is different

- Copy does nothing on X11, where blit has no clipboard. It works on Wayland
  and macOS.
- The window opens on X11, Wayland and macOS. There is no browser build.
- The side panels are a fixed width, and the palette has no hover tooltips.

### How it fits together

Without its `egui` feature, `nodez` is everything that is not drawing: the
graph and its traversal, layout and wire routing, groups, the undo history,
and the geometry an editor draws from (node sizes, socket positions, wire
shapes) in `nodez::ui`. Every front end draws from that, which is why a graph
looks the same in each, and why a graph saved by one opens in the others.
nodez-blit and nodez-vizia add only the drawing and the input handling. For a
front end on some other toolkit, start from the same place.

## Drawing it with vizia

[vizia](https://github.com/vizia/vizia) is a retained-mode UI toolkit for
Rust: views are built once, and signals change what they show. It draws with
Skia, styles its widgets with CSS, and puts them in the AccessKit tree for
screen readers. [`nodez-vizia`](nodez-vizia) is nodez drawn with vizia 0.5:
the canvas is one custom view, painted with Skia and fed vizia's mouse and
keys, and the app around it (toolbar, palette, inspector, preview, status bar
and dialogs) is made of vizia's own buttons, checkboxes, selects and labels.

![The quickstart's app in a vizia window](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/vizia.png)

```
cargo run -p nodez-vizia --example vizia_quickstart
cargo run -p nodez-vizia --example vizia_widgets
```

### Which to use

vizia is the one of the three whose app is made of real, accessible, styleable
widgets, with no hand-drawn controls, so it suits an app that wants those.
It is the heaviest of the three, on the same quickstart app, release builds
on Linux:

| | egui | blit | vizia |
|---|---|---|---|
| binary, stripped | 11.4 MB | 9.3 MB | 35.0 MB |
| resident memory, after some use | 154 MB | 29 MB | 182 MB |

Most of that binary is Skia, which also compiles from C++ on the first build:
a cold build needs clang and takes minutes. Like egui, vizia draws through
OpenGL, so the memory figure above, taken without a GPU, includes a software
renderer. [`docs/vizia-compared.md`](docs/vizia-compared.md) has the full
comparison with blit and egui.

nodez-vizia is a trial, and is not on crates.io.

### Using it

vizia is on crates.io, but nodez-vizia is not, so take it and `nodez` from
this repository, leaving out `nodez`'s default `egui` feature:

```toml
[dependencies]
nodez = { git = "https://github.com/ahenshaw/nodez", default-features = false, features = ["derive", "serde"] }
nodez-vizia = { git = "https://github.com/ahenshaw/nodez" }
```

The [quickstart](#quickstart) runs under vizia with the same three edits as
under blit: `EditorApp` and `Preview` come from `nodez_vizia`, `main` returns
vizia's `ApplicationError`, and `pos2` comes from `nodez::emath`.

```rust
use nodez::emath::pos2;
use nodez_vizia::{EditorApp, Preview};

fn main() -> Result<(), nodez_vizia::vizia::prelude::ApplicationError> {
    // ... the library and graph exactly as before ...
    EditorApp::new(library)
        .graph(graph)
        .title("nodez quickstart")
        .preview(move |graph, library| Preview::text(run(graph, library, &rules)))
        .run()
}
```

`EditorApp` has the same builder as the egui and blit apps, and the editor
takes the same mouse and keys (see [Controls](#controls)). Typing into a field
goes to a vizia text box laid over it, so selection, the clipboard and input
methods are vizia's own.

### Arranging it yourself

`layout` replaces the default arrangement. Its closure gets the vizia
`Context` and the app's `Pieces` (`canvas`, `toolbar`, `palette`,
`inspector`, `preview`, `status`), each a vizia view to size and place like
any other. vizia itself is re-exported as `nodez_vizia::vizia`:

```rust
use nodez_vizia::vizia::prelude::*;

EditorApp::new(library)
    .layout(|cx, pieces| {
        HStack::new(cx, |cx| {
            pieces.palette(cx).width(Pixels(240.0));
            pieces.canvas(cx);
        });
    })
    .run()
```

`toolbar` adds views to the end of the toolbar; a button there changes the
app by emitting a `Command`. Or skip the app, and put the editor alone in a
window, or anywhere in a vizia UI of your own:

```rust
use std::{cell::RefCell, rc::Rc};
use nodez_vizia::{GraphEditor, NodeCanvas, vizia::prelude::*};

let shared = Rc::new(RefCell::new(GraphEditor::new(library, graph)));
nodez_vizia::run("my graph", move |cx| {
    NodeCanvas::new(cx, shared.clone()).size(Stretch(1.0));
})
```

### What is different

- Copy does nothing on X11, where vizia, built for Wayland too, has no
  clipboard; the app says so. It works on Wayland, macOS and Windows.
- The window opens on Linux, macOS and Windows. There is no browser build.
- The nodes inside the canvas are drawn, not views, so a screen reader sees
  the panels around the canvas but not the graph in it, as in the other two.
- In a debug build, vizia prints its view tree when `i` is pressed.

## The demo

[`nodez-demo`](nodez-demo) is the app in the first screenshot: fourteen node
kinds that generate a container-stack config file.
[Its web build](https://ahenshaw.github.io/nodez/) is the same program.

```
cargo run                  # the editor
cargo run -- --print       # generate the sample config headlessly
cd nodez-demo && trunk serve   # the editor, in a browser
```

Any of the editor examples builds for the browser the same way, from one
shared page:

```
cd nodez && trunk serve examples/index.html --example gnuradio
```

`EditorApp::run` works in a browser unchanged: built for `wasm32` it starts
on the page's `<canvas id="nodez">`, or on one made to fill the page. With no
disk there, Save and Load use the browser's local storage, groups are kept
there too, and the preview's Write downloads the file.

[`nodes.rs`](nodez-demo/src/nodes.rs) is the whole domain — wire types, node
kinds, and what each one emits.

## Three more examples

Each is one file, and each generates code. Each also runs in a browser:
[blender_nodes](https://ahenshaw.github.io/nodez/blender_nodes/), [gnuradio](https://ahenshaw.github.io/nodez/gnuradio/),
[futuresdr](https://ahenshaw.github.io/nodez/futuresdr/).

```
cargo run -p nodez --features derive,app --example blender_nodes
cargo run -p nodez --features derive,app --example gnuradio
cargo run -p nodez --features derive,app --example futuresdr
```

[`blender_nodes`](nodez/examples/blender_nodes.rs) is a slice of Blender's
shader nodes — noise, ramps, a Principled BSDF — and writes the `bpy` script
that rebuilds the tree, the way Blender's Node-to-Python addons do. Node
positions go out with it, so the arrangement made here is the one Blender
opens with.

[![The Blender example: a procedural material, and the bpy script that rebuilds it](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/blender_nodes.png)](https://ahenshaw.github.io/nodez/blender_nodes/)

[`gnuradio`](nodez/examples/gnuradio.rs) is a slice of GNU Radio's blocks and
writes the top-block script GNU Radio Companion would. Its Variable block has
an ordinary number output and every block that needs a sample rate has an
ordinary number input, so wiring one to the other is all it takes for the
script to say `samp_rate` instead of `320000.0` — which is what a GRC variable
is, and the graph already knows it.

[![The GNU Radio example: a flowgraph, and the top-block script it generates](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/gnuradio.png)](https://ahenshaw.github.io/nodez/gnuradio/)

[`futuresdr`](nodez/examples/futuresdr.rs) is the companion to `gnuradio`:
the same kind of graph, emitting a Rust `main` against
[FutureSDR](https://www.futuresdr.org/) instead of a Python top block. Worth
having as a pair, because it shows what changes when the target changes and
what does not — the graph, the node kinds and the walk over them are the same
shape, and one function differs.

[![The FutureSDR example: a flowgraph, and the Rust program it generates](https://raw.githubusercontent.com/ahenshaw/nodez/main/docs/futuresdr.png)](https://ahenshaw.github.io/nodez/futuresdr/)

What that one function has to know more of: FutureSDR blocks are Rust values
with types, so each is a `let` with the sample type in the turbofish, and
wires are a `connect!` macro whose endpoints read *input port, block, output
port* — so a second input is `in0.combine_0`, not `combine_0.in0`. The sockets
in that example are named after FutureSDR's own ports, and the generator asks
the template how many stream inputs a block has rather than keeping a table of
which ones need naming.

All three add `--print` to generate without opening a window, and all three
differ from the quickstart in the same way: they walk the graph instead of
folding it. A shader tree and a flowgraph *are* the artifact, so what a
generator wants from them is every node and every link, not what they add up
to.

## Crates

| | |
|---|---|
| [`nodez/`](nodez) | the library: graph, traversal, editor widget, `app` window |
| [`nodez-derive/`](nodez-derive) | the derive macros |
| [`nodez-blit/`](nodez-blit) | the editor drawn with blit |
| [`nodez-vizia/`](nodez-vizia) | the editor drawn with vizia |
| [`nodez-demo/`](nodez-demo) | the config-generator app |

## License

MIT OR Apache-2.0
