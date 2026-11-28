//! Where the timer's unsaved time is kept between sign-ins and launches, per user and server.
//!
//! - `timer.running` (PERS-7): the running timer in the Swift app's form ([`TimerStore`]), plus
//!   `userId` and `server`, the owner. Both apps ignore keys they don't know, so the Swift app
//!   still reads it. A record without an owner (written before owners were kept, or by the
//!   Swift app) is adopted by whoever signs in.
//! - `timer.unsaved`: JSON, one record per owner: their running timer when `timer.running`
//!   holds someone else's, and the stops that couldn't be saved to iTop (TMR-12).
//!
//! Another owner's records are never changed or removed: they're left for when they sign in.

use std::sync::Arc;

use itop_kit::{RunningTimer, SettingsStore, TimerEntry, TimerStore};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::prefs::MemoryPrefs;

/// The key of the per-owner records.
pub const UNSAVED_KEY: &str = "timer.unsaved";

/// A stop that couldn't be saved to iTop, kept to retry: what was timed, and on which ticket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedStop {
    pub timer: RunningTimer,
    pub entry: TimerEntry,
}

/// Who a record belongs to: a user id on a server (its base URL).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub user_id: String,
    pub server: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnerRecord {
    #[serde(flatten)]
    owner: Owner,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    running: Option<RunningTimer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    failed: Vec<FailedStop>,
}

/// One owner's view of the timer settings.
#[derive(Clone)]
pub struct TimerRecords {
    store: Arc<dyn SettingsStore>,
    owner: Owner,
}

impl TimerRecords {
    pub fn new(store: Arc<dyn SettingsStore>, owner: Owner) -> Self {
        TimerRecords { store, owner }
    }

    /// The owner's running timer and waiting stops. Adopts an ownerless `timer.running`.
    pub fn load(&self) -> (Option<RunningTimer>, Vec<FailedStop>) {
        let mine = self.mine();
        let running = match self.slot() {
            Slot::Mine(timer) => Some(timer),
            Slot::Ownerless(timer) => {
                self.write_slot(&timer);
                Some(timer)
            }
            Slot::Empty | Slot::Theirs => None,
        };
        let running = running.or_else(|| mine.as_ref().and_then(|r| r.running.clone()));
        (running, mine.map(|r| r.failed).unwrap_or_default())
    }

    /// Saves the running timer, or removes it with `None`. It goes in `timer.running` unless
    /// that holds someone else's.
    pub fn save_running(&self, timer: Option<&RunningTimer>) {
        let slot = self.slot();
        match (timer, &slot) {
            (Some(t), Slot::Theirs) => self.update_mine(|r| r.running = Some(t.clone())),
            (Some(t), _) => {
                self.write_slot(t);
                self.update_mine(|r| r.running = None);
            }
            (None, Slot::Theirs | Slot::Empty) => self.update_mine(|r| r.running = None),
            (None, Slot::Mine(_) | Slot::Ownerless(_)) => {
                self.store.set_string(TimerStore::KEY, None);
                self.update_mine(|r| r.running = None);
            }
        }
    }

    /// Replaces the owner's waiting stops.
    pub fn save_failed(&self, failed: &[FailedStop]) {
        self.update_mine(|r| r.failed = failed.to_vec());
    }

    fn slot(&self) -> Slot {
        let Some(text) = self.store.string(TimerStore::KEY) else {
            return Slot::Empty;
        };
        let Some(timer) = TimerStore::new(Arc::new(text_store(&text))).load() else {
            return Slot::Empty;
        };
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        match serde_json::from_value::<Owner>(value) {
            Ok(owner) if owner == self.owner => Slot::Mine(timer),
            Ok(_) => Slot::Theirs,
            Err(_) => Slot::Ownerless(timer),
        }
    }

    /// `timer.running` as [`TimerStore`] writes it, with the owner added.
    fn write_slot(&self, timer: &RunningTimer) {
        let scratch = Arc::new(MemoryPrefs::new());
        TimerStore::new(scratch.clone()).save(Some(timer));
        let Some(Value::Object(mut fields)) = scratch
            .string(TimerStore::KEY)
            .and_then(|t| serde_json::from_str(&t).ok())
        else {
            return;
        };
        fields.insert("userId".into(), self.owner.user_id.clone().into());
        fields.insert("server".into(), self.owner.server.clone().into());
        let text = Value::Object(fields).to_string();
        self.store.set_string(TimerStore::KEY, Some(&text));
    }

    fn records(&self) -> Vec<OwnerRecord> {
        self.store
            .string(UNSAVED_KEY)
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn mine(&self) -> Option<OwnerRecord> {
        self.records().into_iter().find(|r| r.owner == self.owner)
    }

    /// Changes the owner's record, leaving everyone else's as they were; an empty one goes.
    fn update_mine(&self, change: impl FnOnce(&mut OwnerRecord)) {
        let mut records = self.records();
        let before = serde_json::to_string(&records).ok();
        let i = match records.iter().position(|r| r.owner == self.owner) {
            Some(i) => i,
            None => {
                records.push(OwnerRecord {
                    owner: self.owner.clone(),
                    running: None,
                    failed: Vec::new(),
                });
                records.len() - 1
            }
        };
        change(&mut records[i]);
        if records[i].running.is_none() && records[i].failed.is_empty() {
            records.remove(i);
        }
        let after = serde_json::to_string(&records).ok();
        if after == before {
            return;
        }
        match after {
            Some(_) if records.is_empty() => self.store.set_string(UNSAVED_KEY, None),
            Some(text) => self.store.set_string(UNSAVED_KEY, Some(&text)),
            None => {}
        }
    }
}

enum Slot {
    Empty,
    Mine(RunningTimer),
    Ownerless(RunningTimer),
    Theirs,
}

/// A store holding just `timer.running`, for [`TimerStore`] to decode.
fn text_store(text: &str) -> MemoryPrefs {
    let store = MemoryPrefs::new();
    store.set_string(TimerStore::KEY, Some(text));
    store
}
