//! The ratatui backend of the interactive board: it appends the cells ratatui
//! diffs to one string, so a frame reaches the terminal in a single write
//! wrapped in a synchronized update (`?2026h` ... `?2026l`).

use super::style::ColorMode;
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::{Color, Modifier};
use std::fmt::Write;
use std::io;

const BEGIN: &str = "\x1b[?2026h";
const END: &str = "\x1b[?2026l";

type Look = (Color, Color, Modifier);
const PLAIN: Look = (Color::Reset, Color::Reset, Modifier::empty());

/// A backend that buffers a frame instead of writing it.
pub struct FleetBackend {
    mode: ColorMode,
    size: Size,
    out: String,
    cursor: Position,
    last: Option<(u16, u16, bool)>,
    look: Look,
}

impl FleetBackend {
    pub fn new(mode: ColorMode, size: Size) -> Self {
        Self {
            mode,
            size,
            out: String::new(),
            cursor: Position::ORIGIN,
            last: None,
            look: PLAIN,
        }
    }

    /// The size the next draw lays out to.
    pub fn set_size(&mut self, size: Size) {
        self.size = size;
    }

    /// The buffered frame inside the synchronized-update markers; the
    /// colors and the cursor are reset for the next one.
    pub fn take(&mut self) -> String {
        self.set_look(PLAIN);
        self.last = None;
        if self.out.is_empty() {
            return String::new();
        }
        format!("{BEGIN}{}{END}", std::mem::take(&mut self.out))
    }

    fn set_look(&mut self, next: Look) {
        if self.mode == ColorMode::None || next == self.look {
            return;
        }
        let mut codes: Vec<String> = Vec::new();
        if next.2.contains(Modifier::BOLD) {
            codes.push("1".to_string());
        }
        if next.2.contains(Modifier::DIM) {
            codes.push("2".to_string());
        }
        codes.extend(color_code(next.0, 30));
        codes.extend(color_code(next.1, 40));
        let reset = if self.look == PLAIN { "" } else { "0;" };
        if codes.is_empty() {
            self.out.push_str("\x1b[0m");
        } else {
            let _ = write!(self.out, "\x1b[{reset}{}m", codes.join(";"));
        }
        self.look = next;
    }
}

fn color_code(color: Color, base: u8) -> Option<String> {
    let named = |offset: u8| Some((base + offset).to_string());
    match color {
        Color::Red => named(1),
        Color::Green => named(2),
        Color::Yellow => named(3),
        Color::Blue => named(4),
        Color::Magenta => named(5),
        Color::Cyan => named(6),
        Color::Rgb(red, green, blue) => Some(format!("{};2;{red};{green};{blue}", base + 8)),
        Color::Indexed(index) => Some(format!("{};5;{index}", base + 8)),
        _ => None,
    }
}

impl Backend for FleetBackend {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        for (x, y, cell) in content {
            let follows = self
                .last
                .is_some_and(|(last_x, last_y, ascii)| ascii && last_y == y && last_x + 1 == x);
            if !follows {
                let _ = write!(self.out, "\x1b[{};{}H", y + 1, x + 1);
            }
            self.set_look((cell.fg, cell.bg, cell.modifier));
            let symbol = cell.symbol();
            self.out.push_str(symbol);
            self.last = Some((x, y, symbol.is_ascii()));
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.cursor = position.into();
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, clear: ClearType) -> io::Result<()> {
        self.out.push_str(match clear {
            ClearType::All => "\x1b[2J",
            ClearType::AfterCursor => "\x1b[J",
            ClearType::BeforeCursor => "\x1b[1J",
            ClearType::CurrentLine => "\x1b[2K",
            ClearType::UntilNewLine => "\x1b[K",
        });
        self.last = None;
        Ok(())
    }

    fn size(&self) -> io::Result<Size> {
        Ok(self.size)
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: self.size,
            pixels: Size::default(),
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
