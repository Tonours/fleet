//! Contains a panic inside one socket call: the call answers an error, the
//! daemon stays up.
//!
//! The daemon's panic hook treats every panic as fatal. While a socket call is
//! polled this module sets a marker the hook reads ([`active_call`]), so the
//! hook logs that panic and returns instead of exiting; the unwind is caught
//! here and becomes an error reply. A panic anywhere else (loops, timers,
//! startup, a task a call spawned) runs with no marker and stays fatal.

use super::socket::{CallContext, CallError, CallResult, Handler, LocalFuture};
use serde_json::Value;
use std::cell::RefCell;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

/// What the caller reads when its call panicked.
pub const PANIC_MESSAGE: &str = "internal error: the call panicked";

thread_local! {
    static ACTIVE: RefCell<Option<Rc<str>>> = const { RefCell::new(None) };
}

/// The socket method being polled on this thread right now, if any.
pub fn active_call() -> Option<Rc<str>> {
    ACTIVE
        .try_with(|active| active.try_borrow().ok().and_then(|method| method.clone()))
        .ok()
        .flatten()
}

fn mark(method: Option<Rc<str>>) -> Option<Rc<str>> {
    ACTIVE.with(|active| active.replace(method))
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
        let polled = catch_unwind(AssertUnwindSafe(|| {
            if let Some((handler, params, context)) = this.start.take() {
                this.future = Some(handler(params, context));
            }
            this.future.as_mut().map(|future| future.as_mut().poll(cx))
        }));
        mark(previous);
        match polled {
            Ok(Some(poll)) => poll,
            Ok(None) | Err(_) => {
                let previous = mark(Some(Rc::clone(&this.method)));
                let abandoned = this.future.take();
                let _ = catch_unwind(AssertUnwindSafe(|| drop(abandoned)));
                mark(previous);
                Poll::Ready(Err(CallError::other(PANIC_MESSAGE)))
            }
        }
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

    #[tokio::test(flavor = "current_thread")]
    async fn a_ready_result_passes_through() {
        let handler = handler(|| Box::pin(async { Ok(Value::Bool(true)) }));
        let result = guarded("probe", &handler, None, context()).await;
        assert_eq!(result, Ok(Value::Bool(true)));
    }
}
