# vizia compared with blit and egui

Notes from porting the nodez editor and its `EditorApp` to
[vizia](https://github.com/vizia/vizia) 0.5.0 (`nodez-vizia`). Written
2026-12-13, alongside [blit-vs-egui.md](blit-vs-egui.md), which covers the
other two.

## Model

- **vizia is retained-mode**, unlike both egui and blit. Views are built once
  and stay. What changes is driven by signals (`Signal::new`, `.set`, `.map`):
  a modifier given a signal updates when it does, and `Binding::new(cx,
  signal, ..)` rebuilds what is inside it.
- Events bubble up the tree to `View::event` and `Model::event`. A button's
  `on_press` emits an event rather than changing state itself, and its
  closure must be `Send + Sync`, so it cannot hold an `Rc`.
- For nodez this means two halves. The canvas (`NodeCanvas`) is a custom
  view that draws the editor's paint list on vizia's Skia canvas and feeds it
  mouse and keys, as in blit. The app around it is vizia views, rebuilt
  through signals that the app sets after each change. They are never set
  while the canvas has the app borrowed: the canvas emits an event, and the
  app's `Model` sets them when it handles it.

## Painting

- vizia draws with Skia (`vizia::vg` is `skia-safe`). Rounded rects, paths,
  vertex meshes and paragraph text are all there, and the canvas renders
  close to pixel-identical to blit's.
- Text needs a skia `FontCollection` of its own. nodez-vizia registers egui's
  bundled fonts in it, as nodez-blit does with parley.

## Widgets and accessibility

- vizia has the widget set blit lacks: buttons, checkboxes, selects, text
  boxes, scroll views, dividers, popups, menus and more. All are styled with
  CSS and are in the AccessKit tree. A `Label` that is `describing` a
  checkbox names it for a screen reader and toggles it when clicked.
- The app's panels are built from these widgets, recolored from the editor's
  style by setting vizia's theme variables. That takes about 400 lines,
  against about 250 for blit-kit's.
- Typing in the canvas goes to a real vizia `Textbox` laid over the field, so
  selection, the clipboard and IME come from vizia, and the field is
  accessible.
- The canvas itself is one view, so the nodes inside it are invisible to
  AccessKit, as they are in the other two.

## Things that took finding

- **The first text costs half a second.** The first time vizia lays out any
  text, its text system starts up, which takes about 500 ms in a debug build,
  spent in `process_visual_updates`. In the app, the labels pay this at
  start. A window holding only the canvas has no text until the first field
  is opened for typing, so that first click redraws late. Later ones take a
  few milliseconds.
- **A double-click arrives instead of a press.** vizia consumes the second
  `MouseDown` and sends `MouseDoubleClick` in its place, and a third press
  becomes `MouseTripleClick`. The canvas takes all three as a press and does
  its own double-click detection.
- **No clipboard on X11.** With vizia's `wayland` feature on, its X11
  clipboard is a no-op that reports success. nodez-vizia turns that feature
  on for native Wayland, so on X11 its Copy button says nothing was copied,
  as blit's does.
- **Debug builds have letter shortcuts.** In a debug build, vizia prints its
  view tree whenever `i` is pressed, even while typing in a text box.
- **Layout defaults differ from CSS.** A `VStack` inside an `HStack` sizes to
  its content, so a `ScrollView` in it got no height until the stack was
  given `height(Stretch(1.0))`. `Binding` takes no space of its own, which
  helps here: a binding inside a scroll view keeps the scroll position when
  it rebuilds.
- **Closing can be held.** A `Model` that sees `WindowEvent::WindowClose`
  and consumes it keeps the window open, so the app asks about unsaved
  changes first, as the egui app does.

## Size and memory

The quickstart app, the same graph in all three, release builds on Linux
x86-64, measured on Xvfb at 1480x920 the same way and on the same day:

| | egui (eframe, glow) | blit (CPU) | vizia (Skia, GL) |
|---|---|---|---|
| binary | 15.5 MB | 12.8 MB | 43.6 MB |
| binary, stripped | 11.4 MB | 9.3 MB | 35.0 MB |
| resident at start | 123 MB | 27 MB | 176 MB |
| resident after zooming, panning, menus | 154 MB (peak 176) | 29 MB | 182 MB |
| of which its own heap (`RssAnon`) | 41 MB, then 72 MB | 3 MB, then 5 MB | 71 MB, then 77 MB |

Most of vizia's binary is Skia. Like egui, vizia draws through OpenGL, which
on Xvfb is Mesa's software renderer, so the resident figures include LLVM
and its buffers. On a machine with a GPU driver they change. Skia also
compiles from C++ on the first build. A cold `cargo build` of nodez-vizia
needs clang, and takes minutes rather than seconds.

## Platforms and maturity

- vizia is about 5 years old and on crates.io. It runs on Windows, macOS
  and Linux (X11 and Wayland), and also as an audio-plugin UI through
  baseview, which is what it is best known for. There is no web target.
- 0.5.0 came out the day before this port. One mistake in its lockfile
  showed up here: bindgen resolved to a `syn` too old for its `prettyplease`,
  and needed a `cargo update -p bindgen`.

## Verdict

vizia is the only one of the three whose app around the editor is made of
real, accessible, styleable widgets with no hand-drawn controls. The editor
canvas is just as easy to host as in blit. The price is size and weight:
three times the binary, a C++ build, and a GL renderer's memory. vizia's
widgets and accessibility are a reason to choose it for an app that wants
them. For nodez's canvas alone it brings nothing over blit.
