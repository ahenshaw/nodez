//! The vizia view that shows a [`NodeEditor`] and takes its input.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use nodez::emath::{Pos2, Vec2, pos2, vec2};
use nodez::{Graph, NodeData, NodeLibrary};
use vizia::prelude::*;

use crate::editor::input::{self, TOOLTIP_DELAY};
use crate::editor::{Event as Input, TextBox};
use crate::{EditorResponse, NodeEditor};

/// What a [`NodeCanvas`] shows and edits, lent to it for each event and
/// each frame.
pub struct Parts<'a, N: NodeData> {
    pub editor: &'a mut NodeEditor,
    pub library: &'a NodeLibrary,
    pub graph: &'a mut Graph<N>,
}

impl<N: NodeData> std::fmt::Debug for Parts<'_, N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parts")
            .field("nodes", &self.graph.node_count())
            .finish_non_exhaustive()
    }
}

/// Whatever holds the editor, the library and the graph a [`NodeCanvas`]
/// shows: [`GraphEditor`] if nothing else does.
pub trait EditorHost: 'static {
    type Node: NodeData;

    /// The editor, and what it edits.
    fn parts(&mut self) -> Parts<'_, Self::Node>;

    /// What the editor did with an input. Called for every input, whether
    /// it did anything or not.
    #[allow(unused_variables)]
    fn respond(&mut self, cx: &mut EventContext, response: EditorResponse) {}
}

/// A [`NodeEditor`] with the library and graph it edits: the simplest
/// thing to give a [`NodeCanvas`].
///
/// ```no_run
/// use std::{cell::RefCell, rc::Rc};
/// use nodez::{Graph, NodeLibrary};
/// use nodez_vizia::{GraphEditor, NodeCanvas, vizia::prelude::*};
///
/// let shared = Rc::new(RefCell::new(GraphEditor::new(NodeLibrary::new(), Graph::new())));
/// nodez_vizia::run("my graph", move |cx| {
///     NodeCanvas::new(cx, shared.clone()).size(Stretch(1.0));
/// })
/// .unwrap();
/// ```
#[derive(Debug)]
pub struct GraphEditor<N: NodeData = nodez::DynNode> {
    pub editor: NodeEditor,
    pub library: NodeLibrary,
    pub graph: Graph<N>,
}

impl<N: NodeData> GraphEditor<N> {
    pub fn new(library: NodeLibrary, graph: Graph<N>) -> Self {
        Self {
            editor: NodeEditor::new(),
            library,
            graph,
        }
    }
}

impl<N: NodeData> EditorHost for GraphEditor<N> {
    type Node = N;

    fn parts(&mut self) -> Parts<'_, N> {
        Parts {
            editor: &mut self.editor,
            library: &self.library,
            graph: &mut self.graph,
        }
    }
}

/// Sent to a [`NodeCanvas`] to have it draw again, after its graph or
/// editor was changed from outside it.
#[derive(Clone, Copy, Debug)]
pub struct Refresh;

/// The text boxes over the canvas, and what they show: one for a line, one
/// for many. They are made with the canvas and kept, hidden when nothing is
/// being typed into.
#[derive(Clone, Copy)]
struct Boxes {
    line: Entity,
    lines: Entity,
    text: Signal<String>,
    font_size: Signal<f32>,
    padding: Signal<Units>,
    /// Above the first of many lines.
    padding_top: Signal<Units>,
    left: Signal<Units>,
    top: Signal<Units>,
    width: Signal<Units>,
    height: Signal<Units>,
    /// Which is shown: none, the line or the lines.
    shown: Signal<Option<bool>>,
}

/// The view a [`NodeEditor`] is shown in: draws it on vizia's canvas, takes
/// the mouse and keys, and puts a vizia [`Textbox`] over whatever is being
/// typed into.
///
/// It takes keys while it has focus, which a click in it gives it.
pub struct NodeCanvas<H: EditorHost> {
    host: Rc<RefCell<H>>,
    started: Instant,
    boxes: Option<Boxes>,
    /// The edit the text box is open for.
    session: Option<u64>,
    tooltip: Timer,
    /// The pointer is pressed in the canvas and it holds the mouse.
    captured: bool,
}

impl<H: EditorHost> NodeCanvas<H> {
    pub fn new(cx: &mut Context, host: Rc<RefCell<H>>) -> Handle<'_, Self> {
        let style = host.borrow_mut().parts().editor.style.clone();
        style_text_box(cx, &style);
        // Comes back once the pointer has rested long enough for a tooltip.
        let tooltip = cx.add_timer(TOOLTIP_DELAY, Some(TOOLTIP_DELAY), |cx, action| {
            if let TimerAction::Stop = action {
                cx.needs_redraw();
            }
        });
        let made = Rc::new(std::cell::Cell::new(None));
        let made_in = made.clone();
        let handle = Self {
            host,
            started: Instant::now(),
            boxes: None,
            session: None,
            tooltip,
            captured: false,
        }
        .build(cx, move |cx| made_in.set(Some(text_boxes(cx))))
        .navigable(true)
        .focusable(true)
        .overflow(Overflow::Hidden)
        // The keys are the canvas's from the start, as they are in the
        // other editors.
        .on_build(|cx| cx.focus());
        handle.modify(|canvas| canvas.boxes = made.get())
    }
}

/// Have vizia set the text box in the canvas's font and colors, so a value
/// looks the same typed as shown.
fn style_text_box(cx: &mut Context, style: &nodez::EditorStyle) {
    thread_local! {
        static FONTS_LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if !FONTS_LOADED.replace(true) {
        cx.load_font_mem(epaint_default_fonts::UBUNTU_LIGHT);
        cx.load_font_mem(epaint_default_fonts::HACK_REGULAR);
    }
    let hex = |c: nodez::ecolor::Color32| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    };
    let text = hex(style.body_text);
    let css = format!(
        "node-canvas > textbox.nodez-text {{
            background-color: transparent;
            border-width: 0px;
            outline-width: 0px;
            corner-radius: 0px;
            color: {text};
            selection-color: #4772b3a0;
            font-family: \"Ubuntu\";
            font-weight: 300;
            transition: none;
        }}
        node-canvas > textbox.nodez-text:focus-visible {{ outline-width: 0px; }}
        node-canvas > textbox.nodez-text:focus.caret {{ caret-color: {text}; }}"
    );
    let _ = cx.add_stylesheet(vizia::prelude::CSS::String(css));
}

/// The text boxes over a field: vizia's own, so typing, selection, the
/// clipboard and IME are vizia's, and they are in the accessibility tree.
fn text_boxes(cx: &mut Context) -> Boxes {
    let text = Signal::new(String::new());
    let font_size = Signal::new(13.0);
    let padding = Signal::new(Pixels(0.0));
    let padding_top = Signal::new(Pixels(0.0));
    let left = Signal::new(Pixels(0.0));
    let top = Signal::new(Pixels(0.0));
    let width = Signal::new(Pixels(0.0));
    let height = Signal::new(Pixels(0.0));
    let shown: Signal<Option<bool>> = Signal::new(None);
    let make = |cx: &mut Context, multiline: bool| {
        let handle = if multiline {
            Textbox::new_multiline(cx, text, true)
                .alignment(Alignment::TopLeft)
                .padding_top(padding_top)
        } else {
            Textbox::new(cx, text).padding_top(Pixels(0.0))
        };
        handle
            .class("nodez-text")
            .on_edit(|cx, text| cx.emit(TextBox::Typed(text)))
            .on_submit(|cx, _: String, enter| {
                if enter {
                    cx.emit(TextBox::Submitted);
                }
            })
            .on_cancel(|cx| cx.emit(TextBox::Cancelled))
            .on_blur(|cx| cx.emit(TextBox::Blurred))
            .display(shown.map(move |s| {
                if *s == Some(multiline) {
                    Display::Flex
                } else {
                    Display::None
                }
            }))
            .position_type(PositionType::Absolute)
            .left(left)
            .top(top)
            .width(width)
            .height(height)
            .min_width(Pixels(0.0))
            .min_height(Pixels(0.0))
            .font_size(font_size)
            .padding_left(padding)
            .padding_right(padding)
            .padding_bottom(Pixels(0.0))
            .entity()
    };
    let line = make(cx, false);
    let lines = make(cx, true);
    Boxes {
        line,
        lines,
        text,
        font_size,
        padding,
        padding_top,
        left,
        top,
        width,
        height,
        shown,
    }
}

impl<H: EditorHost> std::fmt::Debug for NodeCanvas<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeCanvas").finish_non_exhaustive()
    }
}

impl<H: EditorHost> NodeCanvas<H> {
    /// The canvas's size in points, and where a physical point falls in it.
    fn frame(&self, cx: &EventContext) -> (Vec2, impl Fn(f32, f32) -> Pos2 + use<H>) {
        let bounds = cx.bounds();
        let scale = cx.scale_factor();
        let size = vec2(bounds.w, bounds.h) / scale;
        (size, move |x, y| {
            pos2((x - bounds.x) / scale, (y - bounds.y) / scale)
        })
    }

    /// Run the editor on one input, and see the result through: the host
    /// told, the frame redrawn, the text box moved.
    fn take(&mut self, cx: &mut EventContext, input: Input, hovered: bool) {
        let (size, _) = self.frame(cx);
        let now = self.started.elapsed();
        let response = {
            let mut host = self.host.borrow_mut();
            let parts = host.parts();
            parts.editor.resize(size, parts.library, parts.graph);
            let response = parts
                .editor
                .input(input, hovered, now, parts.library, parts.graph);
            // Lay the frame out now, so what can be clicked and where the
            // text box goes are up to date before the next input.
            let _ = parts.editor.paint(size, parts.library, parts.graph, now);
            response
        };
        self.after(cx, response);
    }

    fn after(&mut self, cx: &mut EventContext, response: EditorResponse) {
        self.host.borrow_mut().respond(cx, response);
        self.place_text_box(cx);
        cx.needs_redraw();
    }

    /// Put the text box where the field being typed into is drawn, open
    /// for a new edit, or put it away when the edit is over.
    fn place_text_box(&mut self, cx: &mut EventContext) {
        let Some(boxes) = self.boxes else {
            return;
        };
        let typing = self.host.borrow_mut().parts().editor.typing();
        if let Some(t) = &typing {
            boxes.left.set_if_changed(Pixels(t.rect.min.x));
            boxes.top.set_if_changed(Pixels(t.rect.min.y));
            boxes.width.set_if_changed(Pixels(t.rect.width()));
            boxes.height.set_if_changed(Pixels(t.rect.height()));
            boxes.font_size.set_if_changed(t.font_size);
            boxes.padding.set_if_changed(Pixels(t.padding));
            boxes.padding_top.set_if_changed(Pixels(t.padding_top));
        }
        let session = typing.as_ref().map(|t| t.session);
        if session == self.session {
            return;
        }
        // The edit before, if any, is over.
        if let Some(open) = boxes.shown.get_untracked() {
            let entity = if open { boxes.lines } else { boxes.line };
            cx.emit_to(entity, TextEvent::EndEdit);
        }
        self.session = session;
        match typing {
            Some(t) => {
                let entity = if t.multiline { boxes.lines } else { boxes.line };
                boxes.text.set(t.text);
                boxes.shown.set(Some(t.multiline));
                // Starting an edit takes the text afresh from `text`; then
                // either all of it is chosen, to type over, or the caret
                // goes to the end.
                cx.emit_to(entity, TextEvent::StartEdit);
                if t.select_all {
                    cx.emit_to(entity, TextEvent::SelectAll);
                } else {
                    // vizia keeps its cursor movements to itself; End is
                    // the way in.
                    cx.emit_to(
                        entity,
                        WindowEvent::KeyDown(Code::End, Some(Key::Named(NamedKey::End))),
                    );
                }
            }
            None => {
                boxes.shown.set(None);
                // The keys come back to the canvas.
                cx.focus();
            }
        }
    }
}

impl<H: EditorHost> View for NodeCanvas<H> {
    fn element(&self) -> Option<&'static str> {
        Some("node-canvas")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|text: &TextBox, meta| {
            meta.consume();
            let response = {
                let mut host = self.host.borrow_mut();
                let parts = host.parts();
                parts.editor.text(text.clone(), parts.library, parts.graph)
            };
            let (size, _) = self.frame(cx);
            {
                let mut host = self.host.borrow_mut();
                let parts = host.parts();
                let now = self.started.elapsed();
                let _ = parts.editor.paint(size, parts.library, parts.graph, now);
            }
            self.after(cx, response);
        });
        event.map(|_: &Refresh, _| {
            self.place_text_box(cx);
            cx.needs_redraw();
        });
        event.map(|window_event: &WindowEvent, meta| {
            let (_, at) = self.frame(cx);
            let modifiers = input::Modifiers::from_vizia(cx.modifiers());
            let pointer = at(cx.mouse().cursor_x, cx.mouse().cursor_y);
            // Over the canvas itself, not the text box on it.
            let hovered = cx.hovered() == cx.current();
            match window_event {
                // vizia sends a second press in quick succession as a
                // double-click, and a third as a triple, in place of the
                // press; the editor tells double-clicks for itself.
                WindowEvent::MouseDown(button)
                | WindowEvent::MouseDoubleClick(button)
                | WindowEvent::MouseTripleClick(button) => {
                    // A press in the text box is the text box's. One outside
                    // it comes twice while it is open: once through it, once
                    // passed on to the canvas. The second is the one to take.
                    if meta.target != cx.current() {
                        return;
                    }
                    cx.focus();
                    cx.capture();
                    self.captured = true;
                    let input = Input::Down {
                        at: pointer,
                        button: input::MouseButton::from_vizia(*button),
                        modifiers,
                    };
                    self.take(cx, input, true);
                }
                WindowEvent::MouseUp(button) => {
                    if self.captured {
                        cx.release();
                        self.captured = false;
                    }
                    let input = Input::Up {
                        at: pointer,
                        button: input::MouseButton::from_vizia(*button),
                    };
                    self.take(cx, input, hovered);
                }
                WindowEvent::MouseMove(x, y) => {
                    cx.start_timer(self.tooltip);
                    let input = Input::Move {
                        at: at(*x, *y),
                        modifiers,
                    };
                    self.take(cx, input, hovered);
                }
                WindowEvent::MouseLeave if meta.target == cx.current() => {
                    self.take(cx, Input::Leave, false);
                }
                WindowEvent::MouseScroll(x, y) => {
                    let (delta, continuous) = input::scroll_delta(*x, *y, cx.scale_factor());
                    let input = Input::Scroll {
                        at: pointer,
                        delta,
                        modifiers,
                        continuous,
                    };
                    self.take(cx, input, hovered || meta.target != cx.current());
                    meta.consume();
                }
                WindowEvent::KeyDown(code, key) => {
                    let key = input::Key::from_vizia(*code, key.as_ref());
                    if key == input::Key::Other {
                        return;
                    }
                    self.take(cx, Input::Key { key, modifiers }, hovered);
                }
                WindowEvent::MouseCaptureOutEvent if self.captured => {
                    self.captured = false;
                    self.take(cx, Input::Cancel, false);
                }
                WindowEvent::GeometryChanged(_) if meta.target == cx.current() => {
                    // A view framed before it had a size is framed now.
                    let (size, _) = self.frame(cx);
                    {
                        let mut host = self.host.borrow_mut();
                        let parts = host.parts();
                        parts.editor.resize(size, parts.library, parts.graph);
                    }
                    self.after(cx, EditorResponse::default());
                }
                _ => {}
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let bounds = cx.bounds();
        let scale = cx.scale_factor();
        let size = vec2(bounds.w, bounds.h) / scale;
        let list = {
            let mut host = self.host.borrow_mut();
            let parts = host.parts();
            parts
                .editor
                .paint(size, parts.library, parts.graph, self.started.elapsed())
        };
        canvas.save();
        canvas.clip_rect(vizia::vg::Rect::from(bounds), None, true);
        list.replay(canvas, vec2(bounds.x, bounds.y), scale);
        canvas.restore();
    }
}
