//! Actions: what screens receive instead of keys and buttons (rule 6).
//! SPEC section 11.
//!
//! This is the first, small part of milestone 7. Still to come there: hold
//! to repeat, the left stick, controller symbols, the Nintendo layout and
//! the Steam duplicate.

use sdl3::event::Event;
use sdl3::gamepad::Button;
use sdl3::keyboard::{Keycode, Mod};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Confirm,
    Back,
    Search,
    Random,
    PreviousTab,
    NextTab,
    PreviousLetter,
    NextLetter,
    Pause,
    Up,
    Down,
    Left,
    Right,
    /// Video, picture or plain background. Keyboard only until the pause
    /// menu (milestone 10) offers it to controllers.
    Background,
}

/// The action for an event, if it is a key or button press that has one.
pub fn action_for(event: &Event) -> Option<Action> {
    match event {
        Event::KeyDown {
            keycode: Some(key),
            keymod,
            repeat,
            ..
        } => {
            let action = from_key(*key, *keymod)?;
            // Held keys repeat only for moving. Milestone 7 replaces the
            // system's repeat with our own timing.
            let moves = matches!(
                action,
                Action::Up | Action::Down | Action::Left | Action::Right
            );
            (!*repeat || moves).then_some(action)
        }
        Event::GamepadButtonDown { button, .. } => from_button(*button),
        _ => None,
    }
}

fn from_key(key: Keycode, keymod: Mod) -> Option<Action> {
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    Some(match key {
        Keycode::Return | Keycode::KpEnter => Action::Confirm,
        Keycode::Escape => Action::Back,
        Keycode::Slash => Action::Search,
        Keycode::F5 => Action::Random,
        Keycode::PageUp if ctrl => Action::PreviousLetter,
        Keycode::PageDown if ctrl => Action::NextLetter,
        Keycode::PageUp => Action::PreviousTab,
        Keycode::PageDown => Action::NextTab,
        Keycode::F10 => Action::Pause,
        Keycode::Up => Action::Up,
        Keycode::Down => Action::Down,
        Keycode::Left => Action::Left,
        Keycode::Right => Action::Right,
        Keycode::V => Action::Background,
        _ => return None,
    })
}

/// SDL names buttons by position: South is A on Xbox and ✕ on PlayStation.
/// Nintendo's printed A is on the right (East): milestone 7 handles that.
fn from_button(button: Button) -> Option<Action> {
    Some(match button {
        Button::South => Action::Confirm,
        Button::East => Action::Back,
        Button::West => Action::Search,
        Button::North => Action::Random,
        Button::LeftShoulder => Action::PreviousTab,
        Button::RightShoulder => Action::NextTab,
        Button::Start => Action::Pause,
        Button::DPadUp => Action::Up,
        Button::DPadDown => Action::Down,
        Button::DPadLeft => Action::Left,
        Button::DPadRight => Action::Right,
        _ => return None,
    })
}

/// Keeps every connected controller open: SDL only sends button events for
/// open ones. A controller that goes away is closed; nothing crashes.
pub struct Controllers {
    subsystem: Option<sdl3::GamepadSubsystem>,
    open: Vec<sdl3::gamepad::Gamepad>,
}

impl Controllers {
    pub fn new(sdl: &sdl3::Sdl) -> Self {
        let subsystem = match sdl.gamepad() {
            Ok(subsystem) => Some(subsystem),
            Err(error) => {
                tracing::warn!("controllers unavailable: {error}");
                None
            }
        };
        Controllers {
            subsystem,
            open: Vec::new(),
        }
    }

    /// Call for every event.
    pub fn handle(&mut self, event: &Event) {
        let Some(subsystem) = &self.subsystem else {
            return;
        };
        match event {
            Event::GamepadAdded { which, .. } => match subsystem.open(*which) {
                Ok(gamepad) => {
                    tracing::info!(
                        "controller connected: {}",
                        gamepad.name().unwrap_or_default()
                    );
                    self.open.push(gamepad);
                }
                Err(error) => tracing::warn!("could not open a controller: {error}"),
            },
            Event::GamepadRemoved { which, .. } => {
                self.open
                    .retain(|gamepad| gamepad.id().ok() != Some(*which));
                tracing::info!("controller disconnected");
            }
            _ => {}
        }
    }
}
