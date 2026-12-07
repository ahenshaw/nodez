//! The few widgets the app's panels are made of, built from blit's layout,
//! text and press handling, in colors taken from the editor's style.

use blit::state::Open;
use blit::{Sides, Ui};
use blit_gui::rectangle::Rectangle;
use blit_gui::style::{Border, BorderRadius};
use blit_gui::text::{Text, TextOptions, TextOverflow, TextStyle, TextWrap, VerticalAlign};
use blit_gui_widget::interact;
use blit_gui_widget::layout::{Align, Justify, flex};
use nodez::EditorStyle;
use nodez::ecolor::Color32;
use nodez::ui::lerp_color;

use crate::paint::{Canvas, color};

/// A row or column being filled.
pub(super) type Flex<'a, C> = Ui<'a, C, Open<flex::Layout<f32>>>;

pub(super) const TEXT: f32 = 14.0;
pub(super) const SMALL: f32 = 12.0;
pub(super) const HEADING: f32 = 18.0;

/// The panels' colors, one step off the canvas as Blender's are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Theme {
    pub panel: Color32,
    pub border: Color32,
    pub button: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub field: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub code: Color32,
    pub dark: bool,
}

impl Theme {
    pub fn of(style: &EditorStyle) -> Self {
        let dark = style.background.r() < 128;
        let step = if dark { 1 } else { -1 };
        let panel = shift(style.background, 0x0E * step);
        let text = style.body_text;
        Self {
            panel,
            border: shift(panel, 0x18 * step),
            button: shift(panel, 0x14 * step),
            hover: shift(panel, 0x24 * step),
            pressed: shift(panel, 0x32 * step),
            field: shift(panel, -0x08 * step),
            text,
            weak: lerp_color(text, panel, 0.45),
            accent: Color32::from_rgb(0x47, 0x72, 0xB3),
            warn: if dark {
                Color32::from_rgb(0xE0, 0xA0, 0x40)
            } else {
                Color32::from_rgb(0x9A, 0x60, 0x00)
            },
            error: if dark {
                Color32::from_rgb(0xE8, 0x7C, 0x6A)
            } else {
                Color32::from_rgb(0xB0, 0x30, 0x20)
            },
            code: if dark {
                Color32::from_rgb(0xCE, 0xD6, 0xC8)
            } else {
                Color32::from_rgb(0x30, 0x38, 0x30)
            },
            dark,
        }
    }

    /// A category's tint, moved away from the panel so it reads on either.
    pub fn readable(&self, tint: Color32) -> Color32 {
        shift(tint, if self.dark { 0x50 } else { -0x50 })
    }
}

pub(super) fn shift(c: Color32, by: i32) -> Color32 {
    let channel = |v: u8| (i32::from(v) + by).clamp(0, 255) as u8;
    Color32::from_rgb(channel(c.r()), channel(c.g()), channel(c.b()))
}

pub(super) fn style(size: f32, fill: Color32) -> TextStyle<'static> {
    TextStyle::new().size(size).color(color(fill))
}

/// One line of text, cut short with an ellipsis if there is no room.
pub(super) fn label<C: Canvas>(parent: &mut Flex<'_, C>, text: &str, size: f32, fill: Color32) {
    let options = TextOptions::new()
        .max_lines(1)
        .overflow(TextOverflow::Ellipsis)
        .vertical_align(VerticalAlign::Center);
    parent
        .child()
        .insert(Text::new(text).style(style(size, fill)).options(options));
}

/// Text that wraps to the width it is given.
pub(super) fn paragraph<C: Canvas>(parent: &mut Flex<'_, C>, text: &str, size: f32, fill: Color32) {
    let options = TextOptions::new().wrap(TextWrap::Word);
    parent
        .child()
        .insert(Text::new(text).style(style(size, fill)).options(options));
}

/// A filled background for the node being built.
pub(super) fn fill(fill: Color32) -> Rectangle<'static> {
    Rectangle::new().background(color(fill))
}

/// A thin line across a column, or down a row.
pub(super) fn separator<C: Canvas>(parent: &mut Flex<'_, C>, theme: &Theme, vertical: bool) {
    let item = if vertical {
        flex::item().width(1.0).height(18.0)
    } else {
        flex::item().height(1.0)
    };
    parent.child().item(item).insert(fill(theme.border));
}

/// A push button; `true` when it was clicked.
pub(super) fn button<C: Canvas>(
    parent: &mut Flex<'_, C>,
    theme: &Theme,
    text: &str,
    enabled: bool,
) -> bool {
    button_with(parent, theme, text, enabled, false, flex::item())
}

/// A button that stays lit while `on`, like a tab.
pub(super) fn button_with<C: Canvas>(
    parent: &mut Flex<'_, C>,
    theme: &Theme,
    text: &str,
    enabled: bool,
    on: bool,
    item: flex::Item<f32>,
) -> bool {
    let mut ui = parent.child().item(item);
    let press = if enabled {
        ui.interact(interact::press())
    } else {
        interact::press::Response::default()
    };
    let background = if press.active {
        theme.pressed
    } else if on {
        lerp_color(theme.button, theme.accent, 0.6)
    } else if press.hovered {
        theme.hover
    } else {
        theme.button
    };
    let mut body = ui
        .layout(flex::row().align(Align::Center).justify(Justify::Center))
        .pad(Sides::xy(10.0, 4.0));
    body.insert(
        Rectangle::new()
            .background(color(background))
            .border(Border::solid(1.0, color(theme.border)))
            .radius(BorderRadius::all(3.0)),
    );
    let fill = if enabled { theme.text } else { theme.weak };
    // Whole, not cut short: a button is as wide as its label.
    body.child()
        .insert(Text::new(text).style(style(TEXT, fill)));
    press.clicked && enabled
}

/// A checkbox and its label; `true` when it was toggled.
pub(super) fn checkbox<C: Canvas>(
    parent: &mut Flex<'_, C>,
    theme: &Theme,
    text: &str,
    value: &mut bool,
) -> bool {
    let mut ui = parent.child();
    let press = ui.interact(interact::press());
    if press.clicked {
        *value = !*value;
    }
    let mut row = ui
        .layout(flex::row().gap(5.0).align(Align::Center))
        .pad(Sides::xy(2.0, 4.0));
    let box_fill = if *value {
        theme.accent
    } else if press.hovered {
        theme.hover
    } else {
        theme.field
    };
    {
        let mut check = row
            .child()
            .item(flex::item().width(14.0).height(14.0))
            .layout(flex::row().align(Align::Center).justify(Justify::Center));
        check.insert(
            Rectangle::new()
                .background(color(box_fill))
                .border(Border::solid(1.0, color(theme.border)))
                .radius(BorderRadius::all(3.0)),
        );
        if *value {
            label(&mut check, "\u{2713}", SMALL, Color32::WHITE);
        }
    }
    label(&mut row, text, TEXT, theme.text);
    press.clicked
}

/// A line of text that can be clicked, like a link.
pub(super) fn link<C: Canvas>(parent: &mut Flex<'_, C>, theme: &Theme, text: &str) -> bool {
    let mut ui = parent.child();
    let press = ui.interact(interact::press());
    let mut row = ui.layout(flex::row().align(Align::Center));
    let fill = if press.hovered {
        theme.text
    } else {
        lerp_color(theme.text, theme.accent, 0.6)
    };
    label(&mut row, text, TEXT, fill);
    press.clicked
}

/// A gap of `size` along the parent's axis.
pub(super) fn space<C: Canvas>(parent: &mut Flex<'_, C>, size: f32) {
    parent
        .child()
        .item(flex::item().width(size).height(size))
        .insert(());
}

/// What takes up the rest of a row, pushing what follows to its end.
pub(super) fn spring<C: Canvas>(parent: &mut Flex<'_, C>) {
    parent.child().item(flex::item().grow()).insert(());
}
