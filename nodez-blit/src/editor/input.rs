//! Turning blit's input into the editor's events.

use std::time::Duration;

use blit::input::{Input, Key, Modifiers, MouseButton};
use blit::{Interact, InteractCx, KeyboardEvent};
use nodez::emath::{Pos2, Vec2, pos2, vec2};

/// How long the pointer rests on a socket before its tooltip shows.
pub(super) const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

/// What one input was, as far as the canvas cares.
#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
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
        modifiers: Modifiers,
    },
    Leave,
    Scroll {
        at: Pos2,
        delta: Vec2,
        modifiers: Modifiers,
        continuous: bool,
    },
    Key {
        key: Key,
        modifiers: Modifiers,
    },
    Cancel,
}

impl Event {
    pub(super) fn translate(self, by: Vec2) -> Self {
        match self {
            Self::Down {
                at,
                button,
                modifiers,
            } => Self::Down {
                at: at + by,
                button,
                modifiers,
            },
            Self::Up { at, button } => Self::Up {
                at: at + by,
                button,
            },
            Self::Move { at, modifiers } => Self::Move {
                at: at + by,
                modifiers,
            },
            Self::Scroll {
                at,
                delta,
                modifiers,
                continuous,
            } => Self::Scroll {
                at: at + by,
                delta,
                modifiers,
                continuous,
            },
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CanvasResponse {
    pub event: Option<Event>,
    /// The pointer is over the editor rather than something drawn above it.
    pub hovered: bool,
}

/// Hands the editor each input as it arrives.
///
/// blit builds once per input, so each build sees exactly one event. A drag
/// is followed through the raw pointer moves, which keep coming once the
/// pointer has left the editor, rather than through blit's contacts. Keys
/// come through blit's focus routing, so a text field being typed into has
/// them first.
#[derive(Clone, Copy, Debug)]
pub(super) struct CanvasInput;

impl<C: blit::Context<Scalar = f32>> Interact<C> for CanvasInput {
    /// When the pointer last moved.
    type State = Duration;
    type Response = CanvasResponse;

    fn update(&self, moved: &mut Duration, cx: &mut InteractCx<'_, f32>) -> CanvasResponse {
        let p = |p: blit::Point<f32>| pos2(p.x, p.y);
        let event = match cx.input() {
            Input::MouseDown {
                position,
                button,
                modifiers,
            } => Some(Event::Down {
                at: p(*position),
                button: *button,
                modifiers: *modifiers,
            }),
            Input::MouseUp {
                position, button, ..
            } => Some(Event::Up {
                at: p(*position),
                button: *button,
            }),
            Input::MouseMove {
                position,
                modifiers,
            } => {
                *moved = cx.time();
                Some(Event::Move {
                    at: p(*position),
                    modifiers: *modifiers,
                })
            }
            Input::MouseLeave => Some(Event::Leave),
            Input::Scroll {
                position,
                delta,
                modifiers,
                continuous,
                ..
            } => Some(Event::Scroll {
                at: p(*position),
                delta: vec2(delta.x, delta.y),
                modifiers: *modifiers,
                continuous: *continuous,
            }),
            Input::Cancel => Some(Event::Cancel),
            Input::Key(_) => match cx.keyboard() {
                Some(KeyboardEvent::Key(key)) if key.pressed => {
                    cx.claim_keyboard();
                    Some(Event::Key {
                        key: key.key,
                        modifiers: key.modifiers,
                    })
                }
                _ => None,
            },
            _ => None,
        };
        // Come back once the pointer has rested long enough for a tooltip.
        let due = *moved + TOOLTIP_DELAY;
        if cx.time() < due {
            cx.wake_at(due);
        }
        CanvasResponse {
            event,
            hovered: cx.hovered(),
        }
    }
}
