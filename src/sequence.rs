//! Macro sequences: recorded events, the `.mac` file format, and parsing.
//!
//! This module is std-only so recording playback data and the file format can
//! be unit-tested on any host (`cargo test` off Windows compiles it too). The
//! Win32 hook callbacks and `SendInput` replay live in `windows_app`.

use crate::input::MouseButton;
use std::fmt;
use std::time::Duration;

pub const MACRO_FILE_MAGIC: &str = "# AutoClicker macro v1";
pub const MACRO_FILE_EXTENSION: &str = "mac";
pub const MACRO_FILE_DESCRIPTION: &str = "Макросы AutoClicker (*.mac)";

/// Button codes used inside the macro file format.
pub const BUTTON_CODE_LEFT: u32 = 0;
pub const BUTTON_CODE_RIGHT: u32 = 1;
pub const BUTTON_CODE_MIDDLE: u32 = 2;

pub fn button_code(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => BUTTON_CODE_LEFT,
        MouseButton::Right => BUTTON_CODE_RIGHT,
        MouseButton::Middle => BUTTON_CODE_MIDDLE,
    }
}

pub fn button_from_code(code: u32) -> Option<MouseButton> {
    match code {
        BUTTON_CODE_LEFT => Some(MouseButton::Left),
        BUTTON_CODE_RIGHT => Some(MouseButton::Right),
        BUTTON_CODE_MIDDLE => Some(MouseButton::Middle),
        _ => None,
    }
}

/// One recorded input event with its offset from the start of the recording,
/// in milliseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MacroEvent {
    Move {
        at_ms: u64,
        x: i32,
        y: i32,
    },
    MouseDown {
        at_ms: u64,
        button: MouseButton,
    },
    MouseUp {
        at_ms: u64,
        button: MouseButton,
    },
    Wheel {
        at_ms: u64,
        delta: i32,
    },
    KeyDown {
        at_ms: u64,
        vk: u16,
        scan: u16,
        extended: bool,
    },
    KeyUp {
        at_ms: u64,
        vk: u16,
        scan: u16,
        extended: bool,
    },
}

impl MacroEvent {
    pub fn at_ms(&self) -> u64 {
        match self {
            Self::Move { at_ms, .. }
            | Self::MouseDown { at_ms, .. }
            | Self::MouseUp { at_ms, .. }
            | Self::Wheel { at_ms, .. }
            | Self::KeyDown { at_ms, .. }
            | Self::KeyUp { at_ms, .. } => *at_ms,
        }
    }
}

/// An ordered list of recorded events. Playback walks it once per loop.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MacroSequence {
    pub events: Vec<MacroEvent>,
}

impl MacroSequence {
    pub fn new(events: Vec<MacroEvent>) -> Self {
        Self { events }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Time from the first event to the last one.
    pub fn duration(&self) -> Duration {
        self.events
            .last()
            .map(|event| Duration::from_millis(event.at_ms()))
            .unwrap_or_default()
    }

    /// Serializes to the `.mac` text format. All payload values are plain
    /// integers, so no escaping is ever needed.
    pub fn to_text(&self) -> String {
        let mut out = String::with_capacity(self.events.len() * 24 + 32);
        out.push_str(MACRO_FILE_MAGIC);
        out.push('\n');
        for event in &self.events {
            out.push_str(&event_to_line(event));
            out.push('\n');
        }
        out
    }

    /// Parses the `.mac` text format. Blank lines and `#` comments are
    /// skipped; the magic line must come first. Returns the 1-based line
    /// number in errors.
    pub fn from_text(text: &str) -> Result<Self, MacroFileError> {
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some(MACRO_FILE_MAGIC) {
            return Err(MacroFileError::MissingMagic);
        }

        let mut events = Vec::new();
        for (index, raw) in text.lines().skip(1).enumerate() {
            let line_number = index + 2;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.first() != Some(&"E") || fields.len() < 4 {
                return Err(MacroFileError::BadLine(line_number));
            }
            let at_ms = parse_number::<u64>(fields[1], line_number)?;

            let event = match fields[2] {
                "M" => MacroEvent::Move {
                    at_ms,
                    x: parse_number(fields.get(3).copied().unwrap_or(""), line_number)?,
                    y: parse_number(fields.get(4).copied().unwrap_or(""), line_number)?,
                },
                "D" => MacroEvent::MouseDown {
                    at_ms,
                    button: parse_button(fields.get(3).copied().unwrap_or(""), line_number)?,
                },
                "U" => MacroEvent::MouseUp {
                    at_ms,
                    button: parse_button(fields.get(3).copied().unwrap_or(""), line_number)?,
                },
                "W" => MacroEvent::Wheel {
                    at_ms,
                    delta: parse_number(fields.get(3).copied().unwrap_or(""), line_number)?,
                },
                "S" => MacroEvent::KeyDown {
                    at_ms,
                    vk: parse_number(fields.get(3).copied().unwrap_or(""), line_number)?,
                    scan: parse_number(fields.get(4).copied().unwrap_or(""), line_number)?,
                    extended: parse_flag(fields.get(5).copied().unwrap_or(""), line_number)?,
                },
                "X" => MacroEvent::KeyUp {
                    at_ms,
                    vk: parse_number(fields.get(3).copied().unwrap_or(""), line_number)?,
                    scan: parse_number(fields.get(4).copied().unwrap_or(""), line_number)?,
                    extended: parse_flag(fields.get(5).copied().unwrap_or(""), line_number)?,
                },
                _ => return Err(MacroFileError::UnknownKind(line_number)),
            };
            events.push(event);
        }

        Ok(Self { events })
    }
}

fn event_to_line(event: &MacroEvent) -> String {
    let at = event.at_ms();
    match event {
        MacroEvent::Move { x, y, .. } => format!("E {at} M {x} {y}"),
        MacroEvent::MouseDown { button, .. } => {
            format!("E {at} D {}", button_code(*button))
        }
        MacroEvent::MouseUp { button, .. } => format!("E {at} U {}", button_code(*button)),
        MacroEvent::Wheel { delta, .. } => format!("E {at} W {delta}"),
        MacroEvent::KeyDown {
            vk, scan, extended, ..
        } => format!("E {at} S {vk} {scan} {}", u8::from(*extended)),
        MacroEvent::KeyUp {
            vk, scan, extended, ..
        } => format!("E {at} X {vk} {scan} {}", u8::from(*extended)),
    }
}

fn parse_number<T: std::str::FromStr>(text: &str, line_number: usize) -> Result<T, MacroFileError> {
    text.parse::<T>()
        .map_err(|_| MacroFileError::BadLine(line_number))
}

fn parse_button(text: &str, line_number: usize) -> Result<MouseButton, MacroFileError> {
    let code = parse_number::<u32>(text, line_number)?;
    button_from_code(code).ok_or(MacroFileError::BadLine(line_number))
}

fn parse_flag(text: &str, line_number: usize) -> Result<bool, MacroFileError> {
    match text {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(MacroFileError::BadLine(line_number)),
    }
}

#[derive(Debug)]
pub enum MacroFileError {
    MissingMagic,
    BadLine(usize),
    UnknownKind(usize),
    Io(std::io::Error),
}

// `std::io::Error` is not `PartialEq`, so equality is implemented by hand;
// two IO errors compare by their error kind.
impl PartialEq for MacroFileError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::MissingMagic, Self::MissingMagic) => true,
            (Self::BadLine(left), Self::BadLine(right)) => left == right,
            (Self::UnknownKind(left), Self::UnknownKind(right)) => left == right,
            (Self::Io(left), Self::Io(right)) => left.kind() == right.kind(),
            _ => false,
        }
    }
}

impl Eq for MacroFileError {}

impl fmt::Display for MacroFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMagic => formatter.write_str(
                "Это не файл макроса AutoClicker: отсутствует заголовок «# AutoClicker macro v1».",
            ),
            Self::BadLine(line) => {
                write!(
                    formatter,
                    "Файл макроса повреждён: некорректная строка {line}."
                )
            }
            Self::UnknownKind(line) => {
                write!(
                    formatter,
                    "Файл макроса повреждён: неизвестный тип события в строке {line}."
                )
            }
            Self::Io(error) => {
                write!(formatter, "Не удалось прочитать файл макроса: {error}.")
            }
        }
    }
}

impl std::error::Error for MacroFileError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sequence() -> MacroSequence {
        MacroSequence::new(vec![
            MacroEvent::Move {
                at_ms: 0,
                x: -100,
                y: 720,
            },
            MacroEvent::MouseDown {
                at_ms: 250,
                button: MouseButton::Left,
            },
            MacroEvent::MouseUp {
                at_ms: 320,
                button: MouseButton::Left,
            },
            MacroEvent::Wheel {
                at_ms: 900,
                delta: -120,
            },
            MacroEvent::KeyDown {
                at_ms: 1000,
                vk: 0x41,
                scan: 30,
                extended: false,
            },
            MacroEvent::KeyUp {
                at_ms: 1100,
                vk: 0x41,
                scan: 30,
                extended: true,
            },
            MacroEvent::MouseDown {
                at_ms: 1200,
                button: MouseButton::Middle,
            },
        ])
    }

    #[test]
    fn round_trips_through_the_text_format() {
        let sequence = sample_sequence();
        let text = sequence.to_text();
        assert_eq!(MacroSequence::from_text(&text).unwrap(), sequence);
    }

    #[test]
    fn duration_spans_first_to_last_event() {
        assert_eq!(MacroSequence::new(vec![]).duration(), Duration::ZERO);
        let sequence = sample_sequence();
        assert_eq!(sequence.duration(), Duration::from_millis(1200));
    }

    #[test]
    fn skips_blank_lines_and_comments() {
        let text = format!("{MACRO_FILE_MAGIC}\n\n# записано вручную\n  \nE 5 M 10 20\nE 9 D 1\n");
        let sequence = MacroSequence::from_text(&text).unwrap();
        assert_eq!(
            sequence.events,
            vec![
                MacroEvent::Move {
                    at_ms: 5,
                    x: 10,
                    y: 20
                },
                MacroEvent::MouseDown {
                    at_ms: 9,
                    button: MouseButton::Right
                },
            ]
        );
    }

    #[test]
    fn rejects_missing_magic_and_bad_lines() {
        assert_eq!(
            MacroSequence::from_text("E 0 M 1 2\n"),
            Err(MacroFileError::MissingMagic)
        );
        assert_eq!(
            MacroSequence::from_text(""),
            Err(MacroFileError::MissingMagic)
        );
        // Not a number.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\nE 0 M x 2\n")),
            Err(MacroFileError::BadLine(2))
        );
        // Truncated move event.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\nE 0 M 10\n")),
            Err(MacroFileError::BadLine(2))
        );
        // Unknown event kind.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\nE 0 Q 1 2\n")),
            Err(MacroFileError::UnknownKind(2))
        );
        // Out-of-range button code.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\nE 0 D 7\n")),
            Err(MacroFileError::BadLine(2))
        );
        // Bad flag value.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\nE 0 S 65 30 2\n")),
            Err(MacroFileError::BadLine(2))
        );
        // Error line numbers count from 1 and include the magic line.
        assert_eq!(
            MacroSequence::from_text(&format!("{MACRO_FILE_MAGIC}\n\nE 0 M 1 2\nE oops\n")),
            Err(MacroFileError::BadLine(4))
        );
    }

    #[test]
    fn negative_coordinates_and_wheel_delta_survive() {
        let sequence = MacroSequence::new(vec![
            MacroEvent::Move {
                at_ms: 0,
                x: i32::MIN,
                y: i32::MAX,
            },
            MacroEvent::Wheel {
                at_ms: 1,
                delta: i32::MIN,
            },
        ]);
        assert_eq!(
            MacroSequence::from_text(&sequence.to_text()).unwrap(),
            sequence
        );
    }

    #[test]
    fn button_codes_are_stable() {
        assert_eq!(button_code(MouseButton::Left), BUTTON_CODE_LEFT);
        assert_eq!(button_code(MouseButton::Right), BUTTON_CODE_RIGHT);
        assert_eq!(button_code(MouseButton::Middle), BUTTON_CODE_MIDDLE);
        assert_eq!(button_from_code(BUTTON_CODE_LEFT), Some(MouseButton::Left));
        assert_eq!(
            button_from_code(BUTTON_CODE_RIGHT),
            Some(MouseButton::Right)
        );
        assert_eq!(
            button_from_code(BUTTON_CODE_MIDDLE),
            Some(MouseButton::Middle)
        );
        assert_eq!(button_from_code(9), None);
    }
}
