use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use serde::Deserialize;
use tauri::async_runtime::Mutex;
use uuid::Uuid;

const MIN_POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);
const MAX_POLL_INTERVAL: Duration = Duration::from_secs(10 * 60);
const MAX_ERROR_BACKOFF: Duration = Duration::from_secs(60 * 60);
const MAX_BACKOFF_JITTER: Duration = Duration::from_secs(60);
const RECONNECT_JITTER: Duration = Duration::from_secs(5 * 60);
const POLL_TIMEOUT: Duration = Duration::from_secs(30);
const MIN_DISPATCH_GAP: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PollOutcome {
    Success,
    Error,
    SessionExpired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollCompletion {
    Success,
    Error { retry_after: Duration },
    SessionExpired,
}

#[derive(Clone, Copy, Debug)]
pub struct PollRequest {
    pub account_id: Uuid,
    pub poll_id: Uuid,
}

pub struct MessagePoller {
    state: Mutex<PollingState>,
}

impl Default for MessagePoller {
    fn default() -> Self {
        Self {
            state: Mutex::new(PollingState {
                online: true,
                ..PollingState::default()
            }),
        }
    }
}

impl MessagePoller {
    pub async fn claim_due(&self, account_ids: &[Uuid], now: Instant) -> Option<PollRequest> {
        self.state.lock().await.claim_due(account_ids, now)
    }

    pub async fn complete(
        &self,
        account_id: Uuid,
        poll_id: Uuid,
        outcome: PollOutcome,
        now: Instant,
    ) -> Option<PollCompletion> {
        self.state
            .lock()
            .await
            .complete(account_id, poll_id, outcome, now)
    }

    pub async fn expire_timed_out(&self, now: Instant) -> Option<(Uuid, Duration)> {
        self.state.lock().await.expire_timed_out(now)
    }

    pub async fn remove_account(&self, account_id: Uuid) {
        self.state.lock().await.remove_account(account_id);
    }

    pub async fn set_online(&self, online: bool, now: Instant) {
        self.state.lock().await.set_online(online, now);
    }

    pub async fn note_success(&self, account_id: Uuid, now: Instant) {
        self.state.lock().await.note_success(account_id, now);
    }

    pub async fn status(&self, account_ids: &[Uuid]) -> (bool, HashSet<Uuid>) {
        let state = self.state.lock().await;
        let expired = account_ids
            .iter()
            .filter(|id| {
                state
                    .accounts
                    .get(id)
                    .is_some_and(|account| account.session_expired)
            })
            .copied()
            .collect();
        (state.online, expired)
    }
}

#[derive(Default)]
struct PollingState {
    online: bool,
    accounts: HashMap<Uuid, AccountPollState>,
    active: Option<ActivePoll>,
    next_dispatch_at: Option<Instant>,
}

struct AccountPollState {
    due_at: Instant,
    failures: u32,
    session_expired: bool,
}

struct ActivePoll {
    account_id: Uuid,
    poll_id: Uuid,
    started_at: Instant,
}

impl PollingState {
    fn claim_due(&mut self, account_ids: &[Uuid], now: Instant) -> Option<PollRequest> {
        self.synchronize_accounts(account_ids, now);
        if !self.online
            || self.active.is_some()
            || self.next_dispatch_at.is_some_and(|due_at| now < due_at)
        {
            return None;
        }

        let account_id = self
            .accounts
            .iter()
            .filter(|(_, account)| !account.session_expired && account.due_at <= now)
            .min_by_key(|(_, account)| account.due_at)
            .map(|(id, _)| *id)?;
        let poll_id = Uuid::new_v4();
        self.active = Some(ActivePoll {
            account_id,
            poll_id,
            started_at: now,
        });
        self.next_dispatch_at = Some(now + MIN_DISPATCH_GAP);

        Some(PollRequest {
            account_id,
            poll_id,
        })
    }

    fn complete(
        &mut self,
        account_id: Uuid,
        poll_id: Uuid,
        outcome: PollOutcome,
        now: Instant,
    ) -> Option<PollCompletion> {
        let active = self.active.as_ref()?;
        if active.account_id != account_id || active.poll_id != poll_id {
            return None;
        }
        self.active = None;
        let account = self.accounts.get_mut(&account_id)?;

        Some(match outcome {
            PollOutcome::Success => {
                account.failures = 0;
                account.session_expired = false;
                account.due_at = now + poll_interval();
                PollCompletion::Success
            }
            PollOutcome::Error => {
                account.failures = account.failures.saturating_add(1);
                let retry_after = error_backoff(account.failures);
                account.due_at = now + retry_after;
                PollCompletion::Error { retry_after }
            }
            PollOutcome::SessionExpired => {
                account.session_expired = true;
                account.due_at = now + MAX_POLL_INTERVAL;
                PollCompletion::SessionExpired
            }
        })
    }

    fn expire_timed_out(&mut self, now: Instant) -> Option<(Uuid, Duration)> {
        let active = self.active.as_ref()?;
        if now.duration_since(active.started_at) < POLL_TIMEOUT {
            return None;
        }
        let account_id = active.account_id;
        let poll_id = active.poll_id;
        match self.complete(account_id, poll_id, PollOutcome::Error, now)? {
            PollCompletion::Error { retry_after } => Some((account_id, retry_after)),
            _ => None,
        }
    }

    fn remove_account(&mut self, account_id: Uuid) {
        self.accounts.remove(&account_id);
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.account_id == account_id)
        {
            self.active = None;
        }
    }

    fn set_online(&mut self, online: bool, now: Instant) {
        if self.online == online {
            return;
        }
        self.online = online;
        if online {
            for account in self.accounts.values_mut() {
                if !account.session_expired && account.due_at <= now {
                    account.due_at = now + random_duration(Duration::ZERO, RECONNECT_JITTER);
                }
            }
        }
    }

    fn note_success(&mut self, account_id: Uuid, now: Instant) {
        let account = self
            .accounts
            .entry(account_id)
            .or_insert_with(|| AccountPollState {
                due_at: now + poll_interval(),
                failures: 0,
                session_expired: false,
            });
        account.failures = 0;
        account.session_expired = false;
        account.due_at = now + poll_interval();
    }

    fn synchronize_accounts(&mut self, account_ids: &[Uuid], now: Instant) {
        self.accounts.retain(|id, _| account_ids.contains(id));
        if self
            .active
            .as_ref()
            .is_some_and(|active| !account_ids.contains(&active.account_id))
        {
            self.active = None;
        }
        for id in account_ids {
            self.accounts
                .entry(*id)
                .or_insert_with(|| AccountPollState {
                    due_at: now + poll_interval(),
                    failures: 0,
                    session_expired: false,
                });
        }
    }
}

fn poll_interval() -> Duration {
    random_duration(MIN_POLL_INTERVAL, MAX_POLL_INTERVAL)
}

fn error_backoff(failures: u32) -> Duration {
    let exponent = failures.saturating_sub(1).min(4);
    let base_seconds = 300_u64.saturating_mul(1_u64 << exponent);
    let base = Duration::from_secs(base_seconds).min(MAX_ERROR_BACKOFF);
    base.saturating_add(random_duration(
        Duration::ZERO,
        MAX_BACKOFF_JITTER.min(MAX_ERROR_BACKOFF.saturating_sub(base)),
    ))
}

fn random_duration(min: Duration, max: Duration) -> Duration {
    let range = max.saturating_sub(min).as_secs().saturating_add(1);
    let offset = Uuid::new_v4().as_u128() % u128::from(range);
    min + Duration::from_secs(offset as u64)
}

#[cfg(test)]
mod tests {
    use super::{
        error_backoff, poll_interval, PollCompletion, PollOutcome, PollingState, RECONNECT_JITTER,
    };
    use std::time::{Duration, Instant};
    use uuid::Uuid;

    #[test]
    fn normal_poll_interval_stays_between_five_and_ten_minutes() {
        for _ in 0..100 {
            assert!(
                (Duration::from_secs(300)..=Duration::from_secs(600)).contains(&poll_interval())
            );
        }
    }

    #[test]
    fn schedules_only_one_poll_and_applies_exponential_backoff() {
        let now = Instant::now();
        let id = Uuid::new_v4();
        let mut state = PollingState {
            online: true,
            ..PollingState::default()
        };
        state.synchronize_accounts(&[id], now);
        state
            .accounts
            .get_mut(&id)
            .expect("account scheduled")
            .due_at = now;

        let request = state.claim_due(&[id], now).expect("poll due");
        assert!(state.claim_due(&[id], now).is_none());
        assert!(state
            .complete(Uuid::new_v4(), request.poll_id, PollOutcome::Error, now)
            .is_none());
        assert_eq!(
            state.complete(id, request.poll_id, PollOutcome::Error, now),
            Some(PollCompletion::Error {
                retry_after: state.accounts[&id].due_at.duration_since(now)
            })
        );
        assert!((Duration::from_secs(300)..=Duration::from_secs(360))
            .contains(&state.accounts[&id].due_at.duration_since(now)));
        assert!((Duration::from_secs(300)..=Duration::from_secs(360)).contains(&error_backoff(1)));
        assert!((Duration::from_secs(600)..=Duration::from_secs(660)).contains(&error_backoff(2)));
    }

    #[test]
    fn session_expired_account_waits_for_a_successful_manual_list_request() {
        let now = Instant::now();
        let id = Uuid::new_v4();
        let mut state = PollingState {
            online: true,
            ..PollingState::default()
        };
        state.synchronize_accounts(&[id], now);
        state
            .accounts
            .get_mut(&id)
            .expect("account scheduled")
            .due_at = now;

        let request = state.claim_due(&[id], now).expect("poll due");
        assert_eq!(
            state.complete(id, request.poll_id, PollOutcome::SessionExpired, now),
            Some(PollCompletion::SessionExpired)
        );
        assert!(state
            .claim_due(&[id], now + Duration::from_secs(3600))
            .is_none());

        state.note_success(id, now + Duration::from_secs(3600));
        state
            .accounts
            .get_mut(&id)
            .expect("account scheduled")
            .due_at = now;
        assert!(state
            .claim_due(&[id], now + Duration::from_secs(3600))
            .is_some());
    }

    #[test]
    fn polling_pauses_offline_and_resumes_with_jitter() {
        let now = Instant::now();
        let id = Uuid::new_v4();
        let mut state = PollingState {
            online: true,
            ..PollingState::default()
        };
        state.synchronize_accounts(&[id], now);
        state
            .accounts
            .get_mut(&id)
            .expect("account scheduled")
            .due_at = now;
        state.set_online(false, now);
        assert!(state.claim_due(&[id], now).is_none());

        state.set_online(true, now + Duration::from_secs(1));
        assert!(state
            .claim_due(&[id], now + Duration::from_secs(1))
            .is_none());
        assert!(state
            .claim_due(
                &[id],
                now + Duration::from_secs(1) + RECONNECT_JITTER + Duration::from_secs(1)
            )
            .is_some());
    }
}
