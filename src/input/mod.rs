//! Actions: what screens receive instead of keys and buttons (rule 6).
//! SPEC section 11.
//!
//! `Input` turns SDL events into presses: keys, controller buttons, the
//! D-pad, the left stick and the triggers. Moves repeat while held, on our
//! own timing (`repeat`). It also remembers which controller was used last,
//! so hint bars can show its symbols (`glyphs`).

pub mod glyphs;
pub mod repeat;

use std::time::Instant;

use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, GamepadType};
use sdl3::keyboard::{Keycode, Mod};
use tracing::{debug, info, warn};

use glyphs::{PadKind, SymbolSetting, Symbols};
use repeat::{Direction, Echoes, Repeat};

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
    /// Video, picture or plain background. On the keyboard (V); controllers
    /// change it in the pause menu.
    Background,
    /// Backspace: deletes a letter of a search. Keyboard only; on a
    /// controller, B deletes while the on-screen keyboard has focus.
    Erase,
}

impl Action {
    pub fn direction(self) -> Option<Direction> {
        match self {
            Action::Up => Some(Direction::Up),
            Action::Down => Some(Direction::Down),
            Action::Left => Some(Direction::Left),
            Action::Right => Some(Direction::Right),
            _ => None,
        }
    }
}

/// One action, and whether it comes from holding a move rather than
/// pressing it. A slider steps on both; leaving a control takes a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Press {
    pub action: Action,
    pub repeat: bool,
}

impl Press {
    pub fn new(action: Action) -> Press {
        Press {
            action,
            repeat: false,
        }
    }
}

/// Just the actions, for screens that don't care about repeats.
pub fn actions(presses: &[Press]) -> Vec<Action> {
    presses.iter().map(|p| p.action).collect()
}

/// What is held down, so its release stops the right repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Key(Keycode),
    Button(u32, Button),
    Stick(u32),
}

/// Where the last press came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    Keyboard,
    Pad { kind: PadKind, name: String },
}

struct Pad {
    /// Held only to keep it open: SDL sends events for open ones only.
    _gamepad: sdl3::gamepad::Gamepad,
    id: u32,
    kind: PadKind,
    name: String,
    stick: (f32, f32),
    pointing: Option<Direction>,
    triggers: [bool; 2],
}

pub struct Input {
    subsystem: Option<sdl3::GamepadSubsystem>,
    /// To name a device SDL sees but has no button layout for.
    joysticks: Option<sdl3::JoystickSubsystem>,
    pads: Vec<Pad>,
    repeat: Repeat<Held>,
    /// Keys and buttons down now, with their actions: for holds that
    /// don't repeat, like Back to quit.
    down: Vec<(Held, Action)>,
    echoes: Echoes,
    start: Instant,
    last: Device,
    /// The controller used last was unplugged: its name, until taken.
    lost: Option<String>,
    /// The "Controller symbols" and "Swap A and B" settings.
    pub symbols: SymbolSetting,
    pub swap_confirm: bool,
}

impl Input {
    pub fn new(sdl: &sdl3::Sdl) -> Input {
        let subsystem = match sdl.gamepad() {
            Ok(subsystem) => Some(subsystem),
            Err(error) => {
                warn!("controllers unavailable: {error}");
                None
            }
        };
        Input {
            subsystem,
            joysticks: sdl.joystick().ok(),
            pads: Vec::new(),
            repeat: Repeat::default(),
            down: Vec::new(),
            echoes: Echoes::default(),
            start: Instant::now(),
            last: Device::Keyboard,
            lost: None,
            symbols: SymbolSetting::Auto,
            swap_confirm: false,
        }
    }

    fn now_s(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Call for every event. Returns the press it makes, if any.
    /// The controller used last was unplugged since the last call: its
    /// name. The singing screen pauses for it (SPEC section 8).
    pub fn take_lost(&mut self) -> Option<String> {
        self.lost.take()
    }

    pub fn handle(&mut self, event: &Event) -> Option<Press> {
        let now = self.now_s();
        match *event {
            // Keys let go in another window send no key-up here.
            Event::Window {
                win_event: sdl3::event::WindowEvent::FocusLost,
                ..
            } => {
                self.down.clear();
                None
            }
            Event::GamepadAdded { which, .. } => {
                self.open(which);
                None
            }
            Event::JoyDeviceAdded { which, .. } => {
                self.report_unknown(which);
                None
            }
            Event::GamepadRemoved { which, .. } => {
                let id = which.raw();
                let name = self
                    .pads
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone());
                self.pads.retain(|p| p.id != id);
                // Pads are told apart by name in `Device`: it was the one
                // used last if no other with its name is left.
                if let (Some(name), Device::Pad { name: last, .. }) = (name, &self.last)
                    && *last == name
                    && !self.pads.iter().any(|p| p.name == name)
                {
                    self.lost = Some(name);
                }
                // Rule 5: whatever it held stops; nothing else happens.
                self.repeat.stop();
                self.down
                    .retain(|(held, _)| !matches!(held, Held::Button(pad, _) if *pad == id));
                info!("controller disconnected");
                None
            }
            Event::KeyDown {
                keycode: Some(key),
                keymod,
                repeat,
                ..
            } => {
                // We repeat moves ourselves; the system's repeat is ignored.
                if repeat {
                    return None;
                }
                let action = from_key(key, keymod)?;
                self.last = Device::Keyboard;
                if action.direction().is_some() {
                    self.repeat.press(Held::Key(key), action, now);
                }
                self.down.push((Held::Key(key), action));
                Some(Press::new(action))
            }
            Event::KeyUp {
                keycode: Some(key), ..
            } => {
                self.repeat.release(Held::Key(key));
                self.down.retain(|(held, _)| *held != Held::Key(key));
                None
            }
            Event::JoyButtonDown {
                which, button_idx, ..
            } => {
                debug!("joystick {which}: raw button {button_idx}");
                None
            }
            Event::GamepadButtonDown { which, button, .. } => {
                let id = which.raw();
                debug!("controller {id}: {button:?}");
                let pad = self.pads.iter().find(|p| p.id == id)?;
                let action = from_button(button, pad.kind.confirm_is_east() ^ self.swap_confirm)?;
                let device = Device::Pad {
                    kind: pad.kind,
                    name: pad.name.clone(),
                };
                if !self.echoes.is_new(id, action, now) {
                    return None;
                }
                self.last = device;
                if action.direction().is_some() {
                    self.repeat.press(Held::Button(id, button), action, now);
                }
                self.down.push((Held::Button(id, button), action));
                Some(Press::new(action))
            }
            Event::GamepadButtonUp { which, button, .. } => {
                let held = Held::Button(which.raw(), button);
                self.repeat.release(held);
                self.down.retain(|(h, _)| *h != held);
                None
            }
            Event::GamepadAxisMotion {
                which, axis, value, ..
            } => self.axis(which.raw(), axis, f32::from(value) / 32767.0, now),
            _ => None,
        }
    }

    fn axis(&mut self, id: u32, axis: Axis, value: f32, now: f64) -> Option<Press> {
        let pad = self.pads.iter_mut().find(|p| p.id == id)?;
        let action = match axis {
            Axis::LeftX | Axis::LeftY => {
                if axis == Axis::LeftX {
                    pad.stick.0 = value;
                } else {
                    pad.stick.1 = value;
                }
                let (x, y) = pad.stick;
                let pointing = repeat::stick_direction(x, y, pad.pointing);
                if pointing == pad.pointing {
                    return None;
                }
                pad.pointing = pointing;
                self.repeat.release(Held::Stick(id));
                let action = pointing?.action();
                self.repeat.press(Held::Stick(id), action, now);
                action
            }
            Axis::TriggerLeft | Axis::TriggerRight => {
                let which = usize::from(axis == Axis::TriggerRight);
                let down = repeat::trigger_down(value, pad.triggers[which]);
                let pressed = down && !pad.triggers[which];
                pad.triggers[which] = down;
                if !pressed {
                    return None;
                }
                if which == 0 {
                    Action::PreviousLetter
                } else {
                    Action::NextLetter
                }
            }
            Axis::RightX | Axis::RightY => return None,
        };
        let (kind, name) = (pad.kind, pad.name.clone());
        if !self.echoes.is_new(id, action, now) {
            return None;
        }
        self.last = Device::Pad { kind, name };
        Some(Press::new(action))
    }

    /// Repeats for moves still held. Call once a frame, after the events.
    pub fn repeats(&mut self) -> Option<Press> {
        let now = self.now_s();
        self.repeat.due(now).map(|action| Press {
            action,
            repeat: true,
        })
    }

    /// While a move is held the screen must keep updating, so its repeats
    /// arrive on time.
    pub fn is_holding(&self) -> bool {
        self.repeat.is_holding()
    }

    /// A key or button for `action` is down now.
    pub fn is_down(&self, action: Action) -> bool {
        self.down.iter().any(|(_, a)| *a == action)
    }

    pub fn last_device(&self) -> &Device {
        &self.last
    }

    /// The symbols hint bars should show now.
    pub fn symbols(&self) -> Symbols {
        let pad = match (self.symbols, &self.last) {
            (SymbolSetting::Fixed(kind), _) => Some(kind),
            (SymbolSetting::Auto, Device::Pad { kind, .. }) => Some(*kind),
            (SymbolSetting::Auto, Device::Keyboard) => None,
        };
        Symbols {
            pad,
            swap: self.swap_confirm,
        }
    }

    /// Every controller arrives as a joystick first; one SDL knows the
    /// buttons of arrives as a gamepad too. One it doesn't can't be used:
    /// say so, with what a mapping for it needs.
    fn report_unknown(&self, which: sdl3::joystick::JoystickId) {
        let (Some(gamepads), Some(joysticks)) = (&self.subsystem, &self.joysticks) else {
            return;
        };
        if gamepads.is_gamepad(which) {
            return;
        }
        match joysticks.open(which) {
            Ok(joystick) => warn!(
                "controller not usable: {} (GUID {}): SDL doesn't know its buttons",
                joystick.name(),
                joystick.guid()
            ),
            Err(error) => warn!("a controller was found but could not be opened: {error}"),
        }
    }

    fn open(&mut self, which: sdl3::joystick::JoystickId) {
        let Some(subsystem) = &self.subsystem else {
            return;
        };
        if self.pads.iter().any(|p| p.id == which.raw()) {
            return;
        }
        match subsystem.open(which) {
            Ok(gamepad) => {
                let name = gamepad.name().unwrap_or_default();
                let reported = match gamepad.r#type() {
                    GamepadType::PS3 | GamepadType::PS4 | GamepadType::PS5 => PadKind::PlayStation,
                    GamepadType::NintendoSwitchPro
                    | GamepadType::NintendoSwitchJoyconLeft
                    | GamepadType::NintendoSwitchJoyconRight
                    | GamepadType::NintendoSwitchJoyconPair => PadKind::Nintendo,
                    _ => PadKind::Xbox,
                };
                let kind = PadKind::from_name(&name, reported);
                info!("controller connected: {name} ({kind:?} symbols)");
                // What a controller that connects but does nothing needs.
                debug!(
                    "controller {name}: GUID {}, mapping {:?}",
                    subsystem.guid_for_id(which),
                    gamepad.mapping()
                );
                self.pads.push(Pad {
                    _gamepad: gamepad,
                    id: which.raw(),
                    kind,
                    name,
                    stick: (0.0, 0.0),
                    pointing: None,
                    triggers: [false; 2],
                });
            }
            Err(error) => warn!("could not open a controller: {error}"),
        }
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
        Keycode::Backspace => Action::Erase,
        _ => return None,
    })
}

/// SDL names buttons by position: South is the bottom one, A on Xbox and
/// ✕ on PlayStation. Confirm and Back follow the printed letter, so on
/// Nintendo (A on the right) they swap, and the "swap A and B" setting
/// swaps them again. The other buttons follow the position.
fn from_button(button: Button, confirm_is_east: bool) -> Option<Action> {
    let (south, east) = if confirm_is_east {
        (Action::Back, Action::Confirm)
    } else {
        (Action::Confirm, Action::Back)
    };
    Some(match button {
        Button::South => south,
        Button::East => east,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_follows_the_printed_letter() {
        assert_eq!(from_button(Button::South, false), Some(Action::Confirm));
        assert_eq!(from_button(Button::East, false), Some(Action::Back));
        // Nintendo, or the swap setting: A is on the right.
        assert_eq!(from_button(Button::East, true), Some(Action::Confirm));
        assert_eq!(from_button(Button::South, true), Some(Action::Back));
        // The others follow the position either way.
        for swapped in [false, true] {
            assert_eq!(from_button(Button::West, swapped), Some(Action::Search));
            assert_eq!(from_button(Button::North, swapped), Some(Action::Random));
        }
    }
}
