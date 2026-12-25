//! `fakeInput`, `fakeOutput` and `frames` of `test/helpers.ts`, as the
//! listener-style `BoardInput` and `BoardOutput` the board loop takes.
#![allow(dead_code)]

use fleet::board::run::{
    BoardInput, BoardOutput, CallFn, DataListener, FetchError, FetchFn, Writer,
};
use serde_json::Value;
use std::cell::{Cell, RefCell, RefMut};
use std::rc::Rc;

pub struct FakeInput {
    pub raw: RefCell<Vec<bool>>,
    pub paused: Cell<bool>,
    pub tty: Cell<bool>,
    with_raw: bool,
    listener: RefCell<Option<DataListener>>,
}

pub fn fake_input() -> Rc<FakeInput> {
    fake_input_raw(true)
}

pub fn fake_input_raw(with_raw: bool) -> Rc<FakeInput> {
    Rc::new(FakeInput {
        raw: RefCell::new(Vec::new()),
        paused: Cell::new(true),
        tty: Cell::new(false),
        with_raw,
        listener: RefCell::new(None),
    })
}

impl FakeInput {
    /// `emit("data", text)`.
    pub fn emit(&self, text: &str) {
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener(text);
        }
    }

    pub fn raw(&self) -> Vec<bool> {
        self.raw.borrow().clone()
    }

    /// Whether a data listener is registered.
    pub fn listening(&self) -> bool {
        self.listener.borrow().is_some()
    }
}

impl BoardInput for FakeInput {
    fn set_raw_mode(&self, on: bool) {
        if self.with_raw {
            self.raw.borrow_mut().push(on);
        }
    }

    fn on_data(&self, listener: DataListener) {
        *self.listener.borrow_mut() = Some(listener);
    }

    fn off_data(&self) {
        *self.listener.borrow_mut() = None;
    }

    fn resume(&self) {
        self.paused.set(false);
    }

    fn pause(&self) {
        self.paused.set(true);
    }

    fn is_tty(&self) -> bool {
        self.tty.get()
    }
}

pub struct FakeOutput {
    pub columns: Cell<Option<usize>>,
    pub rows: Cell<Option<usize>>,
    pub tty: Cell<bool>,
    /// The number of the frame whose write fails (the failure event fires
    /// after the text was taken), counting from 1.
    pub fail_on_frame: Cell<Option<usize>>,
    /// The rows the terminal silently takes once a frame holding the text is written.
    pub rows_after: RefCell<Option<(String, usize)>>,
    pub frames_written: Cell<usize>,
    text: RefCell<String>,
    terminal: RefCell<Terminal>,
    resize: RefCell<Option<Rc<dyn Fn()>>>,
    failure: RefCell<Option<Rc<dyn Fn()>>>,
}

pub fn fake_output(columns: Option<usize>, rows: Option<usize>) -> Rc<FakeOutput> {
    Rc::new(FakeOutput {
        columns: Cell::new(columns),
        rows: Cell::new(rows),
        tty: Cell::new(false),
        fail_on_frame: Cell::new(None),
        rows_after: RefCell::new(None),
        frames_written: Cell::new(0),
        text: RefCell::new(String::new()),
        terminal: RefCell::default(),
        resize: RefCell::new(None),
        failure: RefCell::new(None),
    })
}

impl FakeOutput {
    pub fn text(&self) -> String {
        self.text.borrow().clone()
    }

    /// `emit("resize")`.
    pub fn resize(&self) {
        let listener = self.resize.borrow().clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    /// `emit("error")` or `emit("close")`.
    pub fn fail(&self) {
        let listener = self.failure.borrow().clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    /// Whether a resize or a failure listener is registered.
    pub fn listening(&self) -> bool {
        self.resize.borrow().is_some() || self.failure.borrow().is_some()
    }

    /// `frames(out)`: the screen at the end of each synchronized update.
    pub fn frames(&self) -> Vec<String> {
        let terminal = self.terminal();
        terminal
            .frames
            .iter()
            .map(|rows| rows.join("\r\n"))
            .collect()
    }

    /// The rows of the last frame (`[""]` before the first).
    pub fn screen(&self) -> Vec<String> {
        let terminal = self.terminal();
        let last = terminal.frames.last().cloned();
        last.unwrap_or_else(|| vec![String::new()])
    }

    /// Tests read the screen in a loop: each update is replayed once, when it ends.
    fn terminal(&self) -> RefMut<'_, Terminal> {
        let mut terminal = self.terminal.borrow_mut();
        let text = self.text.borrow();
        let unread = &text[terminal.read..];
        if let Some(start) = unread.rfind(UPDATE_END) {
            play(&mut terminal, &unread[..start + UPDATE_END.len()]);
        }
        terminal
    }
}

const UPDATE_END: &str = "\x1b[?2026l";

#[derive(Default)]
struct Terminal {
    grid: Vec<Vec<String>>,
    row: usize,
    col: usize,
    open: bool,
    frames: Vec<Vec<String>>,
    /// The bytes replayed so far.
    read: usize,
}

/// Replay a written stream on a screen: cursor positions, erases and text
/// (a character advances the cursor by fleet's width of it); the rows of the
/// screen at each end of a synchronized update, trailing spaces and empty
/// rows dropped.
pub fn replay(stream: &str) -> Vec<Vec<String>> {
    let mut terminal = Terminal::default();
    play(&mut terminal, stream);
    terminal.frames
}

fn play(terminal: &mut Terminal, stream: &str) {
    let Terminal {
        grid,
        row,
        col,
        open,
        frames,
        read,
    } = terminal;
    *read += stream.len();
    let chars: Vec<char> = stream.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        let char = chars[at];
        at += 1;
        if char == '\u{1b}' {
            if chars.get(at) != Some(&'[') {
                continue;
            }
            at += 1;
            let start = at;
            while at < chars.len() && !('\u{40}'..='\u{7e}').contains(&chars[at]) {
                at += 1;
            }
            let params: String = chars[start..at.min(chars.len())].iter().collect();
            let end = chars.get(at).copied().unwrap_or('m');
            at += 1;
            let number = |index: usize| {
                params
                    .split(';')
                    .nth(index)
                    .and_then(|value| value.parse::<usize>().ok())
            };
            match end {
                'H' => {
                    *row = number(0).unwrap_or(1).max(1) - 1;
                    *col = number(1).unwrap_or(1).max(1) - 1;
                }
                'J' if number(0) == Some(2) => grid.clear(),
                'J' => {
                    grid.truncate(*row + 1);
                    if let Some(line) = grid.get_mut(*row) {
                        line.truncate(*col);
                    }
                }
                'K' => {
                    if let Some(line) = grid.get_mut(*row) {
                        line.truncate(*col);
                    }
                }
                'h' | 'l' if params == "?2026" => {
                    if end == 'h' {
                        *open = true;
                    } else if *open {
                        *open = false;
                        frames.push(rows_of(grid));
                    }
                }
                _ => {}
            }
            continue;
        }
        let size = fleet::board::style::columns(char);
        while grid.len() <= *row {
            grid.push(Vec::new());
        }
        if size == 0 {
            if *col > 0
                && let Some(cell) = grid[*row].get_mut(*col - 1)
            {
                cell.push(char);
            }
            continue;
        }
        let line = &mut grid[*row];
        while line.len() < *col + size {
            line.push(" ".to_string());
        }
        line[*col] = char.to_string();
        for next in 1..size {
            line[*col + next] = String::new();
        }
        *col += size;
    }
}

fn rows_of(grid: &[Vec<String>]) -> Vec<String> {
    let mut rows: Vec<String> = grid
        .iter()
        .map(|line| line.concat().trim_end_matches(' ').to_string())
        .collect();
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    rows
}

impl Writer for FakeOutput {
    fn write(&self, text: &str) {
        self.text.borrow_mut().push_str(text);
        if text.starts_with("\x1b[?2026h") {
            self.frames_written.set(self.frames_written.get() + 1);
            if self.fail_on_frame.get() == Some(self.frames_written.get()) {
                self.fail();
            }
            let grows = matches!(&*self.rows_after.borrow(), Some((needle, _)) if text.contains(needle.as_str()));
            if grows {
                let rows = self.rows_after.replace(None).map(|(_, rows)| rows);
                self.rows.set(rows);
            }
        }
    }
}

impl BoardOutput for FakeOutput {
    fn columns(&self) -> Option<usize> {
        self.columns.get()
    }

    fn rows(&self) -> Option<usize> {
        self.rows.get()
    }

    fn is_tty(&self) -> bool {
        self.tty.get()
    }

    fn on_resize(&self, listener: Rc<dyn Fn()>) {
        *self.resize.borrow_mut() = Some(listener);
    }

    fn off_resize(&self) {
        *self.resize.borrow_mut() = None;
    }

    fn on_failure(&self, listener: Rc<dyn Fn()>) {
        *self.failure.borrow_mut() = Some(listener);
    }

    fn off_failure(&self) {
        *self.failure.borrow_mut() = None;
    }
}

/// A fetch that answers at once with what `answer` returns each time.
pub fn fetch_with(answer: impl Fn() -> Result<Value, FetchError> + 'static) -> FetchFn {
    Rc::new(move |_socket, _timeout| {
        let reply = answer();
        Box::pin(async move { reply })
    })
}

/// A call that answers with what `reply` returns for the method and params.
pub fn call_with(reply: impl Fn(&str, &Value) -> Result<Value, String> + 'static) -> CallFn {
    Rc::new(move |_socket, method, params| {
        let reply = reply(method, params);
        Box::pin(async move { reply })
    })
}
