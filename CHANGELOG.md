# Changelog

Notable changes to `nodez` and `nodez-derive`, which share a version.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html)
— pre-1.0, so a minor bump is where a breaking change goes.

## [Unreleased]

### Added

- Ungroup: `Graph::ungroup`, and `Alt+G` or "Ungroup" in the node menu in
  both editors, put a group's nodes back where they were, wired as before.
  The editors report it with the new `EditorAction::Ungrouped`, and both
  `EditorApp`s show it in the status bar. A `match` on `EditorAction` with
  no `_` arm needs the new variant.

### Changed

- The quickstart examples, and the README's copy of them, flatten the graph
  before evaluating it, so their preview keeps working while a group made in
  the editor is in it. It used to fail with "no rule registered for
  `group_1`".
- `nodez-blit` follows blit to 9bf8ea9. Closing the blit `EditorApp` window
  with unsaved changes now asks first, as the egui app does. In
  `nodez_blit::run`, a close request sets `quit` on the context before the
  build, which can clear it to keep the window open.
- The blit `EditorApp`'s toolbar, panels and dialog are built from
  [blit-kit](https://github.com/ahenshaw/blit-kit) widgets in place of its
  own. The toolbar's scroll mode is now a dropdown, as in the egui app,
  rather than a button that steps through the three modes.

## [0.9.0] — 2026-12-07

The editor can be drawn by something other than egui, and now is: by blit,
in the new `nodez-blit` crate.

Two changes can break a build. If you turned off default features, add
`egui` to keep the editor. If your code sets `box_select_stroke`, set
`box_select_outline` and `box_select_outline_width` instead.

### Added

- `nodez-blit`, a new crate: the node editor drawn with
  [blit](https://github.com/nicoburniske/blit), with the egui editor's mouse
  and keys: values edited in place, the add menu and link-drop search, the
  node menu, rename, cut, resize, socket tooltips, and undo, and
  `nodez_blit::EditorApp`, the egui app's window and builder: toolbar,
  palette, inspector, preview, save and load, groups and custom layouts.
  `nodez_blit::run` opens a window on X11, Wayland or macOS. It takes blit
  from git and is not published.
- An `egui` feature, on by default, for `NodeEditor` and everything else that
  needs egui. Without it `nodez` is the graph, its layout and the editor
  geometry, on egui's own `emath` and `ecolor` crates, re-exported as
  `nodez::emath` and `nodez::ecolor`.
- `nodez::ui::route_wires` and `nodez::ui::auto_layout`, the app's routing
  and layout with the editor's sizes, for either front end.
- `nodez::ui::wire_mesh`, the triangles of a tapered two-color wire, and
  `nodez::ui::node_geometry`, `wire_path`, `bezier_point` and
  `distance_to_bezier`, so another front end draws what the egui editor draws.

### Changed

- `nodez::ui::history` is public and names the field being typed into by a
  `u64`, so any front end can keep the editor's undo steps.
- `ScrollMode` no longer needs the `egui` feature.
- `EditorStyle::box_select_stroke` is now `box_select_outline` and
  `box_select_outline_width`, so the style needs no egui type.
- `EditorAction` no longer needs the `egui` feature. Its path is unchanged.

## [0.8.4] — 2026-10-22

The quickstart shows a struct that is its own node.

### Changed

- The quickstart, in the README and as an example, makes `Address` its own
  node and wire type with `output = Self`, in place of a `Url` newtype and an
  `evaluate` that built it.

## [0.8.3] — 2026-10-22

A struct of plain data can be its own node, with no `evaluate` to write.

### Added

- `#[node(output = Self)]` and `#[node(produces = Self)]` (or the struct's own
  name) make a struct its own node: the derive writes `Evaluate` for every
  fold, cloning the struct its inputs filled in. A tree of plain config
  structs needs nothing but the derives.

### Added

- `#[node(output = Self)]` and `#[node(produces = Self)]` (or the struct's own
  name) make a struct its own node: the derive writes `Evaluate` for every
  fold, cloning the struct its inputs filled in. A tree of plain config
  structs needs nothing but the derives.

## [0.8.2] — 2026-10-22

A map travels along a wire without a newtype.

### Added

- `HashMap<K, V>` and `BTreeMap<K, V>` are `SocketType`s for every pair of
  socket types, registered as `Map<…, …>` and `SortedMap<…, …>` in the value's
  color with a square socket, link-only. The two are distinct types, so a
  `HashMap` output does not connect to a `BTreeMap` input.

## [0.8.1] — 2026-10-22

A field that is any integer width or an `f32` travels along a wire without a
newtype, and an editable newtype can wrap one.

### Added

- Every numeric width is a `SocketType`: `i8`, `i16`, `i32`, `isize`, `u8`,
  `u16`, `u32`, `u64`, `usize` and `f32`, registered as `Int8` … `UIntSize`
  and `Float32`, in Int's and Float's colors, with an inline editor clamped to
  the type's range. Each is a distinct type, so an `f32` output does not
  connect to an `f64` input.
- `#[socket(widget = int)]` and `#[socket(widget = float)]` take a newtype
  over any integer width or `f32`, not just `i64` and `f64`. The newtype uses
  its field's editor, so a `u8` newtype is clamped to 0–255, and a field of
  the wrong kind is a compile error naming the types that fit.

## [0.8.0] — 2026-10-19

A list no longer needs a newtype to travel along a wire: `Vec<T>` is a socket
type whenever `T` is, and `#[input(one)]` takes one link carrying one.

A minor bump, because two things can break a build: `SocketType::NAME` is
gone in favour of `SocketType::name()`, and `NodeError::WrongType`'s
`expected` is a `String`. Neither touches code that only uses the derives,
and a graph saved by an older version still loads.

### Added

- `Vec<T>` is a `SocketType` for every socket type `T`, registered as
  `List<…>` in the element's color with a square socket, link-only. A node can
  output `Vec<String>`, and `#[input] x: Vec<Vec<String>>` is a fan-in of lists.
- `#[input(one)] x: Vec<T>` is one link carrying a list. Without `one`, the
  outer `Vec` on an input still means many links.

### Changed

- **Breaking:** `SocketType::NAME` is gone. The name comes from
  `data_type()`, and `SocketType::name()` reads it back; a list's name is
  built at runtime, which a `const` cannot be. Only a hand-written
  `SocketType` impl is affected — the derive writes nothing for it.
- **Breaking:** `NodeError::WrongType::expected` is a `String`, for the same
  reason.
- The demo and `typed_nodes` example drop their `EnvList` newtype for
  `Vec<String>`.

## [0.7.1] — 2026-10-16

A list field no longer has to be rewritten to fit the derive: an `#[input]`
of `Vec<T>` takes many links, as `Multi<T>` does. And the derive's errors say
what to write instead, rather than that a trait is not implemented.

### Added

- An `#[input]` of plain `Vec<T>` is a fan-in: many links, each carrying a
  `T`, read in link order. `Vec<T>` is never a socket type, so it cannot mean
  anything else, and it saves rewriting fields as `Multi<T>`. The README and
  examples now lead with it. `Multi<T>` still works, and is what to use when
  an error should name the upstream node.

### Changed

- A field whose type is not a `SocketType` now gets a compile error that says
  what to write instead, and a `Vec`, `Option` or `Multi` field without
  `#[input]` says it needs one.

## [0.7.0] — 2026-10-15

Undo covers everything now, not just moves: a value typed in, a wire, a
node, a group made. The app is yours to arrange — its toolbar, palette,
inspector, preview and canvas are pieces to place beside panels of your own,
and the toolbar and a node's right-click menu take entries of your own. And
what is saved is the whole graph, down to where the editor was looking.

A minor bump, because three things can break a build: `NodeData` requires
`Send + Sync + 'static`, `EditorAction` gained `NodeMenu`, and
`EditorApp::new` is for the default payload, with `with_library` for others.

### Added

- Undo and redo for every edit, not just moves: an inline value, a
  parameter, a wire, a node added, deleted, renamed, muted or resized.
  `Ctrl`+`Z` steps back, `Ctrl`+`Shift`+`Z` or `Ctrl`+`Y` forward. A drag is
  one step, and so is a run of typing into one field. Both keys now work
  while a value widget has focus, as one keeps after a click; a text field
  being typed into keeps them for its own text. `NodeEditor` gains `undo`,
  `redo`, `checkpoint` (call it before changing the graph from outside the
  editor, so that change is undoable too) and `clear_history`;
  `EditorState` gains `can_undo` and `can_redo`. `EditorApp` has Undo and
  Redo buttons, checkpoints its own edits, and clears history on Load and on
  entering or leaving a group.
- `EditorApp` asks before New, Load or closing the window would lose
  unsaved changes, offering to save first.
- `EditorApp` can be made your own. `.toolbar` adds to the toolbar,
  `.node_menu` adds entries to a node's right-click menu, and `.layout`
  arranges the window from the app's pieces — `show_canvas`, `show_toolbar`,
  `show_palette`, `show_inspector`, `show_preview`, `show_status` — and
  panels of your own. `app.edit` changes the graph from any of them,
  undoably. A new `custom_app` example does all of it. Underneath,
  `NodeEditor::node_menu` takes entries for the menu and reports a pick as
  `EditorAction::NodeMenu`.
- `Graph::to_json` and `Graph::from_json`: the whole graph, positions and
  all, written with what it needs to be read back by a library whose
  templates are in another order, and matched up against it on the way in.
- A graph remembers a `View` — pan and zoom — set with `Graph::set_view`.
  `EditorApp` saves it, and opens a graph the way it was left. Files without
  one read as before.
- `nodez::egui`, and `nodez::eframe` with the `app` feature: the versions
  nodez was built against, so an app need not depend on either itself and
  cannot end up with a second, mismatched copy when egui releases.

### Changed

- `NodeData` requires `Send + Sync + 'static`, since the editor keeps copies
  of the graph for undo. A payload holding an `Rc` or a borrow no longer
  qualifies.
- `EditorState::can_undo_move` is deprecated in favour of `can_undo`.
- The `typed_nodes` example needs the `app` feature, since it opens a window.
- `EditorAction` has a new variant, `NodeMenu`.
- `EditorApp::new` makes an editor for the default payload, so that the
  closures given to `layout`, `toolbar` and `node_menu` can be inferred. An
  editor for a payload of your own is `EditorApp::<MyNode>::with_library`.
- `EditorApp` shows the zoom in the status bar rather than the toolbar, so
  the toolbar can take buttons of your own at its end.

### Fixed

- Saving while a group was open wrote the group's insides over the graph
  file. Save now steps back out to the whole graph first, keeping the edits
  made to the group, and so do Load and New, which would otherwise have made
  the loaded or new graph into the group.
- Clicking a step of the group breadcrumb in the toolbar did nothing.
- Edits made inside a group were registered in the library but never
  written to the groups directory, so they were gone the next time the app
  started. Leaving a group writes it back, as making one already did.
- Leaving a group comes back to the view it was opened from, rather than
  framing the whole graph afresh.
- Making a group, and flattening one, could reorder the wires into a
  multi-input that crossed the group's edge — so a Join on the far side read
  its parts in a different order, and generated something different, just
  for the grouping. Each wire now goes back into the place the one it
  replaces held.
- The demo generates through groups: it flattens before evaluating, and the
  inspector counts a group holding the Stack Output as part of what feeds
  it.

## [0.6.1] — 2026-10-15

The editor runs in a browser now, and the demo and examples are online beside
it. The crate docs lead with the derive, which is the usual way in.

### Added

- `EditorApp` runs in a browser. `run` is the same call; built for `wasm32`
  it starts on the page's `<canvas id="nodez">`, or one made to fill the page.
  Save and Load keep files in local storage, groups are kept there too, and
  the preview's Write downloads what it wrote. Keys start with the page's
  directory, so apps served side by side on one host keep their files apart.
- `NodeLibrary::read_groups` reads groups from text you already have, in
  whatever order they need, for when they do not come from a directory.
- The demo is [built for the web](https://ahenshaw.github.io/nodez/) on every
  push to `main`, and so are the `quickstart`, `blender_nodes`, `gnuradio`
  and `futuresdr` examples, each in a directory of its own beneath it.

### Changed

- The crate docs open with nodes described as Rust types through the derive,
  then showing the editor, then the hand-built library the derive expands to.

## [0.6.0] — 2026-09-22

A graph can be built out of graphs now. A selection becomes a node, that node
is a template like any other, and it lives in the library rather than in the
document — so one group serves every graph that loads it, the way GNU Radio
installs a hier block into its block tree. Nothing downstream had to learn
about any of it: `flatten` puts the insides back, and evaluation, traversal
and every generator carry on seeing one flat graph.

A third generator came with it, and is really there for the comparison. The
`futuresdr` example emits a Rust program where `gnuradio` emits a Python one,
over the same kind of graph and the same kind of walk across it, so what
belongs to the target and what belongs to the editor can be told apart.

And a wire says which way it flows, by giving up width on the way to the input
it feeds.

### Added

- Wires narrow towards the input they feed, so which way one flows can be seen
  without following it. `EditorStyle::wire_taper` says how far a wire's width
  swings either side of `wire_width` on the way — either side, because a wire
  is two pixels across and taking a fraction off two pixels is a difference
  nobody can see. An amount rather than a switch, the way `wire_width` is,
  defaulting to 0.6.
- A `futuresdr` example: the same kind of flowgraph as `gnuradio`, emitting a
  Rust `main` against FutureSDR 0.8 instead of a Python top block. The pair is
  the point — the graph, the node kinds and the walk over them are the same
  shape, and one function differs. What that function has to know more of is
  that blocks are typed Rust values and that `connect!` reads its endpoints as
  input port, block, output port, so a second input is `in0.combine_0`.
- Reusable node groups: a graph registered in a `NodeLibrary` as a template,
  the way GNU Radio installs a hier block into its block tree. A group node is
  an ordinary node whose template happens to be a group, so reuse, the add
  menu, categories, colors and sizing all come free. See `nodez::group`, and
  the `Audio Chain` block in the `gnuradio` example.
  - Its interface is read off the inside rather than declared: the Group Input
    and Group Output pads in it, ordered down the canvas, each contributing
    the socket it is named after and taking the type of whatever it is wired
    to.
  - `Graph::flatten` puts every group node's interior back, so evaluation,
    traversal and generators carry on seeing a flat graph and need to know
    nothing about groups. A group that would contain itself is refused when it
    is registered.
  - In the editor: `Ctrl+G` groups the selection, double-clicking a group node
    below its header opens it, `Escape` comes back out, and a breadcrumb says
    where you are. Leaving re-reads the interface off the pads, so every
    instance picks up a socket added inside.
  - `EditorAction` gains `GroupSelection`, `EnterGroup` and `LeaveGroup`. The
    widget has no library to register a group in or look one up, so it asks.
  - Groups are read and written as files: `NodeLibrary::write_group`,
    `read_group` and `load_groups`, and `EditorApp::groups_dir`, which reads a
    directory of them at startup and writes what `Ctrl+G` makes back into it.
    A group file is an ordinary graph document wrapped in what a graph cannot
    say about itself — id, label, category — and the sockets stay out of it,
    because they are read off the pads. The id is not the file's name, so
    renaming a file cannot unmake the documents that used it. Reading a
    directory takes repeated passes, since a group built from another has to
    be read second and nothing in a file says which.
- `Graph::template_names`, the names a graph recorded for the templates it
  was saved against.
- `Graph::convert`, which moves a graph from one node payload to another by
  copying what its templates name. It is what lets an editor on any payload
  open a group, whose interior is always the dynamic one.
- `Graph::absorb`, which copies another graph's nodes and wires into this one
  and says where each of them landed.
- `Graph::name_templates`, which records what every template in a graph is
  called before it is written out, and `Graph::validate` reads the names back
  and resolves them against whatever library is loading the file. A
  `TemplateId` is a position in a library and a position means nothing to a
  library whose templates are registered in another order — a file saved
  today is silently misread, or a node quietly dropped, by a library that has
  gained anything ahead of it. `EditorApp`'s save does this for you.

### Changed

- The `serde` feature now brings `serde_json` with it, because reading and
  writing a node group is reading and writing a JSON file and `nodez::group`
  is gated on `serde` rather than on `app`.
- A wire is drawn as a mesh rather than a stroke, because a stroke in egui has
  one width for its whole length and a tapered wire does not. The
  anti-aliasing along a wire's edge is this crate's now rather than egui's, so
  a wire is a pixel or two different even where its width has not changed.
- Whether a wire is routed at all is settled at the clearance it was asked to
  keep, rather than at the tightest one on offer. A reduced clearance is how a
  path is *found* when there is no other; it was also, by accident, a reason
  to prefer a path to the curve — a finer grid would turn up a route a hair
  cheaper and the wire would come out as a run of right angles on a difference
  nobody could see. Which of the routes gets drawn is still the cheapest.

## [0.5.0] — 2026-09-20

Everything in this release came of looking at the same picture and asking why
it read badly. The router learned that a wire costs something where it goes,
not just how far: crossing another wire, and running hard against a node it is
only passing. The layout stopped taking dependency depth for an answer and
started solving for the shortest wires. And an input that has to be wired and
is not now says so, which is a thing the schema always knew and never showed.

On the demo's graph the wires cross sixteen times where they crossed
eighty-six.

### Added

- `SocketSpec::optional`, set by `#[derive(NodeType)]` for an `Option<T>`
  input. `Option<T>` used to reach only the reader, so the schema could not
  tell a required link-only input from one that may be left alone — which is
  the whole of what follows.
- The editor marks an input that has to be wired and is not: the node's
  outline, a halo behind the socket, and the row's label, in
  `EditorStyle::missing_input`. `show_missing_inputs` turns it off. Which
  inputs those are is derived from the schema, not declared: an inline editor
  is a value to fall back on, a fan-in may be empty, `Option<T>` says so
  outright, and a muted node is switched off rather than unfinished.
- `Graph::missing_inputs` and `Graph::is_input_missing`, the same fact without
  the editor, so a generator can refuse a graph for the reason already on
  screen.
- `RouteOptions::hug`: what running hard against a node costs, per pixel of
  wire. Nothing is charged at a full clearance or beyond it — what is priced
  is the room a wire gives up, which is the room the reader loses.
- `RouteOptions::cross`: what going over another wire costs the router, in the
  same pixels `bend` charges for a corner. Wire routes are now chosen by
  counting crossings as well as ground and corners, and the plain curve a wire
  would otherwise keep is priced the same way — so a long diagonal that cuts
  across five other wires gives way to a route that drops to its socket's
  height first and crosses two. Building `RouteOptions` with
  `..Default::default()` picks the new field up.
- Two examples that generate Python: `blender_nodes` writes the `bpy` script
  for a shader tree, and `gnuradio` writes the top-block script for a
  flowgraph. Both walk the graph rather than folding it, which is what a
  generator wants from a graph that describes something rather than computes
  something, and both take `--print` to run without a display.

### Changed

- `route_links` routes every wire twice: once against the wires placed before
  it, and once more against the finished picture. The first pass cannot judge
  a detour, because the wires it is dodging into have not been placed yet.
- **Breaking in effect, not in signature:** `layered` places nodes differently.
  A node's column is no longer its dependency depth: what comes out is the
  assignment that makes the wires shortest in total, found by network simplex
  (Gansner, Koutsofios, North and Vo, 1993 — the layer assignment `dot` uses),
  and heights are settled towards each node's neighbours rather than by
  centring each column. Code calling it is unaffected; the positions that come
  out are not. On the demo's graph the wires cross 16 times where they used to
  cross 86; over a hundred generated graphs the wires span 2125 columns where
  dependency depth alone spans 2199, and cross 1168 times rather than 1238.
- `route_links` ranks the lines it searches: a line a node's clearance asks
  for now outranks one that is merely a convenient place to set off from, so
  when two fall within a pixel of each other the one there is a reason for
  survives. Dropping the other way round could leave a wire no way past a node
  at all, and it drew straight through it instead.
- `route_links` searches every clearance and takes the cheapest route rather
  than the first that works. Room to spare is worth something but not
  everything, and insisting on it could send a wire the width of the canvas
  round what it could have squeezed past.
- `route_links` no longer folds two grid lines a pixel apart into one. A pixel
  is wider than it sounds: where two nodes' edges are a pixel apart, one of
  the two lanes below them clears both and the other clears neither.

### Internal

- The demo's stack graph is a routing fixture, in two arrangements: the one
  `layered` builds it with, and one arranged by hand in a running editor and
  pinned. The same graph placed two ways is two different problems for a
  router, and the second is the one that turned the crossing penalty up.

## [0.4.1] — 2026-09-20

Nothing in the crates changed. All three are things 0.4.0 went out without,
and none of them could be added to a release already published.

### Added

- `rust-version` on every crate, so an old toolchain says what it wants
  instead of failing on syntax it has never heard of.
- docs.rs now builds with all features, so `derive` and `app` appear in the
  published documentation rather than being left out of it.
- This changelog, and tags on the releases that never got one.

## [0.4.0] — 2026-09-20

Wire routing rewritten. The old router worked from the column layout — nodes
bucketed by dependency depth, wires pinned into the gaps between columns — and
every bug in it came of the same thing: depth is not position, and the two part
company the moment a node moves.

### Changed

- **Breaking:** `RouteOptions::min_lane` is gone and `RouteOptions::bend` takes
  its place. The old field said how narrow a gap was still worth threading; the
  new one says what a corner costs against a pixel of wire. Code that builds a
  `RouteOptions` with `..Default::default()` is unaffected.
- `route_links` finds a route by searching rather than by rule: A* over the grid
  of lines drawn a clearance out from every node's sides, costing length plus a
  penalty per corner, with a step only offered when it misses every node. A wire
  through a node is no longer something the router can express.
- It no longer expects a graph arranged in columns. A hand-moved layout routes
  as well as a freshly laid-out one.
- A wire changes height out in the open where it can, rather than hard against
  the side of a node it has nothing to do with.

### Fixed

- A short wire between two distant heights no longer doubles back on itself. Its
  control points reached further than the span had room for, and past that the
  curve bulges back the way it came.
- A wire meets its socket along its own height, from outside the node. It could
  previously drop onto a socket down the face of the node, crossing whatever
  other sockets it passed.
- A wire climbs no further than what is actually in its way. It could previously
  go over the top of the whole graph, or dive under it, to reach a socket a few
  pixels from where it started.

### Added

- Generated-graph sweeps holding the router to what it promises: no wire under a
  node, none doubling back, none longer than the obvious way round, each meeting
  its sockets level, the same graph routing the same way twice, and the graph
  itself untouched by any of it.

## [0.3.0] — 2026-09-18

### Added

- Wire routing: a wire that would otherwise cut through the nodes between its
  ends is steered around them, with rounded corners and its own line down a
  channel. `Connection::waypoints` carries the bends, `Graph::clear_routing`
  takes them away again, and `route_links` puts them there.
- `Graph::connection_mut`, for editing how a wire is drawn.
- `socket_anchor`, so the router can aim at where a wire really attaches rather
  than at the middle of a node's edge.
- Routing is a toggle in the demo's toolbar, not a one-way trip.

### Fixed

- The repository link pointed at a repository that does not exist, so the link
  on the 0.2.0 crates.io page was a 404.

## [0.2.0] — 2026-09-18

### Added

- `align` and `distribute` for lining up and spreading a selection, and undo for
  moving nodes.
- A multi-input's free socket appears only when a wire is near it.

### Changed

- The window chrome no longer follows the system light/dark theme.

## [0.1.0] — 2026-09-17

First release: a Blender-style node editor widget for egui, with a typed,
traversable graph model, `#[derive(NodeType)]` for describing nodes as Rust
types, and a ready-made editor window behind the `app` feature.

[Unreleased]: https://github.com/ahenshaw/nodez/compare/v0.9.0...HEAD
[0.9.0]: https://github.com/ahenshaw/nodez/compare/v0.8.4...v0.9.0
[0.8.4]: https://github.com/ahenshaw/nodez/compare/v0.8.3...v0.8.4
[0.8.3]: https://github.com/ahenshaw/nodez/compare/v0.8.2...v0.8.3
[0.8.2]: https://github.com/ahenshaw/nodez/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/ahenshaw/nodez/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/ahenshaw/nodez/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/ahenshaw/nodez/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/ahenshaw/nodez/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/ahenshaw/nodez/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/ahenshaw/nodez/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/ahenshaw/nodez/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/ahenshaw/nodez/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/ahenshaw/nodez/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/ahenshaw/nodez/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/ahenshaw/nodez/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/ahenshaw/nodez/releases/tag/v0.1.0
