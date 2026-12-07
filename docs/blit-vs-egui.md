# blit compared with egui

Notes from porting the nodez editor to [blit](https://github.com/nicoburniske/blit)
(`nodez-blit`), so weighted toward what mattered there. Written 2026-12-07,
against blit commit `ac403cf` and egui 0.36.

Both are immediate-mode: the UI is rebuilt from your own state every frame.
Beyond that they differ quite a bit.

## Layout

- **egui** lays out as it goes. Each widget takes space from a cursor in the
  `Ui`, so a widget knows its size only after it is added. That is why egui
  needs tricks like the sizing pass, and why nodez computes its node geometry
  itself.
- **blit** builds a tree of nodes every frame, then solves layout (flex, grid,
  wrap, absolute), then paints. Clay works the same way; blit's README calls
  this "immediate yet deferred". Centering things, or sizing a parent from its
  children, just works.
- **The catch:** when you build a widget, you only know where it was placed
  last frame (`ui.area()` returns an `Option`). That is why the blit editor
  records its drawing in its own coordinates and shifts it into place when
  painting.

## Painting

- **egui:** `ui.painter()` draws immediately in screen coordinates:
  `rect_filled`, `circle`, `text`, meshes.
- **blit:** `ui.paint(closure)` defers painting until after layout. The closure
  must be `'static`, so it owns everything it draws, and text has to be
  prepared during the build. That is why nodez-blit records a paint list and
  replays it.
- blit's drawing commands are richer: real vector paths (cubic curves, stroke
  joins and caps, fill rules), gradients, blur, shadows.
- Text goes through parley, so rich text and font fallback are proper. You
  have to load fonts yourself, though; blit has no built-in fonts, which is
  why nodez-blit bundles egui's.

## Input

- **egui** hands you a summary each frame: `Response` with `clicked()`,
  `dragged()`, `hovered()`, plus `ctx.input()` for raw state.
- **blit** gives you an `Interact` trait. You write a small state machine that
  tracks contacts, claims or captures them, and returns a `Copy` response. It
  is more explicit and handles multi-touch properly. Ready-made versions come
  in `blit-widget` (`press`, `drag`, `scroll`, `keyboard`, `focus`).
- blit builds once per input event rather than once per frame. For a node
  editor that is easier: each build handles exactly one event, so there is no
  "what happened this frame" guesswork.

## Widgets and state

- **egui** comes with everything: buttons, sliders, text edits, combo boxes,
  windows, menus, tooltips. State lives in egui's memory, keyed by `Id`.
- **blit** has the basics (layouts, scroll, split, resize, popover, text input)
  but no sliders, checkboxes or dropdowns yet. You mostly keep widget state
  yourself; blit keeps ids stable by tracking where in the code each widget
  was built.
- That is the main reason nodez-blit cannot edit values yet: those widgets
  would have to be written first.

## Platforms and maturity

- **egui:** about 5 years old, large ecosystem, runs on Windows, macOS, Linux,
  web and mobile through eframe.
- **blit:** about 5 months old, version 0.1, only the core crate on crates.io.
  The desktop runner is Linux and macOS only, and Wayland-only on Linux unless
  the X11 features of winit and softbuffer are turned on (nodez-blit does
  this). Rendering is either a well-optimized CPU rasterizer or wgpu. Its core
  is `no_std`, has no dependencies, and also runs in a terminal (`blit-tui`),
  which egui cannot.

## Verdict

blit's design is cleaner where egui is weakest (layout, vector graphics,
text), and the per-event model suits a custom canvas like a node editor. egui
is far more practical today, mainly because of its widget set, platform reach
and stability. The blit port makes sense as a second front end, but not yet as
the main one.
