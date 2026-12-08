//! A native window to show the editor in.

use std::sync::Arc;

use blit_desktop::winit::dpi::LogicalSize;
use blit_desktop::{Application, Config, WindowAttributes, cpu};
use blit_gui::text::FontId;
use blit_text_parley::parley::FontFamilyName;
use blit_text_parley::parley::fontique::Blob;

pub use blit_desktop::RunError;

/// The context [`run`] builds its UI with.
pub type Context = blit_desktop::DesktopContext<cpu::Backend>;

/// A node of the UI [`run`] builds.
pub type Ui<'a> = blit::Ui<'a, Context>;

type Build = Box<dyn FnMut(Ui<'_>)>;

struct App(Build);

impl Application for App {
    type Input = ();
    type Graphics = cpu::Backend;
    type Context = Context;

    fn input(&mut self, _: ()) {}

    fn build(&mut self, ui: Ui<'_>) {
        (self.0)(ui);
    }
}

/// Open a window titled `title` and call `build` to fill it, each frame,
/// until the window is closed.
///
/// Closing the window sets `quit` on the context before the next build.
/// Clear it there, through [`blit::Ui::context_mut`], to keep the window
/// open, say to ask about unsaved changes first; set it to close.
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
    let window = WindowAttributes::default()
        .with_title(title)
        .with_inner_size(LogicalSize::new(size.0, size.1));
    let graphics = cpu::Backend::new(text(), cpu::Config::default());
    let config = Config {
        window,
        context: Context::new(graphics),
    };
    let build: Build = Box::new(build);
    blit_desktop::run(config, move |_, _, _| App(build))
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
