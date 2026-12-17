//! Actions: what screens receive instead of keys and buttons (rule 6).
//! SPEC section 11.
//!
//! `Input` turns SDL events into presses: keys, controller buttons, the
//! D-pad, the left stick and the triggers. Moves repeat while held, on our
//! own timing (`repeat`). It also remembers which controller was used last,
//! so hint bars can show its symbols (`glyphs`).

pub mod aim;
pub mod glyphs;
pub mod pointing;
pub mod repeat;
pub mod wiimote;

use std::time::Instant;

use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, GamepadType};
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::MouseButton;
use tracing::{debug, info, warn};

use glyphs::{PadKind, SymbolSetting, Symbols};
use pointing::Pointing;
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
    /// Clicks and the wheel. Shows keys, like the keyboard.
    Mouse,
    Pad {
        kind: PadKind,
        name: String,
    },
}

struct Pad {
    /// Held only to keep it open: SDL sends events for open ones only.
    _gamepad: sdl3::gamepad::Gamepad,
    id: u32,
    kind: PadKind,
    name: String,
    /// Its device, as SDL names it: tells which Wii Remote pressed.
    path: Option<String>,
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
    /// Wii Remotes and the mouse.
    pub pointing: Pointing,
}

impl Input {
    pub fn new(sdl: &sdl3::Sdl) -> Input {
        let subsystem = match sdl.gamepad() {
            Ok(subsystem) => {
                add_mappings(&subsystem);
                Some(subsystem)
            }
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
            pointing: {
                let pointing = Pointing::new();
                pointing.look_for_remotes();
                pointing
            },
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
                self.pointing.look_for_remotes();
                None
            }
            Event::JoyDeviceAdded { which, .. } => {
                self.report_unknown(which);
                None
            }
            Event::MouseMotion { x, y, .. } => {
                self.pointing.mouse_moved(x, y);
                None
            }
            Event::Window {
                win_event: sdl3::event::WindowEvent::MouseLeave,
                ..
            } => {
                self.pointing.hide_mouse();
                None
            }
            // Left clicks point; the screen turns them into presses.
            Event::MouseButtonDown {
                mouse_btn, x, y, ..
            } => match mouse_btn {
                MouseButton::Left => {
                    self.last = Device::Mouse;
                    self.pointing.mouse_clicked(x, y);
                    None
                }
                MouseButton::Right => {
                    self.last = Device::Mouse;
                    Some(Press::new(Action::Back))
                }
                _ => None,
            },
            Event::MouseWheel { y, .. } if y != 0.0 => {
                self.last = Device::Mouse;
                Some(Press::new(if y > 0.0 { Action::Up } else { Action::Down }))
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
                self.pointing.hide_mouse();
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
                let action = from_button(button, pad.kind, self.swap_confirm)?;
                let device = Device::Pad {
                    kind: pad.kind,
                    name: pad.name.clone(),
                };
                if !self.echoes.is_new(id, action, now) {
                    return None;
                }
                // A Wii Remote points; others hide the mouse's cursor.
                let pointing_remote = (pad.kind == PadKind::Wii)
                    .then(|| pad.path.clone())
                    .flatten();
                if pad.kind != PadKind::Wii {
                    self.pointing.hide_mouse();
                }
                self.last = device;
                // A on a remote pointing at the window clicks there.
                if action == Action::Confirm
                    && let Some(path) = pointing_remote
                    && self.pointing.remote_clicked(&path)
                {
                    return None;
                }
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
        if kind != PadKind::Wii {
            self.pointing.hide_mouse();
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
            (SymbolSetting::Auto, Device::Keyboard | Device::Mouse) => None,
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
            // The kernel shows a Wii Remote's camera, motion sensors and
            // extensions as devices of their own; we read those ourselves.
            Ok(joystick) if joystick.name().starts_with("Nintendo Wii Remote ") => {
                debug!("Wii Remote part: {}", joystick.name());
            }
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
                let path = gamepad.path();
                self.pads.push(Pad {
                    _gamepad: gamepad,
                    id: which.raw(),
                    kind,
                    name,
                    path,
                    stick: (0.0, 0.0),
                    pointing: None,
                    triggers: [false; 2],
                });
            }
            Err(error) => warn!("could not open a controller: {error}"),
        }
    }
}

/// Button layouts SDL gets wrong. The Wii Remote Plus has the Wii U Pro
/// Controller's product number, so SDL gives it the Pro Controller's
/// layout, where its D-pad does nothing. Through the Linux kernel's Wii
/// driver it has the buttons of the first Wii Remote; `crc:60be` is its
/// name, "Nintendo Wii Remote", so a real Pro Controller keeps its own.
const MAPPINGS: [&str; 1] = [
    "050000007e0500003003000001000000,Nintendo Wii Remote,crc:60be,a:b1,b:b0,back:b4,dpdown:b8,dpleft:b6,dpright:b7,dpup:b5,guide:b2,start:b3,x:b9,y:b10,platform:Linux,",
];

fn add_mappings(subsystem: &sdl3::GamepadSubsystem) {
    for mapping in MAPPINGS {
        if let Err(error) = subsystem.add_mapping(mapping) {
            warn!("a controller layout was refused: {error}");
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
///
/// A Wii Remote has no shoulder buttons: minus and plus (SDL's Back and
/// Start) change tabs, and Home (Guide) pauses.
fn from_button(button: Button, kind: PadKind, swap: bool) -> Option<Action> {
    let (south, east) = if kind.confirm_is_east() ^ swap {
        (Action::Back, Action::Confirm)
    } else {
        (Action::Confirm, Action::Back)
    };
    let wii = kind == PadKind::Wii;
    Some(match button {
        Button::South => south,
        Button::East => east,
        Button::West => Action::Search,
        Button::North => Action::Random,
        Button::Back if wii => Action::PreviousTab,
        Button::Start if wii => Action::NextTab,
        Button::Guide if wii => Action::Pause,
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
        use PadKind::*;
        assert_eq!(
            from_button(Button::South, Xbox, false),
            Some(Action::Confirm)
        );
        assert_eq!(from_button(Button::East, Xbox, false), Some(Action::Back));
        // Nintendo, or the swap setting: A is on the right.
        assert_eq!(
            from_button(Button::East, Nintendo, false),
            Some(Action::Confirm)
        );
        assert_eq!(
            from_button(Button::South, Nintendo, false),
            Some(Action::Back)
        );
        assert_eq!(from_button(Button::East, Xbox, true), Some(Action::Confirm));
        assert_eq!(
            from_button(Button::East, Nintendo, true),
            Some(Action::Back)
        );
        // The others follow the position either way.
        for swap in [false, true] {
            assert_eq!(
                from_button(Button::West, Nintendo, swap),
                Some(Action::Search)
            );
            assert_eq!(from_button(Button::North, Xbox, swap), Some(Action::Random));
        }
    }

    #[test]
    fn the_wii_remote_changes_tabs_with_minus_and_plus() {
        use PadKind::*;
        // The big A button arrives as East, the trigger B as South.
        assert_eq!(from_button(Button::East, Wii, false), Some(Action::Confirm));
        assert_eq!(from_button(Button::South, Wii, false), Some(Action::Back));
        assert_eq!(
            from_button(Button::Back, Wii, false),
            Some(Action::PreviousTab)
        );
        assert_eq!(
            from_button(Button::Start, Wii, false),
            Some(Action::NextTab)
        );
        assert_eq!(from_button(Button::Guide, Wii, false), Some(Action::Pause));
        // Other controllers keep Start as Pause.
        assert_eq!(from_button(Button::Start, Xbox, false), Some(Action::Pause));
        assert_eq!(from_button(Button::Back, Xbox, false), None);
    }
}
