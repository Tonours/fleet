//! Not a TS file: the small async helpers the daemon needs where the TS
//! leans on promises. The daemon is single-threaded (`current_thread` plus a
//! `LocalSet`), so none of this is `Send`.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use tokio::sync::watch;

/// A promise that settles once: wait on it from any number of tasks.
#[derive(Clone)]
pub struct Done(Rc<watch::Sender<bool>>);

impl Default for Done {
    fn default() -> Self {
        Self::new()
    }
}

impl Done {
    pub fn new() -> Self {
        Self(Rc::new(watch::channel(false).0))
    }

    pub fn finished() -> Self {
        let done = Self::new();
        done.finish();
        done
    }

    pub fn finish(&self) {
        self.0.send_replace(true);
    }

    pub fn is_done(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn wait(&self) {
        let mut receiver = self.0.subscribe();
        let _ = receiver.wait_for(|done| *done).await;
    }
}

struct FinishOnDrop(Done);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        self.0.finish();
    }
}

/// Run `future` on the local set; the returned [`Done`] settles when it ends
/// (or is dropped by a runtime shutdown).
pub fn spawn_tracked<F>(future: F) -> Done
where
    F: Future<Output = ()> + 'static,
{
    let done = Done::new();
    let guard = FinishOnDrop(done.clone());
    tokio::task::spawn_local(async move {
        future.await;
        drop(guard);
    });
    done
}

/// Like [`spawn_tracked`], but the future runs its synchronous prefix at
/// once, as the body of a JS `async` function does, before the caller
/// continues.
pub fn spawn_eager<F>(future: F) -> Done
where
    F: Future<Output = ()> + 'static,
{
    let mut future: Pin<Box<dyn Future<Output = ()>>> = Box::pin(future);
    let mut context = Context::from_waker(Waker::noop());
    if let Poll::Ready(()) = future.as_mut().poll(&mut context) {
        return Done::finished();
    }
    spawn_tracked(future)
}

/// A late-bound dependency, for the circular wiring the TS does with
/// closures over `let` bindings.
pub struct Slot<T: ?Sized>(RefCell<Option<Rc<T>>>);

impl<T: ?Sized> Default for Slot<T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T: ?Sized> Slot<T> {
    pub fn set(&self, value: Rc<T>) {
        *self.0.borrow_mut() = Some(value);
    }

    pub fn get(&self) -> Option<Rc<T>> {
        self.0.borrow().clone()
    }
}

pub async fn read_harness_files<T: Send + 'static>(
    read: impl FnOnce() -> T + Send + 'static,
) -> super::socket::CallResult<T> {
    use super::socket::CallError;
    static READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let permit = READS
        .acquire()
        .await
        .map_err(|_| CallError::other("harness file reader is closed"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    })
    .await
    .map_err(|error| CallError::other(format!("harness file reader: {error}")))
}
