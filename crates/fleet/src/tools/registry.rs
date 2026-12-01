//! Port of `src/tools/registry.ts`: what a tool is to the daemon.
//!
//! The TS tool methods are `async`; here they return boxed local futures
//! (the daemon is single-threaded, so no `Send`), and a thrown `Error` is a
//! `ToolError` carrying its message.

use crate::storage::db::Precondition;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

/// What `async` TS methods return, without naming a runtime.
pub type LocalFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// A tool method that threw: the `Error` message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError(pub String);

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ToolError {}

/// `CheckResult`: `"ok"` or `{ failed }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    Ok,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyResult {
    pub external_ref: String,
}

/// `ReconcileResult`: an applied effect, `"absent"` or `"cannot-tell"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileResult {
    Applied(ApplyResult),
    Absent,
    CannotTell,
}

/// `EffectTool`. `reconcile` is optional in TS (`reconcile?`): the default
/// returns `None`, an implementation returns `Some(future)`. Whether a tool
/// reconciles is `reconcile(..).is_some()`; building the future runs nothing.
pub trait EffectTool {
    fn name(&self) -> &str;

    fn check<'a>(
        &'a self,
        args: &'a Value,
        preconditions: &'a [Precondition],
    ) -> LocalFuture<'a, Result<CheckResult, ToolError>>;

    fn apply<'a>(
        &'a self,
        args: &'a Value,
        marker: &'a str,
    ) -> LocalFuture<'a, Result<ApplyResult, ToolError>>;

    fn reconcile<'a>(
        &'a self,
        _args: &'a Value,
        _marker: &'a str,
    ) -> Option<LocalFuture<'a, Result<ReconcileResult, ToolError>>> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Read,
    Effect,
}

/// `ToolEntry`: a read tool (a name) or an effect tool.
#[derive(Clone)]
pub enum ToolEntry {
    Read { name: String },
    Effect(Rc<dyn EffectTool>),
}

impl ToolEntry {
    pub fn name(&self) -> &str {
        match self {
            ToolEntry::Read { name } => name,
            ToolEntry::Effect(tool) => tool.name(),
        }
    }

    pub fn kind(&self) -> ToolKind {
        match self {
            ToolEntry::Read { .. } => ToolKind::Read,
            ToolEntry::Effect(_) => ToolKind::Effect,
        }
    }
}

/// `ToolRegistry`: tool name to entry.
pub type ToolRegistry = HashMap<String, ToolEntry>;

/// `builtinTools`: empty until a tool ships.
pub fn builtin_tools() -> ToolRegistry {
    ToolRegistry::new()
}
