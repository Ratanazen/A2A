//! Thread-safe pub/sub event bus with bounded redacted log buffer and async GTK UI channel.

use crate::models::LogEntry;
use crate::redaction::redact_text;
use async_channel::{Receiver, Sender};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub enum AppEvent {
    LogAdded(LogEntry),
    LogsCleared,
    AgentStateChanged(String),
    AuthProfileUpdated(String),
    TaskUpdated(String),
    WorkflowUpdated(String),
    A2AMessageRecorded,
    ApprovalGateChanged,
    WorkspaceChanged,
    WorkInvitesChanged,
    CliInfoUpdated,
    ModelsUpdated,
    SettingsChanged,
    SystemAlert { level: String, message: String },
}

#[derive(Clone)]
pub struct EventBus {
    inner: Arc<EventBusInner>,
}

struct EventBusInner {
    max_logs: usize,
    logs: Mutex<VecDeque<LogEntry>>,
    subscribers: Mutex<Vec<Sender<AppEvent>>>,
}

impl EventBus {
    pub fn new(max_logs: usize) -> Self {
        Self {
            inner: Arc::new(EventBusInner {
                max_logs,
                logs: Mutex::new(VecDeque::with_capacity(max_logs.min(1024))),
                subscribers: Mutex::new(Vec::new()),
            }),
        }
    }

    pub fn subscribe(&self) -> Receiver<AppEvent> {
        let (tx, rx) = async_channel::bounded(2048);
        if let Ok(mut subs) = self.inner.subscribers.lock() {
            subs.push(tx);
        }
        rx
    }

    pub fn publish(&self, event: AppEvent) {
        if let Ok(mut subs) = self.inner.subscribers.lock() {
            subs.retain(|tx| !tx.is_closed());
            for tx in subs.iter() {
                let _ = tx.try_send(event.clone());
            }
        }
    }

    pub fn emit_log(&self, entry: LogEntry) -> LogEntry {
        let safe = LogEntry {
            timestamp: entry.timestamp,
            agent_id: entry.agent_id,
            level: entry.level,
            message: redact_text(&entry.message),
            task_id: entry.task_id,
        };
        if let Ok(mut guard) = self.inner.logs.lock() {
            if guard.len() >= self.inner.max_logs {
                guard.pop_front();
            }
            guard.push_back(safe.clone());
        }
        self.publish(AppEvent::LogAdded(safe.clone()));
        safe
    }

    pub fn get_logs(
        &self,
        agent_filter: Option<&str>,
        level_filter: Option<&str>,
        search: Option<&str>,
    ) -> Vec<LogEntry> {
        let items: Vec<LogEntry> = self
            .inner
            .logs
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default();

        let needle = search.map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        items
            .into_iter()
            .filter(|e| match agent_filter {
                Some(a) if !a.is_empty() && a != "all" => e.agent_id == a,
                _ => true,
            })
            .filter(|e| match level_filter {
                Some(l) if !l.is_empty() && l != "ALL" => e.level == l,
                _ => true,
            })
            .filter(|e| {
                if needle.is_empty() {
                    true
                } else {
                    e.message.to_ascii_lowercase().contains(&needle)
                        || e.agent_id.to_ascii_lowercase().contains(&needle)
                }
            })
            .collect()
    }

    pub fn clear_logs(&self) {
        if let Ok(mut guard) = self.inner.logs.lock() {
            guard.clear();
        }
        self.publish(AppEvent::LogsCleared);
    }
}
