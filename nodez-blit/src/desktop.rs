//! A native window to show the editor in.

use std::cell::RefCell;
use std::sync::Arc;

use blit_desktop::winit::dpi::LogicalSize;
use blit_desktop::{Application, Config, EventLoopProxy, TaskScope, WindowAttributes, cpu};
use blit_gui::text::FontId;
use blit_text_parley::parley::FontFamilyName;
use blit_text_parley::parley::fontique::Blob;

pub use blit_desktop::RunError;

/// The context [`run`] builds its UI with.
pub type Context = blit_desktop::DesktopContext<cpu::Backend>;

/// A node of the UI [`run`] builds.
pub type Ui<'a> = blit::Ui<'a, Context>;

type Build = Box<dyn FnMut(Ui<'_>)>;

thread_local! {
    // blit constructs the application itself, from nothing but the window's
    // context, so the closure waits here for it.
    static PENDING: RefCell<Option<Build>> = const { RefCell::new(None) };
}

struct App(Build);

impl Application for App {
    type Input = ();
    type Graphics = cpu::Backend;
    type Context = Context;

    fn new(_: EventLoopProxy<()>, _: TaskScope<Self>, _: &mut Context) -> Self {
        Self(
            PENDING
                .with(|pending| pending.borrow_mut().take())
                .expect("set by run"),
        )
    }

    fn input(&mut self, _: ()) {}

    fn build(&mut self, ui: Ui<'_>) {
        (self.0)(ui);
    }
}

/// Open a window titled `title` and call `build` to fill it, each frame,
/// until the window is closed.
///
/// Text is set in the fonts egui ships with, so a graph reads the same as in
/// the egui editor. Rendering is on the CPU, and the window opens on X11 as
/// well as Wayland and macOS.
///
/// ```no_run
/// use nodez::{Graph, NodeLibrary};
/// use nodez_blit::NodeEditor;
///
/// let library = NodeLibrary::new();
/// let mut graph = Graph::new();
/// let mut editor = NodeEditor::new();
/// nodez_blit::run("my graph", move |ui| {
///     editor.show(ui, &library, &mut graph);
/// })
/// .unwrap();
/// ```
pub fn run(title: &str, build: impl FnMut(Ui<'_>) + 'static) -> Result<(), RunError> {
    run_sized(title, (1280, 800), build)
}

/// [`run`], in a window of `size` logical pixels.
pub(crate) fn run_sized(title: &str, size: (u32, u32), build: impl FnMut(Ui<'_>) + 'static) -> Result<(), RunError> {
    PENDING.with(|pending| *pending.borrow_mut() = Some(Box::new(build)));
    let window = WindowAttributes::default()
        .with_title(title)
        .with_inner_size(LogicalSize::new(size.0, size.1));
    let graphics = cpu::Backend::new(text(), cpu::Config::default());
    blit_desktop::run::<App>(Config {
        window,
        context: Context::new(graphics),
    })
}

/// Text layout with egui's fonts registered: a proportional face, with a
/// monospace one and emoji to fall back on, and [`MONOSPACE`](crate::MONOSPACE) the other way
/// round.
fn text() -> blit_text_parley::Backend {
    let mut text = blit_text_parley::Backend::default();
    let mut names = |font: &'static [u8]| -> Vec<FontFamilyName<'static>> {
        let collection = &mut text.fonts.collection;
        let ids: Vec<_> = collection.register_fonts(Blob::new(Arc::new(font)), None);
        let mut names = Vec::new();
        for (id, _) in ids {
            if let Some(name) = collection.family_name(id) {
                names.push(FontFamilyName::Named(name.to_owned().into()));
            }
        }
        names
    };
    let proportional = names(epaint_default_fonts::UBUNTU_LIGHT);
    let monospace = names(epaint_default_fonts::HACK_REGULAR);
    let emoji = names(epaint_default_fonts::NOTO_EMOJI_REGULAR);
    let both = |first: &[FontFamilyName<'static>], second: &[FontFamilyName<'static>]| {
        first.iter().chain(second).chain(&emoji).cloned().collect::<Vec<_>>()
    };
    let (sans, mono) = (both(&proportional, &monospace), both(&monospace, &proportional));
    text.font(FontId::default(), sans).font(crate::MONOSPACE, mono)
}
