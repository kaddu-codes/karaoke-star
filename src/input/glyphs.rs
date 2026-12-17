//! What the hint bar shows for each button: controller symbols or keys.
//! SPEC section 11. Pure.

use super::Action;

/// Families of controllers, by the symbols printed on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadKind {
    Xbox,
    PlayStation,
    Nintendo,
    Steam,
    /// The Wii Remote: A, B, 1, 2, minus, plus and Home.
    Wii,
}

impl PadKind {
    /// From the name SDL gives a controller, for those its type doesn't
    /// cover: Steam's own hardware reports itself as an Xbox pad, and
    /// Wii controllers as a standard one, though SDL puts their A on the
    /// right like other Nintendo pads.
    pub fn from_name(name: &str, reported: PadKind) -> PadKind {
        let name = name.to_lowercase();
        if name.contains("steam deck") || name.contains("steam controller") {
            PadKind::Steam
        } else if name.contains("wii remote") && !name.contains("pro controller") {
            PadKind::Wii
        } else if name.contains("wii") {
            PadKind::Nintendo
        } else {
            reported
        }
    }

    /// Nintendo prints A on the right button, where others have B. Confirm
    /// and Back follow the print (SPEC section 11).
    pub fn confirm_is_east(self) -> bool {
        matches!(self, PadKind::Nintendo | PadKind::Wii)
    }
}

/// The "controller symbols" setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SymbolSetting {
    /// Follow the controller used last, or show keys after the keyboard.
    #[default]
    Auto,
    Fixed(PadKind),
}

/// Everything the symbols depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbols {
    /// `None`: keyboard keys.
    pub pad: Option<PadKind>,
    /// The "swap A and B" setting: Confirm is on the other button.
    pub swap: bool,
}

/// One entry in a hint bar: one action, or a pair that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Action(Action),
    /// Previous and next tab.
    Tabs,
    /// Previous and next letter.
    Letters,
    /// Left and right, for adjusting.
    LeftRight,
    /// Up and down.
    UpDown,
}

/// Symbols drawn as shapes, not text: the fonts don't have them, and a
/// system font's look wouldn't match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// PlayStation's face buttons.
    Cross,
    Circle,
    Square,
    Triangle,
    /// The Xbox and Steam menu button: three lines.
    Menu,
    Up,
    Down,
    Left,
    Right,
    /// Two arrows side by side, for adjusting and for moving up and down.
    LeftRight,
    UpDown,
    /// The keyboard's Delete: a key with a cross.
    Erase,
    /// A music note, before a song's name (not in a key cap).
    Note,
}

impl Icon {
    /// Two symbols wide, not one.
    pub fn is_wide(self) -> bool {
        matches!(self, Icon::LeftRight | Icon::UpDown | Icon::Erase)
    }
}

/// The icon a key cap's text stands for, if it is one.
pub fn icon(text: &str) -> Option<Icon> {
    match text {
        "✕" => Some(Icon::Cross),
        "○" => Some(Icon::Circle),
        "□" => Some(Icon::Square),
        "△" => Some(Icon::Triangle),
        "☰" => Some(Icon::Menu),
        "↑" => Some(Icon::Up),
        "↓" => Some(Icon::Down),
        "←" => Some(Icon::Left),
        "→" => Some(Icon::Right),
        "← →" => Some(Icon::LeftRight),
        "↑ ↓" => Some(Icon::UpDown),
        "⌫" => Some(Icon::Erase),
        _ => None,
    }
}

/// The text inside a hint's key cap. Empty: the controller has no button
/// for it (a bare Wii Remote has no triggers), and the hint is left out.
pub fn glyph(glyph: Glyph, symbols: Symbols) -> &'static str {
    let Some(pad) = symbols.pad else {
        return key(glyph);
    };
    let action = match glyph {
        Glyph::Action(Action::Confirm) if symbols.swap => Action::Back,
        Glyph::Action(Action::Back) if symbols.swap => Action::Confirm,
        Glyph::Action(action) => action,
        Glyph::Tabs => {
            return match pad {
                PadKind::Xbox => "LB RB",
                PadKind::PlayStation | PadKind::Steam => "L1 R1",
                PadKind::Nintendo => "L R",
                PadKind::Wii => "− +",
            };
        }
        Glyph::Letters => {
            return match pad {
                PadKind::Xbox => "LT RT",
                PadKind::PlayStation | PadKind::Steam => "L2 R2",
                PadKind::Nintendo => "ZL ZR",
                PadKind::Wii => "",
            };
        }
        Glyph::LeftRight => return "← →",
        Glyph::UpDown => return "↑ ↓",
    };
    use PadKind::*;
    match (action, pad) {
        (Action::Confirm, PlayStation) => "✕",
        (Action::Confirm, _) => "A",
        (Action::Back, PlayStation) => "○",
        (Action::Back, _) => "B",
        (Action::Search, PlayStation) => "□",
        (Action::Search, Nintendo) => "Y",
        (Action::Search, Wii) => "1",
        (Action::Search, _) => "X",
        (Action::Random, PlayStation) => "△",
        (Action::Random, Nintendo) => "X",
        (Action::Random, Wii) => "2",
        (Action::Random, _) => "Y",
        (Action::PreviousTab, Xbox) => "LB",
        (Action::NextTab, Xbox) => "RB",
        (Action::PreviousTab, Nintendo) => "L",
        (Action::NextTab, Nintendo) => "R",
        (Action::PreviousTab, Wii) => "−",
        (Action::NextTab, Wii) => "+",
        (Action::PreviousTab, _) => "L1",
        (Action::NextTab, _) => "R1",
        (Action::PreviousLetter, Xbox) => "LT",
        (Action::NextLetter, Xbox) => "RT",
        (Action::PreviousLetter, Nintendo) => "ZL",
        (Action::NextLetter, Nintendo) => "ZR",
        (Action::PreviousLetter | Action::NextLetter, Wii) => "",
        (Action::PreviousLetter, _) => "L2",
        (Action::NextLetter, _) => "R2",
        // Three lines on the Menu button since the Xbox One.
        (Action::Pause, Xbox) => "☰",
        (Action::Pause, PlayStation) => "Options",
        (Action::Pause, Nintendo) => "+",
        (Action::Pause, Steam) => "☰",
        (Action::Pause, Wii) => "Home",
        (Action::Up, _) => "↑",
        (Action::Down, _) => "↓",
        (Action::Left, _) => "←",
        (Action::Right, _) => "→",
        (Action::Background, _) => "V",
        (Action::Erase, _) => "⌫",
    }
}

fn key(glyph: Glyph) -> &'static str {
    match glyph {
        Glyph::Tabs => "PgUp PgDn",
        Glyph::Letters => "Ctrl PgUp PgDn",
        Glyph::LeftRight => "← →",
        Glyph::UpDown => "↑ ↓",
        Glyph::Action(action) => match action {
            Action::Confirm => "Enter",
            Action::Back => "Esc",
            Action::Search => "/",
            Action::Random => "F5",
            Action::PreviousTab => "PgUp",
            Action::NextTab => "PgDn",
            Action::PreviousLetter => "Ctrl PgUp",
            Action::NextLetter => "Ctrl PgDn",
            Action::Pause => "F10",
            Action::Up => "↑",
            Action::Down => "↓",
            Action::Left => "←",
            Action::Right => "→",
            Action::Background => "V",
            Action::Erase => "⌫",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(kind: PadKind) -> Symbols {
        Symbols {
            pad: Some(kind),
            swap: false,
        }
    }

    #[test]
    fn the_spec_table() {
        let confirm = Glyph::Action(Action::Confirm);
        let back = Glyph::Action(Action::Back);
        let search = Glyph::Action(Action::Search);
        let random = Glyph::Action(Action::Random);
        let pause = Glyph::Action(Action::Pause);
        let rows = [
            (PadKind::Xbox, ["A", "B", "X", "Y", "LB RB", "LT RT", "☰"]),
            (
                PadKind::PlayStation,
                ["✕", "○", "□", "△", "L1 R1", "L2 R2", "Options"],
            ),
            (PadKind::Nintendo, ["A", "B", "Y", "X", "L R", "ZL ZR", "+"]),
            (PadKind::Steam, ["A", "B", "X", "Y", "L1 R1", "L2 R2", "☰"]),
        ];
        for (kind, want) in rows {
            let got = [
                confirm,
                back,
                search,
                random,
                Glyph::Tabs,
                Glyph::Letters,
                pause,
            ]
            .map(|g| glyph(g, pad(kind)));
            assert_eq!(got, want, "{kind:?}");
        }
        let keys = Symbols {
            pad: None,
            swap: false,
        };
        assert_eq!(glyph(confirm, keys), "Enter");
        assert_eq!(glyph(Glyph::Tabs, keys), "PgUp PgDn");
    }

    #[test]
    fn playstation_and_steam_symbols_are_drawn_as_icons() {
        let face = [
            (Action::Confirm, Icon::Cross),
            (Action::Back, Icon::Circle),
            (Action::Search, Icon::Square),
            (Action::Random, Icon::Triangle),
        ];
        for (action, want) in face {
            let text = glyph(Glyph::Action(action), pad(PadKind::PlayStation));
            assert_eq!(icon(text), Some(want), "{action:?}");
        }
        for kind in [PadKind::Xbox, PadKind::Steam] {
            let menu = glyph(Glyph::Action(Action::Pause), pad(kind));
            assert_eq!(icon(menu), Some(Icon::Menu), "{kind:?}");
        }
        // Arrows and Delete, on the keyboard and on every controller.
        let keys = Symbols {
            pad: None,
            swap: false,
        };
        for symbols in [keys, pad(PadKind::Xbox), pad(PadKind::Nintendo)] {
            let shown = |g| icon(glyph(g, symbols));
            assert_eq!(shown(Glyph::LeftRight), Some(Icon::LeftRight));
            assert_eq!(shown(Glyph::UpDown), Some(Icon::UpDown));
            assert_eq!(shown(Glyph::Action(Action::Up)), Some(Icon::Up));
            assert_eq!(shown(Glyph::Action(Action::Down)), Some(Icon::Down));
            assert_eq!(shown(Glyph::Action(Action::Left)), Some(Icon::Left));
            assert_eq!(shown(Glyph::Action(Action::Right)), Some(Icon::Right));
            assert_eq!(shown(Glyph::Action(Action::Erase)), Some(Icon::Erase));
        }
        // Letters stay text.
        assert_eq!(
            icon(glyph(Glyph::Action(Action::Confirm), pad(PadKind::Xbox))),
            None
        );
        assert_eq!(icon("Options"), None);
    }

    #[test]
    fn swapping_a_and_b_swaps_their_symbols() {
        let swapped = Symbols {
            pad: Some(PadKind::Xbox),
            swap: true,
        };
        assert_eq!(glyph(Glyph::Action(Action::Confirm), swapped), "B");
        assert_eq!(glyph(Glyph::Action(Action::Back), swapped), "A");
        // Keys don't swap: Enter is always Confirm.
        let keys = Symbols {
            pad: None,
            swap: true,
        };
        assert_eq!(glyph(Glyph::Action(Action::Confirm), keys), "Enter");
    }

    #[test]
    fn steam_hardware_is_known_by_its_name() {
        assert_eq!(
            PadKind::from_name("Steam Deck", PadKind::Xbox),
            PadKind::Steam
        );
        assert_eq!(
            PadKind::from_name("Xbox Series X Controller", PadKind::Xbox),
            PadKind::Xbox
        );
        // Steam's virtual pad copies some other controller: keep its type.
        assert_eq!(
            PadKind::from_name("Steam Virtual Gamepad", PadKind::PlayStation),
            PadKind::PlayStation
        );
    }

    #[test]
    fn wii_controllers_are_known_by_name() {
        assert_eq!(
            PadKind::from_name("Nintendo Wii Remote", PadKind::Xbox),
            PadKind::Wii
        );
        assert_eq!(
            PadKind::from_name("Nintendo Wii U Pro Controller", PadKind::Xbox),
            PadKind::Nintendo
        );
        // The Linux kernel's name for one.
        assert_eq!(
            PadKind::from_name("Nintendo Wii Remote Pro Controller", PadKind::Xbox),
            PadKind::Nintendo
        );
        assert!(PadKind::Wii.confirm_is_east());
    }

    #[test]
    fn the_wii_remote_shows_its_own_buttons() {
        let wii = Symbols {
            pad: Some(PadKind::Wii),
            swap: false,
        };
        assert_eq!(glyph(Glyph::Action(Action::Search), wii), "1");
        assert_eq!(glyph(Glyph::Action(Action::Random), wii), "2");
        assert_eq!(glyph(Glyph::Tabs, wii), "− +");
        assert_eq!(glyph(Glyph::Action(Action::Pause), wii), "Home");
        // No triggers: the hint is left out.
        assert_eq!(glyph(Glyph::Letters, wii), "");
    }
}
