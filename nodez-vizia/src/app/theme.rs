//! vizia's own theme, recolored from the editor's style, so the panels sit
//! one step off the canvas as Blender's do, and the app's few rules of its
//! own.

use nodez::EditorStyle;
use nodez::ecolor::Color32;

/// The colors the panels draw with, worked out from the canvas's background
/// as blit-kit's `Theme::from_background` does, so the vizia and blit apps
/// match.
#[derive(Clone, Copy, Debug)]
pub(super) struct Theme {
    pub dark: bool,
    pub surface: Color32,
    pub border: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    pub field: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub accent: Color32,
    pub warning: Color32,
    pub error: Color32,
}

impl Theme {
    pub fn of(style: &EditorStyle) -> Self {
        let background = style.background;
        let dark = luminance(background) < 0.5;
        let step = if dark { 1 } else { -1 };
        let surface = shift(background, 0x0E * step);
        let text = style.body_text;
        Self {
            dark,
            surface,
            border: shift(surface, 0x18 * step),
            control: shift(surface, 0x14 * step),
            control_hover: shift(surface, 0x24 * step),
            control_active: shift(surface, 0x32 * step),
            field: shift(surface, -0x08 * step),
            text,
            text_weak: mix(text, surface, 0.45),
            accent: Color32::from_rgb(0x47, 0x72, 0xB3),
            warning: if dark {
                Color32::from_rgb(0xE0, 0xA0, 0x40)
            } else {
                Color32::from_rgb(0x9A, 0x60, 0x00)
            },
            error: if dark {
                Color32::from_rgb(0xE8, 0x7C, 0x6A)
            } else {
                Color32::from_rgb(0xB0, 0x30, 0x20)
            },
        }
    }

    /// The color of generated code in the preview.
    pub fn code(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0xCE, 0xD6, 0xC8)
        } else {
            Color32::from_rgb(0x30, 0x38, 0x30)
        }
    }

    /// A category's tint, moved away from the panel so it reads on either.
    pub fn readable(&self, tint: Color32) -> Color32 {
        shift(tint, if self.dark { 0x50 } else { -0x50 })
    }

    /// vizia's theme variables set to these colors, and the rules for what
    /// the app adds to vizia's views.
    pub fn css(&self) -> String {
        let surface = hex(self.surface);
        let border = hex(self.border);
        let control = hex(self.control);
        let hover = hex(self.control_hover);
        let active = hex(self.control_active);
        let field = hex(self.field);
        let text = hex(self.text);
        let weak = hex(self.text_weak);
        let accent = hex(self.accent);
        let error = hex(self.error);
        let warning = hex(self.warning);
        let code = hex(self.code());
        format!(
            ":root, .dark {{
                --background: {surface};
                --foreground: {text};
                --card: {surface};
                --card-foreground: {text};
                --popover: {control};
                --popover-foreground: {text};
                --primary: {accent};
                --primary-hover: {accent};
                --primary-active: {accent};
                --primary-foreground: #ffffff;
                --secondary: {control};
                --secondary-hover: {hover};
                --secondary-active: {active};
                --secondary-foreground: {text};
                --muted: {control};
                --muted-foreground: {weak};
                --accent: {hover};
                --accent-foreground: {text};
                --destructive: {error};
                --border: {border};
                --input: {border};
                --ring: {accent};
                --control-radius: 3px;
            }}
            .nodez-app {{ background-color: {surface}; color: {text}; }}
            .nodez-app textbox {{ background-color: {field}; }}
            .nodez-app label.heading {{ font-size: 18px; }}
            .nodez-app label.caption {{ font-size: 12px; color: {weak}; }}
            .nodez-app label.weak {{ color: {weak}; }}
            .nodez-app label.small {{ font-size: 12px; }}
            .nodez-app label.error {{ color: {error}; }}
            .nodez-app label.warning {{ color: {warning}; }}
            .nodez-app label.code {{ font-family: \"Hack\"; font-size: 13px; color: {code}; }}
            .nodez-app label.mono {{ font-family: \"Hack\"; font-size: 12px; }}
            .nodez-app button.link {{
                background-color: transparent; border-width: 0px; padding: 0px;
                color: {accent}; height: auto;
            }}
            .nodez-app button.link:hover {{ background-color: transparent; }}
            .nodez-app button.palette-entry {{
                width: 1s; alignment: left; background-color: {control};
                border-width: 1px; border-color: {border};
            }}
            .nodez-app button.palette-entry:hover {{ background-color: {hover}; }}
            .nodez-app button.palette-entry:active {{ background-color: {active}; }}
            .nodez-app .fold {{ padding: 4px 2px; gap: 6px; height: auto; cursor: hand; }}
            .nodez-app .veil {{ background-color: #00000078; }}
            .nodez-app .dialog {{
                background-color: {surface}; border-width: 1px; border-color: {border};
                corner-radius: 6px; padding: 14px; gap: 8px; width: 360px; height: auto;
            }}"
        )
    }
}

/// `#rrggbbaa`, as vizia's stylesheets take it.
pub(crate) fn hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// Lighter for a positive `by`, darker for a negative one.
fn shift(c: Color32, by: i32) -> Color32 {
    let f = |v: u8| (v as i32 + by).clamp(0, 255) as u8;
    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// `a` moved `t` of the way to `b`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}
