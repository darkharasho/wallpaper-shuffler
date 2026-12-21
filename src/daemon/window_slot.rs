//! The single window slot: which window process (if any) the daemon is waiting on or talking to.

pub type ConnId = u64;

/// A spawned window that has not attached within this long is considered lost.
pub const SPAWN_TIMEOUT_MS: i64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSlot {
    Empty,
    Spawning { pid: u32, since_ms: i64 },
    Attached { conn: ConnId, pid: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowAction {
    Spawn,
    Activate(ConnId),
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachAction {
    Accept,
    Reject(&'static str),
}

impl WindowSlot {
    pub fn on_show(&self, now: i64) -> ShowAction {
        match *self {
            WindowSlot::Empty => ShowAction::Spawn,
            WindowSlot::Spawning { since_ms, .. } if now - since_ms >= SPAWN_TIMEOUT_MS => {
                ShowAction::Spawn
            }
            WindowSlot::Spawning { .. } => ShowAction::Ignore,
            WindowSlot::Attached { conn, .. } => ShowAction::Activate(conn),
        }
    }

    pub fn on_spawned(&mut self, pid: u32, now: i64) {
        if !matches!(self, WindowSlot::Attached { .. }) {
            *self = WindowSlot::Spawning { pid, since_ms: now };
        }
    }

    pub fn on_attach(&mut self, conn: ConnId, pid: u32, version_ok: bool) -> AttachAction {
        if matches!(self, WindowSlot::Attached { .. }) {
            return AttachAction::Reject("window already open");
        }
        if !version_ok {
            return AttachAction::Reject("version mismatch");
        }
        *self = WindowSlot::Attached { conn, pid };
        AttachAction::Accept
    }

    /// True (and the slot empties) iff `conn` is the attached window.
    pub fn on_closed(&mut self, conn: ConnId) -> bool {
        match *self {
            WindowSlot::Attached { conn: c, .. } if c == conn => {
                *self = WindowSlot::Empty;
                true
            }
            _ => false,
        }
    }

    /// A spawned process that exited before attaching.
    pub fn on_process_exit(&mut self, pid: u32) {
        if matches!(*self, WindowSlot::Spawning { pid: p, .. } if p == pid) {
            *self = WindowSlot::Empty;
        }
    }

    pub fn attached(&self) -> Option<ConnId> {
        match *self {
            WindowSlot::Attached { conn, .. } => Some(conn),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_spawns_once_then_ignores_until_attach() {
        let mut s = WindowSlot::Empty;
        assert_eq!(s.on_show(0), ShowAction::Spawn);
        s.on_spawned(9, 0);
        assert_eq!(s.on_show(5_000), ShowAction::Ignore);
        assert_eq!(s.on_show(10_000), ShowAction::Spawn);
    }

    #[test]
    fn show_activates_attached_window() {
        let mut s = WindowSlot::Empty;
        assert_eq!(s.on_attach(4, 1, true), AttachAction::Accept);
        assert_eq!(s.on_show(0), ShowAction::Activate(4));
    }

    #[test]
    fn second_attach_rejected() {
        let mut s = WindowSlot::Empty;
        s.on_attach(1, 1, true);
        assert_eq!(
            s.on_attach(2, 2, true),
            AttachAction::Reject("window already open")
        );
        assert_eq!(s, WindowSlot::Attached { conn: 1, pid: 1 });
    }

    #[test]
    fn version_mismatch_rejected() {
        let mut s = WindowSlot::Empty;
        assert_eq!(
            s.on_attach(1, 1, false),
            AttachAction::Reject("version mismatch")
        );
        assert_eq!(s, WindowSlot::Empty);
    }

    #[test]
    fn spawned_process_exit_before_attach_empties_slot() {
        let mut s = WindowSlot::Empty;
        s.on_spawned(9, 0);
        s.on_process_exit(8);
        assert!(matches!(s, WindowSlot::Spawning { .. }));
        s.on_process_exit(9);
        assert_eq!(s, WindowSlot::Empty);
    }

    #[test]
    fn late_spawned_report_never_overwrites_an_attached_window() {
        let mut s = WindowSlot::Empty;
        s.on_attach(2, 5, true);
        s.on_spawned(9, 100);
        assert_eq!(s, WindowSlot::Attached { conn: 2, pid: 5 });
    }

    #[test]
    fn closed_only_for_the_attached_conn() {
        let mut s = WindowSlot::Empty;
        s.on_attach(3, 1, true);
        assert!(!s.on_closed(4));
        assert!(s.on_closed(3));
        assert_eq!(s, WindowSlot::Empty);
        s.on_spawned(9, 0);
        s.on_process_exit(77); // exit of an attached/unknown pid never touches Attached
        s.on_attach(5, 9, true);
        s.on_process_exit(9);
        assert_eq!(s, WindowSlot::Attached { conn: 5, pid: 9 });
    }
}
