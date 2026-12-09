use fleet::daemon::daemon::{EventStep, event_step};
use fleet::storage::db::EventKind;

// it: maps each typed (kind, action) to its step and refuses the rest
#[test]
fn maps_each_typed_action_to_its_step() {
    assert_eq!(
        event_step(EventKind::Pane, "handover"),
        Some(EventStep::Handover)
    );
    assert_eq!(
        event_step(EventKind::Thread, "retry"),
        Some(EventStep::Relaunch)
    );
    assert_eq!(
        event_step(EventKind::Ticket, "retry"),
        Some(EventStep::RetryTicket)
    );
    assert_eq!(
        event_step(EventKind::Red, "start"),
        Some(EventStep::StartThread)
    );
    assert_eq!(
        event_step(EventKind::Ready, "ready"),
        Some(EventStep::MarkReady)
    );
    assert_eq!(
        event_step(EventKind::Budget, "extend"),
        Some(EventStep::Extend)
    );
    for kind in [EventKind::Pane, EventKind::Thread, EventKind::Budget] {
        assert_eq!(event_step(kind, "resolve"), Some(EventStep::Resolve));
    }
    assert_eq!(event_step(EventKind::Pane, "retry"), None);
    assert_eq!(event_step(EventKind::Thread, "handover"), None);
    assert_eq!(event_step(EventKind::Report, "start"), None);
}
