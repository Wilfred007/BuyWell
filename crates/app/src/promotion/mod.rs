//! Application use cases for the promotion leaderboard.
//!
//! [`RecordActivityEvent`] is the post-commit side effect other bounded
//! contexts' use cases call into (never inside their own transaction, and
//! never allowed to fail the caller — see its own doc). [`GetPromotionLeaderboard`]
//! is the admin-facing read.

mod get_leaderboard;
#[cfg(test)]
pub mod testing;

pub use get_leaderboard::GetPromotionLeaderboard;

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::promotion::{ActivityActionType, ActivityEvent, ActivityEventRepository};

/// Records one occurrence of a qualifying promotion action, enforcing that
/// action's daily anti-farming cap first.
///
/// Every call site is a post-commit side effect of some other use case
/// (sending a message, completing an order, ...) — `record` therefore
/// never returns a `Result`. A failure to check the cap or write the event
/// is logged and swallowed: the promotion leaderboard being briefly wrong
/// is an acceptable cost, failing the underlying action the caller was
/// actually trying to do is not.
pub struct RecordActivityEvent {
    activity: Arc<dyn ActivityEventRepository>,
    clock: Arc<dyn Clock>,
}

impl RecordActivityEvent {
    /// Build the recorder over the given repository and clock.
    pub fn new(activity: Arc<dyn ActivityEventRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { activity, clock }
    }

    /// Record one occurrence of `action` for `user_id`, unless `action`'s
    /// daily cap is already reached for `user_id` today.
    pub async fn record(&self, user_id: UserId, action: ActivityActionType) {
        let now = self.clock.now();

        if let Some(cap) = action.daily_cap() {
            match self.activity.count_on_day(user_id, action, now).await {
                Ok(count) if count >= cap => return,
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(
                        %error,
                        action = action.as_str(),
                        %user_id,
                        "failed to check promotion activity daily cap"
                    );
                    return;
                }
            }
        }

        let event = ActivityEvent::new(user_id, action, now);
        if let Err(error) = self.activity.record(&event).await {
            tracing::warn!(
                %error,
                action = action.as_str(),
                %user_id,
                "failed to record promotion activity event"
            );
        }
    }
}
