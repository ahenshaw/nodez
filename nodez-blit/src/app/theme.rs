//! The blit-kit theme the app's panels draw with, taken from the editor's
//! style.

use blit_gui::color::Color;
use blit_kit::Theme;
use blit_kit::theme::{mix, shift};
use nodez::EditorStyle;
use nodez::ecolor::Color32;

use crate::paint::color;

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
