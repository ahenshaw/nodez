//! The blit-kit theme the app's panels draw with, taken from the editor's
//! style, and the one control blit-kit has no form of.

use blit::Sides;
use blit_gui::color::Color;
use blit_gui_widget::interact;
use blit_gui_widget::layout::{Align, flex};
use blit_kit::theme::{mix, shift};
use blit_kit::{Flex, Label, State, Theme};
use nodez::EditorStyle;
use nodez::ecolor::Color32;

use crate::paint::{Canvas, color};

/// A blit-kit theme whose background and text are the editor's, so the
/// panels sit one step off the canvas as Blender's do.
pub(super) fn of(style: &EditorStyle) -> Theme {
    let mut theme = Theme::from_background(color(style.background));
    theme.text = color(style.body_text);
    theme.text_weak = mix(theme.text, theme.surface, 0.45);
    theme
}

/// The color of generated code in the preview.
pub(super) fn code(theme: &Theme) -> Color {
    if theme.is_dark() {
        Color::rgb(0xCE, 0xD6, 0xC8)
    } else {
        Color::rgb(0x30, 0x38, 0x30)
    }
}

/// A category's tint, moved away from the panel so it reads on either.
pub(super) fn readable(theme: &Theme, tint: Color32) -> Color {
    shift(color(tint), if theme.is_dark() { 0x50 } else { -0x50 })
}

/// A palette entry: a full-width button with its label on the left, where
/// blit-kit's buttons center theirs.
pub(super) fn palette_entry<C: Canvas>(
    parent: &mut Flex<'_, C>,
    theme: &Theme,
    text: &str,
) -> bool {
    let mut ui = parent.child();
    let press = ui.interact(interact::press());
    let state = State::of(&press, true);
    let mut body = ui
        .layout(flex::row().align(Align::Center))
        .pad(Sides::xy(theme.padding_x, theme.padding_y));
    body.insert(
        blit_gui::rectangle::Rectangle::new()
            .background(theme.control_fill(state))
            .border(blit_gui::style::Border::solid(
                theme.border_width,
                theme.border,
            ))
            .radius(blit_gui::style::BorderRadius::all(theme.radius)),
    );
    body.child().build(Label::new(theme, text));
    press.clicked
}
