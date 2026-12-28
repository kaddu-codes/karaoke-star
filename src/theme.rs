//! Themes: colours and sizes, loaded from `themes/*.toml`. Rule 7: screen
//! code takes every colour and size from here, never from literals.
//!
//! Both built-in themes are compiled into the program, so a missing or
//! broken file on disk can't stop the app.
//!
//! Pure: text in, `Theme` out.

use serde::Deserialize;

/// A colour with straight (not premultiplied) alpha, each part 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// Reads `#rrggbb` or `#rrggbbaa`.
    pub fn parse(text: &str) -> Option<Rgba> {
        let hex = text.trim().strip_prefix('#')?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.is_ascii() {
            return None;
        }
        let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        let alpha = if hex.len() == 8 { part(6)? } else { 255 };
        Some(Rgba {
            r: f32::from(part(0)?) / 255.0,
            g: f32::from(part(2)?) / 255.0,
            b: f32::from(part(4)?) / 255.0,
            a: f32::from(alpha) / 255.0,
        })
    }

    /// The same colour with its alpha multiplied by `factor`, for fading.
    /// Part of the way to `other`: 0 is this colour, 1 is `other`. Alpha
    /// mixes too. For dimming something solid without making it see-through.
    pub fn mixed(self, other: Rgba, amount: f32) -> Rgba {
        let t = amount.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Rgba {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
            a: mix(self.a, other.a),
        }
    }

    pub fn faded(self, factor: f32) -> Rgba {
        Rgba {
            a: self.a * factor.clamp(0.0, 1.0),
            ..self
        }
    }
}

impl TryFrom<String> for Rgba {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Rgba::parse(&text).ok_or_else(|| format!("{text:?} is not a #rrggbb or #rrggbbaa colour"))
    }
}

/// A colour that may be left empty (`""`) to mean "none".
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(try_from = "String")]
pub struct OptionalRgba(pub Option<Rgba>);

impl TryFrom<String> for OptionalRgba {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.trim().is_empty() {
            return Ok(OptionalRgba(None));
        }
        Rgba::try_from(text).map(|c| OptionalRgba(Some(c)))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    /// The font family for all text. Missing letters (Japanese, Korean and
    /// so on) come from the system's fonts.
    pub font: String,
    pub ui: Ui,
    pub players: Players,
    pub notes: Notes,
    pub lyrics: Lyrics,
    pub stars: Stars,
    pub sparkles: Sparkles,
    pub defaults: Defaults,
    pub sing: Sing,
    pub visualiser: Visualiser,
    pub results: Results,
    pub widgets: Widgets,
    pub songs: Songs,
    pub lineup: Lineup,
    pub pause: Pause,
    pub start: Start,
    // New and optional (the Jukebox theme's): a theme without them looks as
    // before, and a broken one is left out with a log line.
    /// The start screen's title only, if not `font`.
    #[serde(default)]
    pub title_font: Option<String>,
    #[serde(default, deserialize_with = "optional_section")]
    pub rainbow: Option<Rainbow>,
    #[serde(default, deserialize_with = "optional_section")]
    pub frame: Option<Frame>,
    #[serde(default, deserialize_with = "optional_section")]
    pub cabinet: Option<Cabinet>,
    #[serde(default, deserialize_with = "optional_section")]
    pub button_glow: Option<ButtonGlow>,
    /// Vinyl records behind covers and on the start screen. Without them,
    /// no records and every screen as before.
    #[serde(default, deserialize_with = "optional_section")]
    pub records: Option<Records>,
}

/// An optional section: one that won't read is left out, with a log line,
/// rather than failing the whole theme.
fn optional_section<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Option::<toml::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| match value.try_into::<T>() {
        Ok(section) => Some(section),
        Err(error) => {
            tracing::warn!("a theme section is broken and left out: {error}");
            None
        }
    }))
}

/// A gradient through these colours flowing slowly along a shape: the
/// neon frame, the line above bottom bars, the song's progress. Never on
/// notes, trails or lyrics: those colours mean players.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rainbow {
    pub colors: Vec<Rgba>,
    /// Seconds for the colours to flow once round.
    pub seconds_per_loop: f32,
    /// The line above bottom bars and the song's progress are rainbows
    /// too (in place of `ui.bar_top_line` and `sing.progress_fill`).
    #[serde(default)]
    pub bar_top_line: bool,
    #[serde(default)]
    pub progress: bool,
}

/// A neon tube along the left, top and right edges, over everything.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub inset: f32,
    pub width: f32,
    pub radius: f32,
    pub core_width: f32,
    pub core: Rgba,
    pub glow_inner: Rgba,
    pub glow_inner_radius: f32,
    pub glow_outer: Rgba,
    pub glow_outer_radius: f32,
    /// Menus move in by this much: top, right, bottom, left.
    pub content_padding: [f32; 4],
    /// Its opacity while singing, and while anyone hits a golden note.
    pub singing_idle: f32,
    pub singing_golden: f32,
    /// Seconds to fade between the two.
    pub singing_fade: f32,
}

/// The menus' background on `ui.ground`: faint slats and a warm glow from
/// the top and the bottom edge.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cabinet {
    pub glow_top: Rgba,
    pub glow_bottom: Rgba,
    pub slat_width: f32,
    pub slat: Rgba,
    pub slat_line: f32,
}

/// Vinyl records (the Jukebox theme's). Sizes in design units.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Records {
    pub disc: Rgba,
    pub groove: Rgba,
    pub rim: Rgba,
    pub streak: Rgba,
    pub hole: Rgba,
    /// The pale mark on a plain label, so it can be seen to turn.
    pub mark: Rgba,
    pub groove_spacing: f32,
    /// The hole's radius as a part of the record's, the mark's as a part
    /// of the label's.
    pub hole_size: f32,
    pub mark_size: f32,
    /// The label's part of the diameter.
    pub label: f32,
    /// Seconds for one turn.
    pub turn_s: f32,
    /// Seconds to come up to speed or to a stop.
    pub spin_change_s: f32,
    /// A label without a cover, and the ring on it.
    pub plain_label: Rgba,
    pub plain_ring: Rgba,

    /// The start screen: the record's size, centre and label.
    pub start_size: f32,
    pub start_x: f32,
    pub start_y: f32,
    pub start_label: f32,
    /// Seconds the label takes to fade to the next song's cover.
    pub start_fade_s: f32,
    /// The song playing, at the bottom right: its title and artist, right
    /// edges this far in from the right; and "Hold B to quit" this far in
    /// from the left, at the bottom.
    pub start_song_right: f32,
    pub start_song_y: f32,
    pub start_song_size: f32,
    pub start_song_weight: u16,
    pub start_artist_size: f32,
    pub start_artist_weight: u16,
    pub start_artist_color: Rgba,
    pub start_quit_left: f32,

    /// The song list: a record behind each cover, this part of its size,
    /// showing this far on the right; the selected one's slides out this
    /// far in `songs_slide_s`, moving its cover left by `songs_shift`.
    pub songs_behind: f32,
    pub songs_peek: f32,
    pub songs_out: f32,
    pub songs_slide_s: f32,
    pub songs_shift: f32,
    /// The bottom bar's record, half out of the selected cover.
    pub songs_bar_size: f32,

    /// Next to the song's title while singing.
    pub singing_size: f32,
    pub singing_gap: f32,
    /// Behind each avatar on the results.
    pub results_size: f32,
}

/// A glow behind accent buttons.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ButtonGlow {
    pub color: Rgba,
    pub radius: f32,
}

/// The start screen, design `01`. Sizes in design units.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// The picture behind everything, drawn in order. Shapes that touch an
    /// edge of the 1280x720 design reach the edge of the screen.
    pub scene: Vec<SceneShape>,
    /// Over the scene, under the title.
    pub veil: Rgba,
    pub logo_size: f32,
    /// Between the logo and the title.
    pub logo_gap: f32,
    /// How much the logo grows on a song's beat (0.05 is 5%).
    pub logo_beat: f32,
    /// How much the title grows on a song's beat, its glow with it.
    pub title_beat: f32,
    pub title_y: f32,
    pub title_size: f32,
    pub title_weight: u16,
    pub title: Rgba,
    /// Hard shadows under the title, drawn first to last: how far down,
    /// and their colours.
    pub title_shadow_offsets: Vec<f32>,
    pub title_shadows: Vec<Rgba>,
    /// The title on two lines ("Karaoke" over "Star"), and a glow round
    /// it (optional).
    #[serde(default)]
    pub title_two_lines: bool,
    #[serde(default)]
    pub title_glow: OptionalRgba,
    #[serde(default)]
    pub title_glow_size: f32,
    /// Bubbles rising, from these points (optional): each `[x, y,
    /// seconds to rise, seconds of delay, radius]`.
    #[serde(default)]
    pub bubbles: Vec<[f32; 5]>,
    #[serde(default)]
    pub bubble: OptionalRgba,
    pub press_y: f32,
    pub press_size: f32,
    pub press_weight: u16,
    pub press: Rgba,
    /// A box behind "Press Start"; none if empty.
    pub press_fill: OptionalRgba,
    pub press_padding_x: f32,
    pub press_padding_y: f32,
    pub press_radius: f32,
    /// The melody: its band's top, its speed and its step per pitch.
    pub melody_top: f32,
    pub melody_speed: f32,
    /// The same for a song playing behind.
    pub melody_song_speed: f32,
    pub melody_step: f32,
    pub melody_bar: f32,
    pub melody_radius: f32,
    pub melody_outline: f32,
    pub melody_track: Rgba,
    /// The marker that sings it: circles from the outside in, each
    /// `marker_sizes` across in `marker_colors`.
    pub marker_sizes: Vec<f32>,
    pub marker_colors: Vec<Rgba>,
    pub marker_glow: f32,
    pub marker_glow_color: Rgba,
    /// "Title – Artist" of the song playing behind, in the quit style.
    pub song_y: f32,
    pub quit_y: f32,
    pub quit_size: f32,
    pub quit_weight: u16,
    pub quit: Rgba,
}

/// One shape of a start screen scene, in design units.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum SceneShape {
    /// `at`: left, top, width, height.
    Rect { at: [f32; 4], color: Rgba },
    /// `at`: centre x, centre y, radius.
    Circle { at: [f32; 3], color: Rgba },
    /// A filled shape with straight sides that bulge outwards: rays, a
    /// lamp post.
    Polygon { points: Vec<[f32; 2]>, color: Rgba },
    /// Mountains: the area from a line through `points`, left to right,
    /// down to `bottom`.
    Ridge {
        points: Vec<[f32; 2]>,
        bottom: f32,
        color: Rgba,
    },
    /// Lines with round ends, each from `[x0, y0]` to `[x1, y1]`.
    Lines {
        lines: Vec<[f32; 4]>,
        width: f32,
        color: Rgba,
    },
    /// Neon tubes in an arch: a half circle round `centre`, one tube per
    /// radius and colour, with legs down past the bottom edge. Each has a
    /// glow `glow` wider and a thin `core` down its middle. `opacity`
    /// fades it all.
    Arch {
        centre: [f32; 2],
        radii: Vec<f32>,
        colors: Vec<Rgba>,
        width: f32,
        glow: f32,
        core: Rgba,
        core_width: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    /// The inside of an arch of `radius` round `centre`, filled down past
    /// the bottom edge.
    Window {
        centre: [f32; 2],
        radius: f32,
        color: Rgba,
    },
    /// A soft glow: an ellipse round `[x, y]` with radii `[rx, ry]`, its
    /// colour at the middle fading out to nothing at the edge.
    Glow { at: [f32; 4], color: Rgba },
}

fn one() -> f32 {
    1.0
}

/// The pause menu over the singing screen, design `06`, and its "are you
/// sure" dialog. Sizes in design units; colours mostly from `ui`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    /// Over the song, under the panel.
    pub veil: Rgba,
    pub top: f32,
    pub width: f32,
    /// The buttons' column; the controls take the rest.
    pub left_width: f32,
    pub padding_x: f32,
    pub padding_y: f32,
    /// A ring around the panel and the dialog; 0 for none.
    pub outline: f32,
    pub outline_color: Rgba,
    pub title_size: f32,
    pub title_weight: u16,
    pub sub_size: f32,
    pub sub_weight: u16,
    pub sub_gap: f32,
    /// Between the song's line and the first button.
    pub sub_after: f32,
    /// What was lost (a controller, a mic), under the song.
    pub lost: Rgba,
    pub button_height: f32,
    pub button_gap: f32,
    pub button_inset: f32,
    pub button_radius: f32,
    pub button_size: f32,
    pub button_weight: u16,
    /// The segmented controls and the timing stepper.
    pub control_height: f32,
    pub label_size: f32,
    pub label_weight: u16,
    pub label_gap: f32,
    pub group_gap: f32,
    pub slider_height: f32,
    pub stepper_width: f32,
    pub stepper_symbol: f32,
    pub stepper_stroke: f32,
    pub hints_bottom: f32,
    pub ask_top: f32,
    pub ask_width: f32,
    pub ask_padding: f32,
    pub ask_title_size: f32,
    pub ask_title_weight: u16,
    pub ask_text_size: f32,
    pub ask_text_gap: f32,
    pub ask_buttons_gap: f32,
    pub ask_button_height: f32,
    pub ask_button_size: f32,
    pub ask_button_weight: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
/// The players screen, design `04`, and its name dialog.
pub struct Lineup {
    /// Left and right margin.
    pub padding: f32,
    /// The crown of the last winner on their picture, from its top left;
    /// its colours are the results'.
    pub crown_width: f32,
    pub crown_x: f32,
    pub crown_y: f32,
    pub crown_turn: f32,
    pub title_top: f32,
    pub title_size: f32,
    pub title_weight: u16,
    /// The song at the top right.
    pub song_size: f32,
    pub song_weight: u16,
    pub song_sub_size: f32,
    pub song_cover: f32,
    pub song_cover_radius: f32,
    pub header_gap: f32,
    pub cards_top: f32,
    pub card_gap: f32,
    pub card_height: f32,
    pub head_height: f32,
    pub head_size: f32,
    pub head_weight: u16,
    pub head_icon: f32,
    pub head_gap: f32,
    pub head_padding: f32,
    pub mic_size: f32,
    pub mic_weight: u16,
    /// From the card's head.
    pub avatar_top: f32,
    pub avatar_size: f32,
    pub avatar_ring: f32,
    pub avatar_radius: f32,
    /// The picture of a mic sitting out.
    pub out_opacity: f32,
    pub arrow_size: f32,
    pub arrow_radius: f32,
    pub arrow_line: f32,
    /// Arrows and rows.
    pub fill: Rgba,
    pub name_top: f32,
    pub name_size: f32,
    pub name_weight: u16,
    /// "Best here" under the name.
    pub note_size: f32,
    pub note_weight: u16,
    pub rows_top: f32,
    pub row_height: f32,
    pub row_gap: f32,
    pub row_padding: f32,
    pub row_size: f32,
    pub row_weight: u16,
    pub row_value_weight: u16,
    /// The mic's level bar.
    pub level_top: f32,
    pub level_height: f32,
    pub level_track: Rgba,
    /// An empty slot's dashed outline.
    pub empty_border: Rgba,
    pub empty_line: f32,
    pub empty_dash: f32,
    pub empty_icon: f32,
    pub empty_tag_size: f32,
    pub empty_size: f32,
    pub empty_gap: f32,
    pub footer_height: f32,
    /// The buttons, from the footer's top.
    pub footer_top: f32,
    pub button_height: f32,
    pub back_size: f32,
    pub back_weight: u16,
    pub back_padding: f32,
    pub start_size: f32,
    pub start_weight: u16,
    pub start_padding: f32,
    /// Start swells this much on the preview's beat.
    pub start_beat_grow: f32,
    pub count_size: f32,
    pub count_weight: u16,
    /// The hint row's middle, from the bottom.
    pub hints_mid: f32,
    /// Over the screen behind the name dialog.
    pub dim: Rgba,
    pub dialog_width: f32,
    pub dialog_padding: f32,
    pub dialog_title_size: f32,
    pub dialog_help_size: f32,
    pub field_height: f32,
    pub field_size: f32,
    pub field_gap: f32,
    pub caret_width: f32,
    /// Keys per row in the name dialog.
    pub keyboard_columns: u32,
    /// "That name is taken".
    pub problem: Rgba,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    pub ground: Rgba,
    pub card: Rgba,
    pub drawer: Rgba,
    pub bar: Rgba,
    pub well: Rgba,
    pub chip: Rgba,
    pub text: Rgba,
    pub text_soft: Rgba,
    pub text_off: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub rule: Rgba,
    pub card_radius: f32,
    pub button_radius: f32,
    pub key_radius: f32,
    pub avatar_shape: String,
    pub bar_top_line: OptionalRgba,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Players {
    /// By slot: P1 red, P2 blue, P3 green, P4 purple (rule 8).
    pub colors: [Rgba; 4],
    /// A lighter tint of each, for text such as the live score.
    pub label: [Rgba; 4],
    pub on_color: Rgba,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notes {
    /// A bar's height when a semitone is `sing.semitone`, and the least it
    /// shrinks to in a song with a wide range.
    pub bar_height: f32,
    pub min_bar_height: f32,
    pub bar_radius: f32,
    pub outline: f32,
    pub track: Rgba,
    pub edge: Rgba,
    pub gold: Rgba,
    pub gold_track: Rgba,
    pub glow_radius: f32,
    pub lane_background: Rgba,
    /// Over the lane only when a video, picture or the visualiser is
    /// behind it, and how far its edges fade out.
    pub lane_shade: Rgba,
    pub lane_shade_edge: f32,
    pub pitch_line: Rgba,
    pub phrase_line: Rgba,
    pub now_line: Rgba,
    pub now_line_width: f32,
    pub marker_size: f32,
    /// The marker's own colour; its glow is the player's.
    pub marker: Rgba,
    /// A ring of `marker` this wide around a marker in the player's
    /// colour; 0 for a plain marker.
    pub marker_ring: f32,
    pub marker_glow: f32,
    /// Sung blocks off the note are the player colour at this opacity.
    pub off_note_opacity: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lyrics {
    pub size: f32,
    pub next_size: f32,
    pub weight: u16,
    pub active_lift: f32,
    /// "player": sung syllables take the singer's colour.
    pub sung: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stars {
    pub empty: Rgba,
    pub easy: Rgba,
    pub medium: Rgba,
    pub hard: Rgba,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sparkles {
    pub shape: String,
    pub min_size: f32,
    pub max_size: f32,
    pub colors: Vec<Rgba>,
    pub glow: Rgba,
    pub glow_radius: f32,
}

/// The results screen, design `07`. Sizes in design units.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Results {
    /// Behind the cards (optional).
    #[serde(default)]
    pub scene: Vec<SceneShape>,
    pub title_y: f32,
    pub title_size: f32,
    /// The title while the note list is open.
    pub title_small: f32,
    pub title_weight: u16,
    pub sub_size: f32,
    pub sub_weight: u16,
    pub cards_top: f32,
    /// Cards top while the note list is open: the title is smaller.
    pub cards_top_small: f32,
    pub card_width: f32,
    pub card_gap: f32,
    pub card_margin: f32,
    pub head_height: f32,
    pub head_size: f32,
    pub head_weight: u16,
    pub head_icon: f32,
    pub head_padding: f32,
    pub head_gap: f32,
    pub level_size: f32,
    pub level_weight: u16,
    pub avatar_top: f32,
    pub avatar_size: f32,
    pub avatar_ring: f32,
    pub avatar_radius: f32,
    pub avatar_mark: f32,
    pub name_top: f32,
    pub name_size: f32,
    pub name_weight: u16,
    pub score_size: f32,
    pub score_weight: u16,
    pub stars_top: f32,
    /// The glow round a star as it fills and pops.
    pub star_flash: f32,
    pub star_size: f32,
    pub star_gap: f32,
    pub highlight_top: f32,
    pub highlight_size: f32,
    pub highlight_weight: u16,
    pub card_bottom: f32,
    pub row_height: f32,
    pub row_size: f32,
    pub row_hit_size: f32,
    pub row_weight: u16,
    pub list_padding: f32,
    pub list_top: f32,
    pub row_gap: f32,
    pub footer_height: f32,
    pub button_height: f32,
    pub button_size: f32,
    pub button_weight: u16,
    pub button_padding: f32,
    pub button_gap: f32,
    pub primary_size: f32,
    pub primary_weight: u16,
    pub primary_padding: f32,
    pub crown_width: f32,
    /// Where the crown sits, from the avatar's top left.
    pub crown_x: f32,
    pub crown_y: f32,
    /// How far above its place it starts falling.
    pub crown_drop: f32,
    /// Its tilt, in degrees.
    pub crown_turn: f32,
    pub crown: Rgba,
    pub crown_band: Rgba,
    pub crown_glow: f32,
    pub crown_glow_color: Rgba,
    /// Where the crown's sparkles start, from the avatar's top.
    pub crown_spark_y: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub video_dim: u8,
    pub syllables_on_notes: bool,
    /// "Text and bars: Large" makes lyrics and note bars this much bigger.
    pub large_scale: f32,
    /// The syllables on note bars, the least they shrink to in fast
    /// passages, and the edge around their letters.
    pub syllable_size: f32,
    pub syllable_min_size: f32,
    pub syllable_weight: u16,
    pub syllable: Rgba,
    pub syllable_edge: Rgba,
    pub syllable_edge_width: f32,
}

/// The visualiser behind the notes of songs without a video.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visualiser {
    /// Its light flows from one to the next and round again.
    pub colors: [Rgba; 3],
    /// Behind the light: dark, as light is added to it.
    pub ground: Rgba,
    /// 1 is normal.
    pub brightness: f32,
}

/// The singing screen's layout. Positions are in pixels on the 1280x720
/// design, from the top left.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sing {
    pub background: Rgba,
    /// Drawn on the plain background, without a video or picture
    /// (optional).
    #[serde(default)]
    pub scene: Vec<SceneShape>,
    pub title: Rgba,
    pub title_x: f32,
    pub title_y: f32,
    pub title_size: f32,
    pub title_weight: u16,
    pub label_x: f32,
    pub label_above: f32,
    pub label_size: f32,
    pub label_weight: u16,
    /// The live score beside a singer's name.
    pub score_weight: u16,
    /// Space between a name and its score.
    pub label_gap: f32,
    pub lane_top: f32,
    pub lane_bottom: f32,
    pub lane_gap: f32,
    /// One semitone's height when the song's range fits at this size, and
    /// the most it can be.
    pub semitone: f32,
    /// The least a semitone may shrink to so a wide song still fits.
    pub min_semitone: f32,
    pub pitch_line_every: i32,
    pub note_gap: f32,
    pub hatch_spacing: f32,
    pub who_y: f32,
    pub who_size: f32,
    pub who_weight: u16,
    pub line_y: f32,
    pub line_height: f32,
    pub next_y: f32,
    pub next_line_height: f32,
    pub next_weight: u16,
    pub lyrics_margin: f32,
    pub countdown_size: f32,
    pub progress_height: f32,
    pub progress_track: Rgba,
    pub progress_fill: Rgba,
    /// Laid over a video or picture so notes and lyrics stay readable. How
    /// strongly is `defaults.video_dim`.
    pub dim: Rgba,
    /// Blur radius for a cover shown as the background picture.
    pub cover_blur: f32,
    pub notice_size: f32,
    pub notice: Rgba,
    /// The song's title at the top right instead of the left.
    pub title_right: bool,
    /// A hard shadow under the title and lyrics, this far down; none if
    /// empty.
    pub shadow: OptionalRgba,
    pub shadow_offset: f32,
    /// A line in the lane's colour along each lane's top; 0 for none.
    pub lane_rule: f32,
    /// Names and scores on a tag in the player's colour sitting on the
    /// lane, this tall; 0 for plain text in `players.label`.
    pub tag_height: f32,
    pub tag_padding: f32,
    pub tag_radius: f32,
    pub score_size: f32,
    /// Who sings, on a tag in the part's colour; 0 for plain text.
    pub who_tag_height: f32,
    pub who_tag_padding: f32,
    /// "Perfect!" after a perfect line, this big, at `perfect_x`; 0 for
    /// none.
    pub perfect_size: f32,
    pub perfect_x: f32,
    /// The last winner's crown before their name.
    pub crown_width: f32,
    pub crown_gap: f32,
}

/// Shared widgets (`ui/`): buttons, segmented controls, sliders, switches,
/// side navigation, rows and the hint bar. Design `08`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widgets {
    /// Seconds a new screen takes to slide and fade in.
    pub screen_fade: f32,
    /// How far a new screen slides in from, in design units.
    pub screen_slide: f32,
    /// Seconds a focus ring takes to glide to its new place (most of it).
    pub motion_glide: f32,
    /// Seconds a panel, dialog or menu takes to come in.
    pub motion_in: f32,
    /// How far it comes in from, in design units.
    pub motion_distance: f32,
    /// How far a small change (a new song's details) rises from.
    pub motion_small: f32,
    /// The settings' live preview, right of the rows.
    pub preview_gap: f32,
    pub preview_top: f32,
    pub preview_width: f32,
    pub preview_radius: f32,
    pub preview_outline: f32,
    pub preview_label_gap: f32,
    /// Microphones: the level meter under a mic's name, and the mark
    /// for how loud a voice must be.
    pub meter_width: f32,
    pub meter_height: f32,
    pub meter_gap: f32,
    pub meter_track: Rgba,
    pub meter_mark: Rgba,
    pub meter_mark_width: f32,
    /// Microphones: each mic's rows on a card with a stripe of its
    /// player colour, `group_padding` out from the rows' sides, with a gap
    /// of `group_margin` under it.
    pub group_padding: f32,
    pub group_margin: f32,
    pub group_stripe: f32,
    pub group_radius: f32,
    /// Profiles: the chosen profile's picture, right of the rows.
    pub portrait_size: f32,
    pub portrait_radius: f32,
    /// Profiles › Picture: the grid of pictures to pick from, `picker_rows`
    /// rows of `picker_columns` shown at once.
    pub picker_columns: u32,
    pub picker_rows: u32,
    pub picker_tile: f32,
    pub picker_gap: f32,
    pub picker_radius: f32,
    pub title_size: f32,
    pub title_weight: u16,
    pub heading_size: f32,
    pub heading_weight: u16,
    pub nav_width: f32,
    pub nav_padding: f32,
    pub nav_top: f32,
    pub nav_item_height: f32,
    pub nav_item_gap: f32,
    pub nav_inset: f32,
    pub nav_size: f32,
    pub nav_weight: u16,
    pub nav_radius: f32,
    pub content_padding: f32,
    pub content_top: f32,
    pub rows_top: f32,
    pub row_width: f32,
    pub row_height: f32,
    pub row_gap: f32,
    pub row_title_size: f32,
    pub row_title_weight: u16,
    pub row_help_size: f32,
    pub row_help_weight: u16,
    pub control_height: f32,
    pub control_radius: f32,
    pub control_size: f32,
    pub control_weight: u16,
    pub control_padding: f32,
    pub segment_width: f32,
    pub segment_padding: f32,
    pub segment_gap: f32,
    pub segment_radius: f32,
    pub switch_width: f32,
    pub switch_height: f32,
    pub switch_knob: f32,
    pub switch_off: Rgba,
    pub switch_knob_off: Rgba,
    pub slider_track: f32,
    pub slider_knob: f32,
    pub value_width: f32,
    pub value_gap: f32,
    pub primary_height: f32,
    pub primary_padding: f32,
    pub primary_size: f32,
    pub primary_weight: u16,
    pub focus: Rgba,
    pub focus_width: f32,
    pub focus_offset: f32,
    pub bar_height: f32,
    pub bar_padding: f32,
    pub bar_line: f32,
    pub hint_gap: f32,
    pub hint_inner_gap: f32,
    pub hint_size: f32,
    pub hint_weight: u16,
    pub key: Rgba,
    pub key_text: Rgba,
    pub key_height: f32,
    pub key_padding: f32,
    pub key_size: f32,
    pub key_weight: u16,
    /// Symbols drawn as shapes in a key cap (PlayStation's ✕ ○ □ △):
    /// how big, and their lines.
    pub key_icon_size: f32,
    pub key_icon_line: f32,
    /// The pointers' arrows (SPEC section 11, Pointing): how tall, and the
    /// edge around them. A Wii Remote's is its player's colour, the
    /// mouse's `ui.text`.
    pub pointer_size: f32,
    pub pointer_edge: Rgba,
    pub pointer_edge_width: f32,
    pub pointer_radius: f32,
    /// How deep the bands at a long list's top and bottom are, in which a
    /// Wii Remote's pointer scrolls it.
    pub edge_scroll_band: f32,
    /// The Wii Remote setup screen: the camera's view, the bar's lights in
    /// it, and the targets to point at.
    pub setup_camera_width: f32,
    pub setup_dot_size: f32,
    pub setup_target_size: f32,
}

/// The song list. Designs `02` and `03`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Songs {
    /// The settings button at the top right: its side.
    pub settings_button: f32,
    /// How much Sing grows on the beat (0.06 is 6%).
    pub beat_grow: f32,
    /// How much further out the selection ring goes on the beat, and how
    /// much more it glows.
    pub ring_beat_grow: f32,
    pub ring_beat_glow: f32,
    /// Left and right edge.
    pub padding: f32,
    pub header_top: f32,
    pub header_height: f32,
    pub header_gap: f32,
    pub title_size: f32,
    pub title_weight: u16,
    /// The most the search field grows to.
    pub search_width: f32,
    pub search_size: f32,
    pub search_fill: Rgba,
    /// A line inside the search field, if any.
    pub search_ring: OptionalRgba,
    pub search_ring_width: f32,
    /// Search field, chips and small buttons.
    pub pill_radius: f32,
    /// "Clear" in the search field.
    pub small_size: f32,
    /// The on-screen keyboard button.
    pub keys_button_width: f32,
    pub keys_button_height: f32,
    pub keys_button_fill: Rgba,
    pub chip_height: f32,
    pub chip_padding: f32,
    pub chip_gap: f32,
    pub chip_size: f32,
    pub chip_weight: u16,
    pub chip_fill: Rgba,
    pub chip_on: Rgba,
    pub chip_on_text: Rgba,
    pub count_size: f32,
    /// Where the grid starts, from the top.
    pub grid_top: f32,
    /// Room between the grid and the letter strip.
    pub grid_right: f32,
    /// The sticky letter column.
    pub letter_width: f32,
    pub letter_gap: f32,
    pub letter_size: f32,
    /// "Title", "Artist" while searching.
    pub group_size: f32,
    pub letter_weight: u16,
    pub letter: Rgba,
    /// Covers are at least this wide; columns fill the row.
    pub min_cover: f32,
    pub column_gap: f32,
    pub row_gap: f32,
    pub section_gap: f32,
    pub cover_radius: f32,
    /// A solid shadow under each cover, if any.
    pub cover_shadow: OptionalRgba,
    pub cover_shadow_y: f32,
    /// Tiles for songs without a cover, picked by the song.
    pub placeholders: Vec<Rgba>,
    /// The big first letter on a tile.
    pub placeholder_text: Rgba,
    pub placeholder_size: f32,
    /// Around the selected cover.
    pub ring: Rgba,
    pub ring_gap: f32,
    pub ring_width: f32,
    pub ring_glow: f32,
    pub ring_glow_color: Rgba,
    /// From the cover to its title.
    pub item_top: f32,
    pub item_title_size: f32,
    pub item_title_height: f32,
    pub item_title_weight: u16,
    /// The selected song's title.
    pub item_selected: Rgba,
    pub item_artist_size: f32,
    pub item_artist_height: f32,
    pub item_weight: u16,
    pub duet_size: f32,
    pub duet_weight: u16,
    pub duet_fill: Rgba,
    pub duet_text: Rgba,
    pub duet_inset: f32,
    pub duet_padding: f32,
    pub duet_height: f32,
    pub duet_radius: f32,
    /// The A to Z strip on the right.
    pub strip_width: f32,
    pub strip_size: f32,
    pub strip_weight: u16,
    /// The on-screen keyboard.
    pub keyboard_width: f32,
    pub keyboard_columns: u32,
    pub key_height: f32,
    pub key_gap: f32,
    pub key_radius: f32,
    pub key_size: f32,
    /// Space and Delete.
    pub key_wide_size: f32,
    pub key_weight: u16,
    pub key_fill: Rgba,
    /// The selected cover, large and soft, behind everything.
    pub backdrop_opacity: f32,
    /// Over that cover.
    pub backdrop_dim: Rgba,
    pub footer: Rgba,
    /// The selected song's row, above the hints.
    pub footer_height: f32,
    pub footer_cover: f32,
    pub footer_cover_radius: f32,
    pub footer_gap: f32,
    pub footer_title_size: f32,
    pub footer_title_weight: u16,
    pub footer_artist_size: f32,
    pub footer_meta_size: f32,
    pub footer_score_size: f32,
    /// The hint row under it.
    pub hints_height: f32,
    /// Surprise me and Sing.
    pub button_height: f32,
    pub button_gap: f32,
    pub surprise_padding: f32,
    pub surprise_size: f32,
    pub surprise_weight: u16,
    pub sing_padding: f32,
    pub sing_size: f32,
    pub sing_weight: u16,
    /// "No songs match" and "Looking for songs".
    pub empty_size: f32,
    /// How fast the grid catches up with the selection, per second.
    pub scroll_speed: f32,
    /// The best result's stars under a cover's artist, and in the footer.
    pub item_stars_height: f32,
    pub item_star_size: f32,
    pub item_star_gap: f32,
    pub footer_star_size: f32,
    pub footer_star_gap: f32,
    /// The search and keyboard icons.
    pub icon_size: f32,
    pub icon_line: f32,
    /// The text cursor in the search field.
    pub caret_width: f32,
}

const CLEAN: &str = include_str!("../themes/clean.toml");
const ARCADE: &str = include_str!("../themes/arcade.toml");
const JUKEBOX: &str = include_str!("../themes/jukebox.toml");

impl Theme {
    pub fn parse(text: &str) -> Result<Theme, toml::de::Error> {
        toml::from_str(text)
    }

    /// The Clean theme, built into the program.
    pub fn clean() -> Theme {
        // The built-in file is checked by the tests below, so this can only
        // fail if those tests fail.
        Theme::parse(CLEAN).unwrap_or_else(|e| panic!("built-in Clean theme is broken: {e}"))
    }

    /// "Text and bars: Large": lyrics, names and note bars grow by the
    /// theme's `large_scale`; the next line moves down to make room.
    pub fn with_large_text(mut self) -> Theme {
        let k = self.defaults.large_scale.max(1.0);
        self.lyrics.size *= k;
        self.lyrics.next_size *= k;
        self.lyrics.active_lift *= k;
        let sing = &mut self.sing;
        sing.next_y += sing.line_height * (k - 1.0);
        sing.line_height *= k;
        sing.next_line_height *= k;
        sing.label_size *= k;
        sing.label_above *= k;
        sing.score_size *= k;
        sing.tag_height *= k;
        sing.tag_padding *= k;
        sing.who_tag_height *= k;
        sing.perfect_size *= k;
        sing.crown_width *= k;
        self.notes.marker_ring *= k;
        self.notes.bar_height *= k;
        self.notes.min_bar_height *= k;
        self.notes.bar_radius *= k;
        self.notes.marker_size *= k;
        self.defaults.syllable_size *= k;
        self.defaults.syllable_min_size *= k;
        self
    }

    /// The Arcade theme, built into the program.
    pub fn arcade() -> Theme {
        // Checked by the tests below, as for `clean`.
        Theme::parse(ARCADE).unwrap_or_else(|e| panic!("built-in Arcade theme is broken: {e}"))
    }

    /// The Jukebox theme, built into the program.
    pub fn jukebox() -> Theme {
        // Checked by the tests below, as for `clean`.
        Theme::parse(JUKEBOX).unwrap_or_else(|e| panic!("built-in Jukebox theme is broken: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        let c = Rgba::parse("#ff8000").expect("valid");
        assert_eq!((c.r, c.g, c.a), (1.0, 128.0 / 255.0, 1.0));
        let c = Rgba::parse("#ffffff33").expect("valid");
        assert!((c.a - 0.2).abs() < 1e-6);
        assert_eq!(Rgba::parse("ffffff"), None);
        assert_eq!(Rgba::parse("#fff"), None);
        assert_eq!(Rgba::parse("#gggggg"), None);
        assert_eq!(Rgba::parse("#ffé000"), None);
    }

    #[test]
    fn built_in_themes_load() {
        let clean = Theme::parse(CLEAN).expect("clean.toml");
        assert_eq!(clean.name, "Clean");
        assert_eq!(clean.ui.bar_top_line, OptionalRgba(None));
        let arcade = Theme::parse(ARCADE).expect("arcade.toml");
        assert_eq!(arcade.name, "Arcade");
        assert!(arcade.ui.bar_top_line.0.is_some());
        assert!(clean.frame.is_none() && arcade.frame.is_none() && arcade.rainbow.is_none());
        let jukebox = Theme::parse(JUKEBOX).expect("jukebox.toml");
        assert_eq!(jukebox.name, "Jukebox");
        assert!(jukebox.frame.is_some() && jukebox.cabinet.is_some());
        assert!(
            jukebox
                .rainbow
                .as_ref()
                .is_some_and(|r| r.colors.len() == 7)
        );
    }

    #[test]
    fn a_broken_optional_section_is_left_out() {
        let broken = JUKEBOX.replace("slat_width = 64", "slat_width = \"wide\"");
        let theme = Theme::parse(&broken).expect("the rest still loads");
        assert!(theme.cabinet.is_none());
        assert!(theme.frame.is_some());
    }

    #[test]
    fn mistakes_are_reported() {
        let broken = CLEAN.replace("ground = \"#101c2a\"", "ground = \"blue\"");
        let error = Theme::parse(&broken).expect_err("bad colour");
        assert!(error.to_string().contains("blue"), "{error}");
        let typo = CLEAN.replace("bar_height", "bar_hieght");
        assert!(Theme::parse(&typo).is_err());
    }
}
