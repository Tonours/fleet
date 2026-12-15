//! The cockpit controller: a 1 s repaint, a 2 s fetch with at most one in
//! flight, the keys, the resize and the exits. Must run inside a `LocalSet`
//! on a runtime with the time driver.

mod decide;
mod inbox;

use super::journal::{Journal, TIMELINE_EVERY_MS, TimelineFn};
use super::log;
use super::picture::{Look, MIN_COLUMNS, MIN_ROWS, Problem, Tab, View, control_picture};
use super::series::{Activity, SeriesError, SeriesFn, fetch_series};
use crate::board::backend::FleetBackend;
use crate::board::keys::{gather, held_wait, is_down, is_up, let_go};
use crate::board::model::Snapshot;
use crate::board::run::{
    BoardEvent, BoardInput, BoardOutput, ENTER, EventListener, FetchError, FetchFn, Gate,
    GatedCallFn, LEAVE, NowFn, call_daemon_gated, fetch_board,
};
use crate::board::style::{ColorMode, Part, put_row, visible};
use crate::time::{now_ms, parse_ms};
use decide::Desk;
use ratatui::layout::Size;
use ratatui::{Terminal, TerminalOptions, Viewport};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub const REPAINT_MS: u64 = 1_000;
pub const FETCH_EVERY_MS: u64 = 2_000;
pub const FETCH_DEADLINE_MS: u64 = 5_000;
pub const SERIES_EVERY_MS: u64 = 60_000;

/// How long the footer shows the outcome of `o`.
pub const NOTICE_MS: i64 = 5_000;

const DEFAULT_COLUMNS: usize = 80;
const DEFAULT_ROWS: usize = 24;

/// Opens a web URL in the browser; resolves once the opener has exited.
pub type OpenFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>;
pub type OpenFn = Rc<dyn Fn(&str) -> OpenFuture>;

pub struct ControlOptions {
    pub socket: PathBuf,
    pub fetch: Option<FetchFn>,
    /// The daemon call a decision makes; `call_daemon_gated` when `None`.
    pub call: Option<GatedCallFn>,
    pub input: Rc<dyn BoardInput>,
    pub output: Rc<dyn BoardOutput>,
    /// `process.on`: the signals and the panic hook that end the session.
    pub on: Rc<dyn Fn(BoardEvent, EventListener)>,
    pub now: Option<NowFn>,
    pub repaint_ms: Option<u64>,
    pub fetch_every_ms: Option<u64>,
    /// `None` shows no Journal and polls no timeline.
    pub timeline: Option<TimelineFn>,
    pub timeline_every_ms: Option<u64>,
    /// The daemon log `l` tails; the service's path when `None`.
    pub log_path: Option<PathBuf>,
    pub series: Option<SeriesFn>,
    pub series_every_ms: Option<u64>,
    /// What `o` opens a PR with; the system opener when `None`.
    pub open: Option<OpenFn>,
    pub color: bool,
    pub truecolor: bool,
}

/// `open` on macOS, `xdg-open` elsewhere: the URL as its only argument, no
/// shell, no stdio; only a zero exit status counts as opened.
fn default_open() -> OpenFn {
    Rc::new(|url| {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let spawned = tokio::process::Command::new(program)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        Box::pin(async move {
            let status = spawned
                .map_err(|error| format!("{program}: {error}"))?
                .wait()
                .await
                .map_err(|error| format!("{program}: {error}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("{program}: {status}"))
            }
        })
    })
}

/// Whether `url` is a web URL the browser may be handed: ASCII, so no
/// invisible or reordering characters, and no control or space.
fn web_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.bytes().all(|byte| byte.is_ascii_graphic())
}

struct State {
    snapshot: Option<Snapshot>,
    fresh_at: i64,
    problem: Option<Problem>,
    inflight: bool,
    activity: Activity,
    held: String,
    /// The view the cockpit shows under the decide desk.
    tab: Tab,
    /// The selected row of each tab, clamped to its list on draw.
    cursors: [usize; Tab::ALL.len()],
    /// The PR the selected row opened on the last draw.
    target: Option<String>,
    thread: Option<super::inspect::Selection>,
    inspecting: bool,
    /// The outcome of the last `o` and when it goes.
    notice: Option<(String, i64)>,
    terminal: Terminal<FleetBackend>,
    desk: Desk,
    /// The mode `m` armed and the mode running then; `y` switches to it
    /// while that mode still runs, any other key cancels.
    armed: Option<(String, Option<String>)>,
    /// A `mode-set` is in flight.
    switching: bool,
}

struct Control {
    socket: PathBuf,
    fetch: FetchFn,
    series: SeriesFn,
    call: GatedCallFn,
    browse: OpenFn,
    /// Counts the presses of `o`; only the latest one's opener may say how
    /// it went.
    presses: Cell<u64>,
    /// Cleared on stop; a request still waiting for its thread then sends
    /// nothing.
    open: Arc<AtomicBool>,
    input: Rc<dyn BoardInput>,
    output: Rc<dyn BoardOutput>,
    now: NowFn,
    mode: ColorMode,
    finished: Cell<bool>,
    /// The two timers and the fetches, aborted on stop. Apart from `state`,
    /// so a stop raised while the state is borrowed still aborts them.
    tasks: RefCell<Vec<JoinHandle<()>>>,
    /// The wait that lets a lone Escape or an unfinished paste go as keys.
    pause: RefCell<Option<JoinHandle<()>>>,
    journal: Option<Rc<Journal>>,
    log_path: PathBuf,
    state: RefCell<State>,
    code: watch::Sender<Option<i32>>,
}

fn size_of(output: &dyn BoardOutput) -> (usize, usize) {
    let positive = |value: Option<usize>, fallback| value.filter(|n| *n > 0).unwrap_or(fallback);
    (
        positive(output.columns(), DEFAULT_COLUMNS),
        positive(output.rows(), DEFAULT_ROWS),
    )
}

fn terminal_size(columns: usize, rows: usize) -> Size {
    Size::new(
        u16::try_from(columns).unwrap_or(u16::MAX),
        u16::try_from(rows).unwrap_or(u16::MAX),
    )
}

fn default_call() -> GatedCallFn {
    Rc::new(call_daemon_gated)
}

fn default_fetch() -> FetchFn {
    Rc::new(|socket, timeout| fetch_board(socket, timeout))
}

/// The snapshot, or why there is none.
fn read(
    socket: &std::path::Path,
    reply: Result<serde_json::Value, FetchError>,
) -> Result<Snapshot, Problem> {
    match reply.and_then(|value| Snapshot::from_value(value).map_err(FetchError::Failed)) {
        Ok(snapshot) => Ok(snapshot),
        Err(FetchError::Unreachable(cause)) => {
            Err(Problem::Down(format!("{} ({cause})", socket.display())))
        }
        Err(FetchError::Timeout(cause) | FetchError::Failed(cause)) => Err(Problem::Failed(cause)),
    }
}

impl Control {
    fn repaint(&self) {
        if self.finished.get() {
            return;
        }
        let credit;
        let text = {
            let mut state = self.state.borrow_mut();
            let (columns, rows) = size_of(self.output.as_ref());
            let state = &mut *state;
            let drawn = decide::picture(&mut state.desk, state.snapshot.as_ref(), columns, rows);
            credit = drawn.as_ref().and_then(|drawn| drawn.credit.clone());
            let now = (self.now)();
            state.notice = state.notice.take().filter(|(_, until)| now < *until);
            let (picture, bars) = drawn.map_or_else(
                || {
                    let tab = state.tab;
                    let screen = super::picture::live_screen(
                        &Look {
                            snapshot: state.snapshot.as_ref(),
                            fresh_at: state.fresh_at,
                            now,
                            problem: state.problem.as_ref(),
                            width: columns,
                            rows: Some(rows),
                            activity: Some(&state.activity),
                        },
                        &View {
                            tab,
                            cursor: state.cursors[tab.index()],
                            notice: state.notice.as_ref().map(|(text, _)| text.as_str()),
                        },
                        self.journal.as_deref(),
                        &|room| log::tail(&self.log_path, room),
                        state.thread.as_ref(),
                        state.inspecting,
                    );
                    if let Some(cursor) = screen.cursor {
                        state.cursors[tab.index()] = cursor;
                    }
                    state.target = screen.target;
                    if tab == Tab::Threads && screen.cursor.is_some() {
                        state.inspecting &= state
                            .thread
                            .as_ref()
                            .zip(screen.thread.as_ref())
                            .is_some_and(|(previous, current)| previous.topic == current.topic);
                        state.thread = screen.thread;
                    }
                    (screen.rows, screen.bars)
                },
                |drawn| (drawn.rows, false),
            );
            let mode = self.mode;
            state
                .terminal
                .backend_mut()
                .set_size(terminal_size(columns, rows));
            let drawn = state.terminal.draw(|frame| {
                let buffer = frame.buffer_mut();
                let last = picture.len().min(rows).saturating_sub(1);
                for (y, row) in picture.iter().take(rows).enumerate() {
                    let Ok(at) = u16::try_from(y) else {
                        break;
                    };
                    put_row(buffer, at, row, bars && (y == 0 || y == last), mode);
                }
            });
            drop(drawn);
            state.terminal.backend_mut().take()
        };
        if !self.finished.get() && !text.is_empty() {
            self.output.write(&text);
        }
        if let Some(frame) = credit {
            self.credit(&frame);
        }
    }

    /// Starts a fetch unless one is in flight.
    fn fetch(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            if state.inflight || self.finished.get() {
                return;
            }
            state.inflight = true;
        }
        let control = self.clone();
        let task = tokio::task::spawn_local(async move {
            let asked = (control.fetch)(&control.socket, Some(FETCH_DEADLINE_MS));
            let reply = tokio::time::timeout(Duration::from_millis(FETCH_DEADLINE_MS), asked)
                .await
                .unwrap_or_else(|_| {
                    Err(FetchError::Timeout(format!(
                        "no board within {FETCH_DEADLINE_MS} ms"
                    )))
                });
            {
                let mut state = control.state.borrow_mut();
                state.inflight = false;
                match read(&control.socket, reply) {
                    Ok(snapshot) => {
                        state.snapshot = Some(snapshot);
                        state.fresh_at = (control.now)();
                        state.problem = None;
                        decide::landed(&mut state);
                    }
                    Err(problem) => state.problem = Some(problem),
                }
            }
            control.repaint();
        });
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    /// Starts a `series` fetch unless one is in flight; its flag is its own.
    fn poll_series(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            if state.activity.inflight || self.finished.get() {
                return;
            }
            state.activity.inflight = true;
        }
        let control = self.clone();
        let task = tokio::task::spawn_local(async move {
            let asked = (control.series)(&control.socket, Some(FETCH_DEADLINE_MS));
            let reply = tokio::time::timeout(Duration::from_millis(FETCH_DEADLINE_MS), asked)
                .await
                .unwrap_or_else(|_| {
                    Err(SeriesError::Timeout(format!(
                        "no series within {FETCH_DEADLINE_MS} ms"
                    )))
                });
            {
                let mut state = control.state.borrow_mut();
                state.activity.inflight = false;
                match reply {
                    Ok(series) => {
                        state.activity.series = Some(series);
                        state.activity.fresh_at = (control.now)();
                        state.activity.problem = None;
                    }
                    Err(problem) => state.activity.problem = Some(problem),
                }
            }
            control.repaint();
        });
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    fn key(self: &Rc<Self>, key: &str) {
        if self.desk_key(key) {
            return;
        }
        let armed = self.state.borrow_mut().armed.take();
        if let Some((name, from)) = armed
            && key != "\x03"
        {
            if key == "y" && self.running_mode().as_ref() != Some(&from) {
                self.notice("the running mode changed: press m again".to_string());
            } else if key == "y" {
                self.switch_mode(name, from);
            } else {
                self.notice("mode switch cancelled".to_string());
            }
            return;
        }
        match key {
            "q" | "\x03" => self.stop(0),
            "m" => self.arm_mode(),
            "i" => self.open_inbox(None),
            "\r" | "\n" | "\r\n" if self.change_inspection(None) => {}
            "\r" | "\n" | "\r\n" => self.open_desk(),
            "\x1b" if self.close_inspection() => {}
            "[" => {
                self.change_inspection(Some(-1));
            }
            "]" => {
                self.change_inspection(Some(1));
            }
            "a" if self.inspector_fits() => {
                let question = {
                    let state = self.state.borrow();
                    state
                        .thread
                        .as_ref()
                        .filter(|_| state.inspecting)
                        .and_then(|thread| thread.question.clone())
                };
                if let Some(question) = question {
                    self.open_inbox(Some(&question));
                }
            }
            "o" => self.browse(),
            "j" | "k" => self.step(if key == "j" { 1 } else { -1 }),
            _ if is_down(key) => self.step(1),
            _ if is_up(key) => self.step(-1),
            "r" => {
                self.fetch();
                self.poll_series();
            }
            _ => {
                let open = self.state.borrow().tab;
                let tab = match key {
                    "\t" => open.after(1),
                    "\x1b[Z" => open.after(-1),
                    "l" if open == Tab::Log => Tab::Overview,
                    "l" => Tab::Log,
                    "\x1b" => Tab::Overview,
                    _ => match Tab::of_key(key) {
                        Some(tab) => tab,
                        None => return,
                    },
                };
                {
                    let mut state = self.state.borrow_mut();
                    if state.tab != tab {
                        state.inspecting = false;
                    }
                    state.tab = tab;
                }
                self.repaint();
            }
        }
    }

    fn inspector_fits(&self) -> bool {
        let (columns, rows) = size_of(self.output.as_ref());
        columns >= MIN_COLUMNS && rows >= MIN_ROWS
    }

    fn change_inspection(&self, direction: Option<isize>) -> bool {
        let fits = self.inspector_fits();
        let mut state = self.state.borrow_mut();
        if state.tab != Tab::Threads {
            return false;
        }
        if !fits {
            return true;
        }
        if let Some(direction) = direction {
            if state.inspecting
                && let Some(thread) = &mut state.thread
            {
                thread.step(direction);
            }
        } else {
            state.inspecting = state.thread.is_some();
        }
        drop(state);
        self.repaint();
        true
    }

    fn close_inspection(&self) -> bool {
        if !std::mem::take(&mut self.state.borrow_mut().inspecting) {
            return false;
        }
        self.repaint();
        true
    }

    /// Moves the cursor of a list tab; the draw clamps it to the list.
    fn step(&self, by: isize) {
        {
            let mut state = self.state.borrow_mut();
            if !state.tab.listed() || state.inspecting {
                return;
            }
            if state.tab == Tab::Threads {
                state.thread = None;
            }
            let at = state.tab.index();
            state.cursors[at] = state.cursors[at].saturating_add_signed(by);
        }
        self.repaint();
    }

    /// Opens the selected row's PR in the browser; the footer says
    /// `opening`, then how the opener exited.
    fn browse(self: &Rc<Self>) {
        let target = {
            let state = self.state.borrow();
            if !state.tab.listed() {
                return;
            }
            state.target.clone()
        };
        let press = self.presses.get() + 1;
        self.presses.set(press);
        let url = match target {
            None => return self.notice("no PR on this row".to_string()),
            Some(url) if !web_url(&url) => return self.notice("not a web URL".to_string()),
            Some(url) => url,
        };
        self.notice(format!("opening {url}"));
        let control = self.clone();
        let task = tokio::task::spawn_local(async move {
            let said = match (control.browse)(&url).await {
                Ok(()) => format!("opened {url}"),
                Err(error) => format!("open failed: {error}"),
            };
            if !control.finished.get() && control.presses.get() == press {
                control.notice(said);
            }
        });
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    /// The mode the latest snapshot says runs; `None` without one.
    fn running_mode(&self) -> Option<Option<String>> {
        let state = self.state.borrow();
        let view = state.snapshot.as_ref()?.mode.as_ref()?;
        Some(view.mode.clone())
    }

    /// Arms a switch to the mode after the running one in name order, the
    /// first after the base config, and says how many open sessions move.
    fn arm_mode(&self) {
        let armed = {
            let state = self.state.borrow();
            state
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.mode.as_ref())
                .and_then(|view| {
                    let next = view
                        .modes
                        .iter()
                        .find(|name| view.mode.as_ref().is_some_and(|running| *name > running))
                        .or(view.modes.first())?;
                    Some((
                        next.clone(),
                        view.mode.clone(),
                        view.moves.get(next).copied().unwrap_or(0),
                    ))
                })
        };
        let Some((name, from, moving)) = armed else {
            return self.notice("no modes: fleet.toml has no [modes]".to_string());
        };
        let said = format!(
            "switch to mode {name}: {moving} open session(s) move · y confirms, any other key cancels"
        );
        let mut state = self.state.borrow_mut();
        state.armed = Some((name, from));
        state.notice = Some((said, i64::MAX));
        drop(state);
        self.repaint();
    }

    /// Sends `mode-set` with the armed name and the mode it was armed under,
    /// one at a time, and shows the reply or the refusal: the daemon refuses
    /// when another mode runs by then.
    fn switch_mode(self: &Rc<Self>, name: String, from: Option<String>) {
        if std::mem::replace(&mut self.state.borrow_mut().switching, true) {
            return self.notice("a mode switch is already in flight".to_string());
        }
        self.notice(format!("switching to mode {name}…"));
        let control = self.clone();
        let task = tokio::task::spawn_local(async move {
            let open = Arc::clone(&control.open);
            let gate: Gate = Arc::new(move || open.load(Ordering::SeqCst));
            let params = serde_json::json!({ "name": name, "from": from });
            let reply = (control.call)(&control.socket, "mode-set", &params, gate).await;
            control.state.borrow_mut().switching = false;
            if control.finished.get() {
                return;
            }
            control.notice(match reply {
                Ok(reply) => match reply.get("status").and_then(serde_json::Value::as_str) {
                    Some("restarting") => {
                        format!("mode {name}: the daemon restarts; open sessions move when idle")
                    }
                    Some("restart-pending") => {
                        format!("mode {name} saved: restart the daemon to apply it")
                    }
                    Some("unchanged") => format!("already in mode {name}"),
                    _ => format!("mode {name}: {}", visible(&reply.to_string())),
                },
                Err(error) => format!("mode-set: {}", visible(&error)),
            });
            control.fetch();
        });
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    /// Shows `said` in the footer for `NOTICE_MS`; it replaces an armed
    /// switch prompt, so it disarms the switch too.
    fn notice(&self, said: String) {
        let mut state = self.state.borrow_mut();
        state.armed = None;
        state.notice = Some((said, (self.now)() + NOTICE_MS));
        drop(state);
        self.repaint();
    }

    /// Starts one timeline call unless one is in flight.
    fn timeline(self: &Rc<Self>) {
        let Some(journal) = &self.journal else {
            return;
        };
        if self.finished.get() {
            return;
        }
        let control = self.clone();
        if let Some(task) = journal.poll(self.socket.clone(), move || control.repaint()) {
            let mut tasks = self.tasks.borrow_mut();
            tasks.retain(|task| !task.is_finished());
            tasks.push(task);
        }
    }

    /// Keys the chunk; a lone Esc or an open paste held at its end is let go
    /// after its wait unless more input comes first.
    fn on_data(self: &Rc<Self>, chunk: &str) {
        if let Some(pause) = self.pause.take() {
            pause.abort();
        }
        let held = std::mem::take(&mut self.state.borrow_mut().held);
        let (keys, rest) = gather(&held, chunk);
        for key in &keys {
            if self.finished.get() {
                return;
            }
            self.key(key);
        }
        if self.finished.get() {
            return;
        }
        self.state.borrow_mut().held = rest.clone();
        let Some(wait) = held_wait(&rest) else {
            return;
        };
        let control = self.clone();
        self.pause
            .replace(Some(tokio::task::spawn_local(async move {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                control.state.borrow_mut().held.clear();
                for key in let_go(&rest) {
                    if control.finished.get() {
                        return;
                    }
                    control.key(&key);
                }
            })));
    }

    fn every(self: &Rc<Self>, ms: u64, tick: fn(&Rc<Self>)) -> JoinHandle<()> {
        let control = self.clone();
        tokio::task::spawn_local(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                tick(&control);
            }
        })
    }

    /// Ends the session once, from any key, signal, panic or failure.
    fn stop(&self, code: i32) {
        if self.finished.replace(true) {
            return;
        }
        self.open.store(false, Ordering::SeqCst);
        for task in self.tasks.take() {
            task.abort();
        }
        if let Some(pause) = self.pause.take() {
            pause.abort();
        }
        self.input.off_data();
        self.output.off_resize();
        self.output.off_failure();
        self.input.set_raw_mode(false);
        self.input.pause();
        self.output.write(LEAVE);
        self.code.send_replace(Some(code));
    }
}

pub struct RunningControl {
    control: Rc<Control>,
}

impl RunningControl {
    /// Resolves with the exit code once the session has ended.
    pub async fn done(&self) -> i32 {
        let mut receiver = self.control.code.subscribe();
        loop {
            if let Some(code) = *receiver.borrow_and_update() {
                return code;
            }
            if receiver.changed().await.is_err() {
                return 1;
            }
        }
    }

    pub fn stop(&self, code: i32) {
        self.control.stop(code);
    }
}

/// Enters the screen, draws, fetches and handles the keys and signals.
pub fn start_control(options: ControlOptions) -> RunningControl {
    let (code, _) = watch::channel(None);
    let mode = ColorMode::of(options.color, options.color && options.truecolor);
    let (columns, rows) = size_of(options.output.as_ref());
    let mut terminal = Terminal::with_options(
        FleetBackend::new(mode, terminal_size(columns, rows)),
        TerminalOptions {
            viewport: Viewport::Fullscreen,
        },
    )
    .expect("the fleet backend does not fail");
    terminal.clear().expect("the fleet backend does not fail");
    let now: NowFn = options.now.unwrap_or_else(|| Rc::new(now_ms));
    let control = Rc::new(Control {
        socket: options.socket,
        fetch: options.fetch.unwrap_or_else(default_fetch),
        series: options
            .series
            .unwrap_or_else(|| Rc::new(|socket, timeout| fetch_series(socket, timeout))),
        call: options.call.unwrap_or_else(default_call),
        browse: options.open.unwrap_or_else(default_open),
        presses: Cell::new(0),
        open: Arc::new(AtomicBool::new(true)),
        input: options.input,
        output: options.output,
        mode,
        finished: Cell::new(false),
        tasks: RefCell::default(),
        pause: RefCell::default(),
        journal: options.timeline.map(|call| Rc::new(Journal::new(call))),
        log_path: options.log_path.unwrap_or_else(log::default_path),
        state: RefCell::new(State {
            snapshot: None,
            fresh_at: now(),
            problem: None,
            inflight: false,
            activity: Activity::default(),
            held: String::new(),
            tab: Tab::default(),
            cursors: [0; Tab::ALL.len()],
            target: None,
            thread: None,
            inspecting: false,
            notice: None,
            terminal,
            desk: Desk::default(),
            armed: None,
            switching: false,
        }),
        now,
        code,
    });
    let failed = control.clone();
    control.output.on_failure(Rc::new(move || failed.stop(1)));
    for event in [BoardEvent::Sigint, BoardEvent::Sigterm, BoardEvent::Sighup] {
        let signalled = control.clone();
        (options.on)(event, Rc::new(move |_| signalled.stop(0)));
    }
    let panicked = control.clone();
    (options.on)(
        BoardEvent::UncaughtException,
        Rc::new(move |_| panicked.stop(1)),
    );
    control.input.set_raw_mode(true);
    let keyed = control.clone();
    control
        .input
        .on_data(Rc::new(move |chunk| keyed.on_data(chunk)));
    control.input.resume();
    control.output.write(ENTER);
    if control.finished.get() {
        return RunningControl { control };
    }
    let resized = control.clone();
    control.output.on_resize(Rc::new(move || {
        {
            let mut state = resized.state.borrow_mut();
            state
                .terminal
                .clear()
                .expect("the fleet backend does not fail");
            decide::resized(&mut state);
        }
        resized.repaint();
    }));
    let repaint = control.every(options.repaint_ms.unwrap_or(REPAINT_MS), |control| {
        control.repaint();
    });
    let fetch = control.every(
        options.fetch_every_ms.unwrap_or(FETCH_EVERY_MS),
        Control::fetch,
    );
    let series = control.every(
        options.series_every_ms.unwrap_or(SERIES_EVERY_MS),
        Control::poll_series,
    );
    control.tasks.borrow_mut().extend([repaint, fetch, series]);
    if control.journal.is_some() {
        let poll = control.every(
            options.timeline_every_ms.unwrap_or(TIMELINE_EVERY_MS),
            Control::timeline,
        );
        control.tasks.borrow_mut().push(poll);
    }
    control.repaint();
    control.fetch();
    control.timeline();
    control.poll_series();
    RunningControl { control }
}

/// Runs `future` in a `LocalSet` on a fresh current-thread runtime, then
/// shuts the runtime down without waiting for its blocking socket reads, so a
/// daemon that never answers cannot hold the shell after `q`.
pub fn on_local_runtime<T>(future: impl Future<Output = T>) -> std::io::Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    let value = local.block_on(&runtime, future);
    drop(local);
    runtime.shutdown_background();
    Ok(value)
}

/// `fleet control --once`: one fetch, then the rows as plain text at
/// `columns`, timed at the snapshot's `at`; exit 1 when there is no snapshot.
pub async fn once_text(socket: PathBuf, fetch: Option<FetchFn>, columns: usize) -> (String, i32) {
    let fetch = fetch.unwrap_or_else(default_fetch);
    let reply = fetch(&socket, Some(FETCH_DEADLINE_MS)).await;
    let (snapshot, problem) = match read(&socket, reply) {
        Ok(snapshot) => (Some(snapshot), None),
        Err(problem) => (None, Some(problem)),
    };
    let now = snapshot
        .as_ref()
        .and_then(|snapshot| parse_ms(&snapshot.at))
        .unwrap_or_else(now_ms);
    let rows = control_picture(&Look {
        snapshot: snapshot.as_ref(),
        fresh_at: now,
        now,
        problem: problem.as_ref(),
        width: columns,
        rows: None,
        activity: None,
    });
    let text: Vec<String> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(Part::text)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    (
        format!("{}\n", text.join("\n")),
        i32::from(snapshot.is_none()),
    )
}
