//! Kept out of `api.rs`, where every type would be offered to Dart.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::api::AppUpdate;
use crate::frb_generated::StreamSink;

/// Passes changes on to the app, once it listens.
#[derive(Default)]
pub struct Updates {
    sink: Option<StreamSink<AppUpdate>>,
    /// The latest news about the connection, for those who start listening later.
    connection: Option<AppUpdate>,
}

impl Updates {
    pub fn listen(&mut self, sink: StreamSink<AppUpdate>) {
        self.sink = Some(sink);
        self.send(AppUpdate::Chats);
        if let Some(connection) = self.connection {
            self.send(connection);
        }
    }

    pub fn send(&mut self, update: AppUpdate) {
        if !matches!(
            update,
            AppUpdate::Chats | AppUpdate::NotSaved | AppUpdate::Call | AppUpdate::Unlinked
        ) {
            self.connection = Some(update);
        }
        if let Some(sink) = &self.sink {
            // Fails only while the app is closing.
            let _ = sink.add(update);
        }
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
