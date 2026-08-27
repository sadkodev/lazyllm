//! Background task queue and user-profile context.
//!
//! Owns the `bg_tx: Option<Sender<BgTask>>` channel used to dispatch
//! background indexing work, and the optional `user_profile_ctx` string
//! injected into the system prompt.

use tokio::sync::mpsc;

use crate::background::task::BgTask;

pub struct BackgroundTaskQueue {
    tx: Option<mpsc::Sender<BgTask>>,
    user_profile_ctx: Option<String>,
}

impl BackgroundTaskQueue {
    #[must_use]
    pub fn new() -> Self {
        Self { tx: None, user_profile_ctx: None }
    }

    pub fn attach(&mut self, tx: mpsc::Sender<BgTask>) {
        self.tx = Some(tx);
    }

    #[must_use]
    pub fn tx(&self) -> Option<&mpsc::Sender<BgTask>> {
        self.tx.as_ref()
    }

    pub fn enqueue(&self, task: BgTask) {
        if let Some(ref tx) = self.tx {
            let _ = tx.try_send(task);
        }
    }

    pub fn set_user_profile_ctx(&mut self, ctx: String) {
        self.user_profile_ctx = Some(ctx);
    }

    #[must_use]
    pub fn user_profile_ctx(&self) -> Option<&str> {
        self.user_profile_ctx.as_deref()
    }
}

impl Default for BackgroundTaskQueue {
    fn default() -> Self {
        Self::new()
    }
}
