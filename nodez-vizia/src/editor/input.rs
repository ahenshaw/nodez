//! The editor's own events, and turning vizia's window events into them.

use std::time::Duration;

use nodez::emath::{Pos2, Vec2, vec2};
use vizia::prelude::{Code, NamedKey};

/// How long the pointer rests on a socket before its tooltip shows.
pub(crate) const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

/// A key, as far as the editor's shortcuts care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Character(char),
    ArrowUp,
    ArrowDown,
    Escape,
    Delete,
    Home,
    Enter,
    Other,
}

impl Key {
    /// The key a vizia key press names: the character it types if it types
    /// one, else the physical key.
    pub(crate) fn from_vizia(code: Code, key: Option<&vizia::prelude::Key>) -> Self {
        use vizia::prelude::Key as K;
        match key {
            Some(K::Character(s)) if s.chars().count() == 1 => {
                return Self::Character(s.chars().next().unwrap_or_default());
            }
            Some(K::Named(NamedKey::ArrowUp)) => return Self::ArrowUp,
            Some(K::Named(NamedKey::ArrowDown)) => return Self::ArrowDown,
            Some(K::Named(NamedKey::Escape)) => return Self::Escape,
            Some(K::Named(NamedKey::Delete)) => return Self::Delete,
            Some(K::Named(NamedKey::Home)) => return Self::Home,
            Some(K::Named(NamedKey::Enter)) => return Self::Enter,
            _ => {}
        }
        match code {
            Code::ArrowUp => Self::ArrowUp,
            Code::ArrowDown => Self::ArrowDown,
            Code::Escape => Self::Escape,
            Code::Delete => Self::Delete,
            Code::Home => Self::Home,
            Code::Enter | Code::NumpadEnter => Self::Enter,
            Code::Period | Code::NumpadDecimal => Self::Character('.'),
            code => letter(code).map_or(Self::Other, Self::Character),
        }
    }
}

/// The letter a physical key is labelled with on a US keyboard.
fn letter(code: Code) -> Option<char> {
    let name = format!("{code:?}");
    let rest = name.strip_prefix("Key")?;
    let mut chars = rest.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_uppercase()).then(|| c.to_ascii_lowercase())
}

/// The modifier keys held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modifiers(u8);

#[allow(dead_code)] // the constants are for the tests
impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1);
    pub const CONTROL: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const SUPER: Self = Self(1 << 3);

    pub const fn new(shift: bool, control: bool, alt: bool, super_key: bool) -> Self {
        Self(shift as u8 | (control as u8) << 1 | (alt as u8) << 2 | (super_key as u8) << 3)
    }

    pub fn from_vizia(m: &vizia::prelude::Modifiers) -> Self {
        Self::new(m.shift(), m.ctrl(), m.alt(), m.logo())
    }

    pub const fn shift(self) -> bool {
        self.0 & Self::SHIFT.0 != 0
    }

    pub const fn control(self) -> bool {
        self.0 & Self::CONTROL.0 != 0
    }

    pub const fn alt(self) -> bool {
        self.0 & Self::ALT.0 != 0
    }

    pub const fn super_key(self) -> bool {
        self.0 & Self::SUPER.0 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseButton {
    Primary,
    Secondary,
    Middle,
    Other,
}

impl MouseButton {
    pub(crate) fn from_vizia(button: vizia::prelude::MouseButton) -> Self {
        use vizia::prelude::MouseButton as B;
        match button {
            B::Left => Self::Primary,
            B::Right => Self::Secondary,
            B::Middle => Self::Middle,
            _ => Self::Other,
        }
    }
}

/// What one input was, as far as the canvas cares.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Down {
        at: Pos2,
        button: MouseButton,
        modifiers: Modifiers,
    },
    Up {
        at: Pos2,
        button: MouseButton,
    },
    Move {
        at: Pos2,
        #[allow(dead_code)] // kept to match the other front ends
        modifiers: Modifiers,
    },
    Leave,
    /// How far the content would move: up the wheel is negative.
    Scroll {
        at: Pos2,
        delta: Vec2,
        modifiers: Modifiers,
        /// From a trackpad rather than a wheel's notches.
        continuous: bool,
    },
    Key {
        key: Key,
        modifiers: Modifiers,
    },
    Cancel,
}

/// A scroll as vizia reports it, in the editor's terms.
///
/// vizia passes a wheel on in notches, and a trackpad in pixels over 20,
/// both as the content's travel upward. A whole number of notches is taken
/// for a wheel; anything finer for a trackpad.
pub(crate) fn scroll_delta(x: f32, y: f32, scale: f32) -> (Vec2, bool) {
    let continuous = x.fract() != 0.0 || y.fract() != 0.0;
    let delta = if continuous {
        // Back to physical pixels, then to logical ones.
        vec2(x, y) * -20.0 / scale.max(f32::EPSILON)
    } else {
        // A notch is 40 points, as blit has it.
        vec2(x, y) * -40.0
    };
    (delta, continuous)
}
