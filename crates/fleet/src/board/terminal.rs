//! The real terminal behind [`BoardIo`]: raw mode, size, key reads, resize and
//! signals. It replaces the Node `process.stdin`/`stdout` objects of
//! `src/board/main.ts`; the termios calls live in `peer::native`.
//!
//! Differences: the `exit` event has no Rust equivalent (the bin leaves the
//! screen itself before exiting); a panic plays `uncaughtException`.

use super::run::{
    BoardEvent, BoardInput, BoardIo, BoardOutput, DataListener, EventListener, Writer,
};
use crate::peer::native::{TerminalMode, isatty, set_terminal_mode, terminal_mode, terminal_size};
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::unbounded_channel;
use tokio::task::JoinHandle;

const STDIN: i32 = 0;
const STDOUT: i32 = 1;

/// Decode as much of `pending` as is whole UTF-8; an invalid byte becomes
/// U+FFFD and an incomplete tail waits for the next read.
fn decode(pending: &mut Vec<u8>) -> String {
    let mut text = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                text.push_str(valid);
                pending.clear();
                return text;
            }
            Err(error) => {
                let good = error.valid_up_to();
                text.push_str(&String::from_utf8_lossy(&pending[..good]));
                match error.error_len() {
                    None => {
                        pending.drain(..good);
                        return text;
                    }
                    Some(bad) => {
                        text.push('\u{fffd}');
                        pending.drain(..good + bad);
                    }
                }
            }
        }
    }
}

pub struct TerminalInput {
    listener: RefCell<Option<DataListener>>,
    original: RefCell<Option<TerminalMode>>,
    paused: Arc<AtomicBool>,
    reader: RefCell<Option<JoinHandle<()>>>,
}

impl TerminalInput {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            listener: RefCell::new(None),
            original: RefCell::new(None),
            paused: Arc::new(AtomicBool::new(true)),
            reader: RefCell::new(None),
        })
    }
}

impl BoardInput for Rc<TerminalInput> {
    fn set_raw_mode(&self, on: bool) {
        if on {
            if let Some(mode) = terminal_mode(STDIN) {
                self.original.borrow_mut().get_or_insert(mode);
                set_terminal_mode(STDIN, &mode.raw());
            }
        } else if let Some(mode) = self.original.borrow().as_ref() {
            set_terminal_mode(STDIN, mode);
        }
    }

    fn on_data(&self, listener: DataListener) {
        *self.listener.borrow_mut() = Some(listener);
    }

    fn off_data(&self) {
        *self.listener.borrow_mut() = None;
    }

    fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        if self.reader.borrow().is_some() {
            return;
        }
        let (send, mut receive) = unbounded_channel::<String>();
        let paused = self.paused.clone();
        std::thread::spawn(move || {
            let mut pending: Vec<u8> = Vec::new();
            let mut buffer = [0u8; 4096];
            let mut stdin = std::io::stdin().lock();
            loop {
                match stdin.read(&mut buffer) {
                    Ok(0) | Err(_) => return,
                    Ok(read) => {
                        pending.extend_from_slice(&buffer[..read]);
                        let text = decode(&mut pending);
                        if !text.is_empty()
                            && !paused.load(Ordering::SeqCst)
                            && send.send(text).is_err()
                        {
                            return;
                        }
                    }
                }
            }
        });
        let this = self.clone();
        *self.reader.borrow_mut() = Some(tokio::task::spawn_local(async move {
            while let Some(text) = receive.recv().await {
                let listener = this.listener.borrow().clone();
                if let Some(listener) = listener {
                    listener(&text);
                }
            }
        }));
    }

    fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    fn is_tty(&self) -> bool {
        isatty(STDIN)
    }
}

pub struct TerminalOutput {
    size: Rc<Cell<Option<(usize, usize)>>>,
    resize: RefCell<Option<JoinHandle<()>>>,
    failure: RefCell<Option<Rc<dyn Fn()>>>,
}

impl TerminalOutput {
    fn dimensions(&self) -> Option<(usize, usize)> {
        if self.resize.borrow().is_none() {
            return terminal_size(STDOUT);
        }
        self.size.get().or_else(|| {
            let size = terminal_size(STDOUT);
            self.size.set(size);
            size
        })
    }

    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            size: Rc::new(Cell::new(None)),
            resize: RefCell::new(None),
            failure: RefCell::new(None),
        })
    }
}

impl Writer for Rc<TerminalOutput> {
    fn write(&self, text: &str) {
        let mut out = std::io::stdout().lock();
        if out
            .write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            let listener = self.failure.borrow().clone();
            if let Some(listener) = listener {
                listener();
            }
        }
    }
}

impl BoardOutput for Rc<TerminalOutput> {
    fn columns(&self) -> Option<usize> {
        self.dimensions().map(|(columns, _)| columns)
    }

    fn rows(&self) -> Option<usize> {
        self.dimensions().map(|(_, rows)| rows)
    }

    fn is_tty(&self) -> bool {
        isatty(STDOUT)
    }

    fn on_resize(&self, listener: Rc<dyn Fn()>) {
        self.off_resize();
        // A background process group can miss SIGWINCH while suspended.
        let (Ok(mut winch), Ok(mut resumed)) = (
            signal(SignalKind::window_change()),
            signal(SignalKind::from_raw(libc::SIGCONT)),
        ) else {
            return;
        };
        let size = self.size.clone();
        *self.resize.borrow_mut() = Some(tokio::task::spawn_local(async move {
            loop {
                tokio::select! {
                    Some(()) = winch.recv() => {},
                    Some(()) = resumed.recv() => {},
                    else => break,
                }
                size.set(None);
                listener();
            }
        }));
    }

    fn off_resize(&self) {
        self.size.set(None);
        if let Some(task) = self.resize.borrow_mut().take() {
            task.abort();
        }
    }

    fn on_failure(&self, listener: Rc<dyn Fn()>) {
        *self.failure.borrow_mut() = Some(listener);
    }

    fn off_failure(&self) {
        *self.failure.borrow_mut() = None;
    }
}

pub struct StderrWriter;

impl Writer for StderrWriter {
    fn write(&self, text: &str) {
        let _ = std::io::stderr().write_all(text.as_bytes());
    }
}

thread_local! {
    static PANIC_LISTENER: RefCell<Option<EventListener>> = const { RefCell::new(None) };
}

fn on_panic(listener: EventListener) {
    PANIC_LISTENER.with(|slot| *slot.borrow_mut() = Some(listener));
    std::panic::set_hook(Box::new(|info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_string());
        let listener = PANIC_LISTENER.with(|slot| slot.borrow().clone());
        match listener {
            Some(listener) => listener(Some(message)),
            None => {
                let _ = writeln!(std::io::stderr(), "fleet control: {message}");
                std::process::exit(1);
            }
        }
    }));
}

/// The terminal of this process as a [`BoardIo`]; call inside a `LocalSet`.
pub fn terminal_io() -> BoardIo {
    BoardIo {
        stdin: Rc::new(TerminalInput::new()),
        stdout: Rc::new(TerminalOutput::new()),
        stderr: Rc::new(StderrWriter),
        on: Rc::new(|event, listener| {
            let kind = match event {
                BoardEvent::Sigint => SignalKind::interrupt(),
                BoardEvent::Sigterm => SignalKind::terminate(),
                BoardEvent::Sighup => SignalKind::hangup(),
                BoardEvent::Exit => return,
                BoardEvent::UncaughtException => return on_panic(listener),
            };
            if let Ok(mut stream) = signal(kind) {
                tokio::task::spawn_local(async move {
                    while stream.recv().await.is_some() {
                        listener(None);
                    }
                });
            }
        }),
        exit: Rc::new(|code| std::process::exit(code)),
    }
}
