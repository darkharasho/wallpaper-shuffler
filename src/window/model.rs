//! The window's mirror of the daemon's state.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Context, Task};

use super::client::CoreClient;
use crate::core::CurrentRecord;
use crate::core::library::WallpaperItem;
use crate::ipc::proto::{AppSnapshot, ClientMsg, Command, DaemonMsg, WindowMemory};

const LOST: &str = "Lost connection to Wallpaper Shuffler";

pub struct ClientModel {
    /// Latest snapshot; `library` is always `None` (see `library`).
    pub snap: AppSnapshot,
    pub library: Arc<Vec<WallpaperItem>>,
    pub current: Option<CurrentRecord>,
    client: CoreClient,
    pending: HashMap<u64, async_channel::Sender<Result<(), String>>>,
}

impl ClientModel {
    pub fn new(client: CoreClient, mut snap: AppSnapshot) -> Self {
        let library = snap
            .library
            .take()
            .map(|items| Arc::new(items.into_iter().map(WallpaperItem::from).collect()))
            .unwrap_or_default();
        let current = snap.current.clone().map(CurrentRecord::from);
        Self { snap, library, current, client, pending: HashMap::new() }
    }

    /// Sends the command and resolves when its `Reply` arrives (or the connection is lost).
    pub fn command(&mut self, cmd: Command, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let id = self.client.next_id();
        let (tx, rx) = async_channel::bounded(1);
        if let Err(e) = self.client.send(&ClientMsg::Command { id, cmd }) {
            eprintln!("wallpaper-shuffler: send failed: {e}");
            let _ = tx.try_send(Err(LOST.to_string()));
        } else {
            self.pending.insert(id, tx);
        }
        cx.spawn(async move |_, _| rx.recv().await.unwrap_or_else(|_| Err(LOST.to_string())))
    }

    pub fn apply_msg(&mut self, msg: DaemonMsg, cx: &mut Context<Self>) {
        match msg {
            DaemonMsg::Snapshot { snapshot } | DaemonMsg::Welcome { snapshot, .. } => {
                self.apply_snapshot(snapshot);
            }
            DaemonMsg::ThumbReady { path, thumb } => self.apply_thumb(&path, &thumb),
            DaemonMsg::Reply { id, error } => {
                if let Some(tx) = self.pending.remove(&id) {
                    let _ = tx.try_send(error.map_or(Ok(()), Err));
                }
            }
            DaemonMsg::Activate | DaemonMsg::Reject { .. } => {}
        }
        cx.notify();
    }

    fn apply_snapshot(&mut self, mut snapshot: AppSnapshot) {
        if let Some(items) = snapshot.library.take() {
            self.library = Arc::new(items.into_iter().map(WallpaperItem::from).collect());
        }
        self.current = snapshot.current.clone().map(CurrentRecord::from);
        self.snap = snapshot;
    }

    fn apply_thumb(&mut self, path: &str, thumb: &str) {
        let path = std::path::Path::new(path);
        let thumb = std::path::PathBuf::from(thumb);
        if let Some(pos) = self.library.iter().position(|i| i.path == path) {
            Arc::make_mut(&mut self.library)[pos].thumb = Some(thumb.clone());
        }
        if let Some(c) = self.current.as_mut().filter(|c| c.path == path) {
            c.thumb = Some(thumb);
        }
    }

    /// The daemon connection ended: every pending command fails.
    pub fn connection_lost(&mut self, cx: &mut Context<Self>) {
        for (_, tx) in self.pending.drain() {
            let _ = tx.try_send(Err(LOST.to_string()));
        }
        cx.notify();
    }

    /// Blocking write of `Detach`, the last line before the process exits.
    pub fn detach(&self, memory: WindowMemory) {
        if let Err(e) = self.client.send(&ClientMsg::Detach { memory }) {
            eprintln!("wallpaper-shuffler: detach failed: {e}");
        }
    }
}
