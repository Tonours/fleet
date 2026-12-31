//! Contains a panic inside one socket call: the call answers an error, the
//! daemon stays up.
//!
//! The daemon's panic hook treats every panic as fatal. While a socket call is
//! polled this module sets a marker the hook reads ([`active_call`]), so the
//! hook logs that panic and returns instead of exiting; the unwind is caught
//! here and becomes an error reply. A panic anywhere else (loops, timers,
//! startup, a task a call spawned) runs with no marker and stays fatal.

use super::socket::{CallContext, CallError, CallResult, Handler, LocalFuture};
use crate::health::SLOW;
use serde_json::Value;
use std::any::Any;
use std::cell::RefCell;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

/// What the caller reads when its call panicked.
pub const PANIC_MESSAGE: &str = "internal error: the call panicked";

thread_local! {
    static ACTIVE: RefCell<Option<Rc<str>>> = const { RefCell::new(None) };
    static SLOWEST: RefCell<Option<(Holder, Duration)>> = const { RefCell::new(None) };
}

/// A stall is named only when the longest single call poll lasted at least
/// `delay / ACCOUNTS_FOR`: a late tick is about as long as the poll that
/// blocked it, so a much shorter poll did not cause it.
const ACCOUNTS_FOR: u32 = 2;

/// What held the thread for one poll: a socket call or a named daemon loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    Call(Rc<str>),
    Loop(&'static str),
}

impl std::fmt::Display for Holder {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Call(method) => write!(out, "socket call {method}"),
            Self::Loop(name) => write!(out, "loop {name}"),
        }
    }
}

fn note_poll(holder: &Holder, took: Duration) {
    SLOWEST.with(|slowest| {
        let mut slowest = slowest.borrow_mut();
        if slowest.as_ref().is_none_or(|(_, longest)| took > *longest) {
            *slowest = Some((holder.clone(), took));
        }
    });
}

/// A long-lived daemon loop whose polls are timed under a static name.
/// It sets no panic marker: a panic in a loop stays fatal.
pub struct NamedLoop {
    name: &'static str,
    future: Pin<Box<dyn Future<Output = ()>>>,
}

/// Name a spawned loop so a stall it causes is attributed to it.
pub fn named_loop(name: &'static str, future: impl Future<Output = ()> + 'static) -> NamedLoop {
    NamedLoop {
        name,
        future: Box::pin(future),
    }
}

impl Future for NamedLoop {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let started = Instant::now();
        let result = self.future.as_mut().poll(cx);
        note_poll(&Holder::Loop(self.name), started.elapsed());
        result
    }
}

/// The call or loop whose single poll lasted longest since the last take, then reset.
pub fn take_slowest_poll() -> Option<(Holder, Duration)> {
    SLOWEST.with(|slowest| slowest.borrow_mut().take())
}

/// The log line for a probe that came `delay` late, naming the socket call or
/// daemon loop that held the thread when one accounts for it. `None` under the slow
/// threshold, the same one `runtime.loop_delay` counts as a timeout.
pub fn stall_line(delay: Duration, slowest: Option<(Holder, Duration)>) -> Option<String> {
    if delay < SLOW {
        return None;
    }
    let ms = delay.as_millis();
    Some(match slowest {
        Some((holder, took)) if took * ACCOUNTS_FOR >= delay => format!(
            "health: loop stalled {ms} ms; {holder} held one poll for {} ms",
            took.as_millis()
        ),
        _ => format!(
            "health: loop stalled {ms} ms; no socket call or named loop poll accounts for it \
             (an unnamed task or a blocking call outside any poll held it)"
        ),
    })
}

/// The socket method being polled on this thread right now, if any.
pub fn active_call() -> Option<Rc<str>> {
    ACTIVE
        .try_with(|active| active.try_borrow().ok().and_then(|method| method.clone()))
        .ok()
        .flatten()
}

/// What the daemon's panic hook does with one panic.
#[derive(Debug, PartialEq, Eq)]
pub enum PanicAction {
    /// A socket call panicked: log this line and keep running.
    Contain(String),
    /// Anywhere else: log `fatal: <message>` and exit 1.
    Fatal(String),
}

/// The message a panic payload carries: a `&str` or a `String`, else `panic`.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_string())
}

/// Decides one panic: contained while a socket call is polled, fatal otherwise.
pub fn panic_action(payload: &(dyn Any + Send), location: Option<&str>) -> PanicAction {
    let message = panic_message(payload);
    match active_call() {
        Some(method) => {
            let at = location.map_or_else(String::new, |at| format!(" at {at}"));
            PanicAction::Contain(format!("panic in socket call {method}: {message}{at}"))
        }
        None => PanicAction::Fatal(message),
    }
}

fn mark(method: Option<Rc<str>>) -> Option<Rc<str>> {
    ACTIVE.with(|active| active.replace(method))
}

/// Work a call hands to its own thread. A panic there is contained like one in
/// the call: `None`, and the daemon stays up.
pub(super) fn contained<T>(method: &'static str, work: impl FnOnce() -> T) -> Option<T> {
    let previous = mark(Some(Rc::from(method)));
    let done = catch_unwind(AssertUnwindSafe(work)).ok();
    mark(previous);
    done
}

/// One handler call. The marker is set only while this future is polled, and
/// the handler is invoked inside the first poll so a panic before it returns
/// its future is contained too.
pub struct GuardedCall {
    method: Rc<str>,
    start: Option<(Handler, Option<Value>, CallContext)>,
    future: Option<LocalFuture<'static, CallResult<Value>>>,
}

pub fn guarded(
    method: &str,
    handler: &Handler,
    params: Option<Value>,
    context: CallContext,
) -> GuardedCall {
    GuardedCall {
        method: Rc::from(method),
        start: Some((Rc::clone(handler), params, context)),
        future: None,
    }
}

impl Future for GuardedCall {
    type Output = CallResult<Value>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let previous = mark(Some(Rc::clone(&this.method)));
        let started = Instant::now();
        let polled = catch_unwind(AssertUnwindSafe(|| {
            if let Some((handler, params, context)) = this.start.take() {
                this.future = Some(handler(params, context));
            }
            this.future.as_mut().map(|future| future.as_mut().poll(cx))
        }));
        mark(previous);
        let holder = Holder::Call(Rc::clone(&this.method));
        let result = match polled {
            Ok(Some(poll)) => poll,
            Ok(None) | Err(_) => {
                let previous = mark(Some(Rc::clone(&this.method)));
                let abandoned = this.future.take();
                let _ = catch_unwind(AssertUnwindSafe(|| drop(abandoned)));
                mark(previous);
                Poll::Ready(Err(CallError::other(PANIC_MESSAGE)))
            }
        };
        note_poll(&holder, started.elapsed());
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::run::AbortSignal;
    use crate::peer::caller::Caller;

    fn context() -> CallContext {
        CallContext {
            caller: Rc::new(|| Caller::Unknown {
                reason: "test".into(),
            }),
            signal: Rc::new(AbortSignal::default()),
            late: false,
            since: Instant::now(),
        }
    }

    fn handler(body: impl Fn() -> LocalFuture<'static, CallResult<Value>> + 'static) -> Handler {
        Rc::new(move |_, _| body())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panic_in_the_future_becomes_an_error_and_clears_the_marker() {
        let handler = handler(|| Box::pin(async { panic!("boom") }));
        let result = guarded("probe", &handler, None, context()).await;
        assert_eq!(result, Err(CallError::other(PANIC_MESSAGE)));
        assert!(active_call().is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panic_before_the_future_exists_is_contained_too() {
        let handler = handler(|| panic!("boom"));
        let result = guarded("probe", &handler, None, context()).await;
        assert_eq!(result, Err(CallError::other(PANIC_MESSAGE)));
        assert!(active_call().is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_marker_names_the_method_only_while_the_call_is_polled() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let handler = {
            let seen = Rc::clone(&seen);
            handler(move || {
                let seen = Rc::clone(&seen);
                Box::pin(async move {
                    seen.borrow_mut().push(active_call());
                    tokio::task::yield_now().await;
                    seen.borrow_mut().push(active_call());
                    Ok(Value::Null)
                })
            })
        };
        let mut call = guarded("probe", &handler, None, context());
        assert!(active_call().is_none());
        let mut cx = Context::from_waker(std::task::Waker::noop());
        assert!(Pin::new(&mut call).poll(&mut cx).is_pending());
        assert!(active_call().is_none(), "idle between polls");
        assert!(Pin::new(&mut call).poll(&mut cx).is_ready());
        assert_eq!(
            *seen.borrow(),
            vec![Some(Rc::from("probe")), Some(Rc::from("probe"))]
        );
    }

    #[test]
    fn a_panic_while_a_call_is_polled_is_contained_with_its_method_and_place() {
        let previous = mark(Some(Rc::from("probe")));
        let text: Box<dyn Any + Send> = Box::new("boom");
        let owned: Box<dyn Any + Send> = Box::new(String::from("bang"));
        let other: Box<dyn Any + Send> = Box::new(7_u8);
        let seen = [
            panic_action(&*text, Some("a.rs:1:2")),
            panic_action(&*owned, None),
            panic_action(&*other, None),
        ];
        mark(previous);
        assert_eq!(
            seen,
            [
                PanicAction::Contain("panic in socket call probe: boom at a.rs:1:2".into()),
                PanicAction::Contain("panic in socket call probe: bang".into()),
                PanicAction::Contain("panic in socket call probe: panic".into()),
            ]
        );
    }

    #[test]
    fn a_panic_outside_a_call_is_fatal_with_the_payload_message() {
        assert!(active_call().is_none());
        let text: Box<dyn Any + Send> = Box::new("boom");
        let owned: Box<dyn Any + Send> = Box::new(String::from("bang"));
        let other: Box<dyn Any + Send> = Box::new(7_u8);
        assert_eq!(
            panic_action(&*text, Some("a.rs:1:2")),
            PanicAction::Fatal("boom".into())
        );
        assert_eq!(
            panic_action(&*owned, None),
            PanicAction::Fatal("bang".into())
        );
        assert_eq!(
            panic_action(&*other, None),
            PanicAction::Fatal("panic".into())
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_ready_result_passes_through() {
        let handler = handler(|| Box::pin(async { Ok(Value::Bool(true)) }));
        let result = guarded("probe", &handler, None, context()).await;
        assert_eq!(result, Ok(Value::Bool(true)));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_longest_poll_is_kept_by_method_until_taken() {
        take_slowest_poll();
        let blocking = handler(|| {
            Box::pin(async {
                std::thread::sleep(Duration::from_millis(30));
                Ok(Value::Null)
            })
        });
        let quick = handler(|| Box::pin(async { Ok(Value::Null) }));
        guarded("blocking", &blocking, None, context())
            .await
            .unwrap();
        guarded("quick", &quick, None, context()).await.unwrap();
        let (holder, took) = take_slowest_poll().unwrap();
        assert_eq!(holder, Holder::Call(Rc::from("blocking")));
        assert!(took >= Duration::from_millis(30));
        assert!(take_slowest_poll().is_none());
    }

    #[test]
    fn a_stall_is_named_only_when_a_call_poll_accounts_for_it() {
        let call = |ms| Some((Holder::Call(Rc::from("probe")), Duration::from_millis(ms)));
        assert_eq!(stall_line(Duration::from_millis(999), call(999)), None);
        let named = stall_line(Duration::from_millis(1_200), call(1_100)).unwrap();
        assert!(named.contains("socket call probe held one poll for 1100 ms"));
        let edge = stall_line(Duration::from_millis(1_200), call(600)).unwrap();
        assert!(edge.contains("socket call probe"));
        let other = stall_line(Duration::from_millis(1_200), call(599)).unwrap();
        assert!(other.contains("no socket call or named loop poll accounts for it"));
        assert!(!other.contains("probe"));
        let idle = stall_line(Duration::from_millis(1_200), None).unwrap();
        assert!(idle.contains("no socket call or named loop poll accounts for it"));
    }

    #[test]
    fn a_stall_names_the_loop_that_held_the_poll() {
        let line = stall_line(
            Duration::from_millis(1_200),
            Some((Holder::Loop("ticks"), Duration::from_millis(1_100))),
        )
        .unwrap();
        assert!(line.contains("loop ticks held one poll for 1100 ms"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_named_loop_records_its_longest_poll_and_stays_unmarked() {
        take_slowest_poll();
        named_loop("sweeper", async {
            std::thread::sleep(Duration::from_millis(30));
            assert!(active_call().is_none());
            tokio::task::yield_now().await;
        })
        .await;
        let (holder, took) = take_slowest_poll().unwrap();
        assert_eq!(holder, Holder::Loop("sweeper"));
        assert!(took >= Duration::from_millis(30));
    }
}
