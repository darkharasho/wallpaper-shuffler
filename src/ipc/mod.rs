//! Line-delimited JSON protocol between the daemon and the `--window` process, plus the
//! per-HOME instance socket that carries both.

pub mod framing;
pub mod instance;
pub mod proto;
