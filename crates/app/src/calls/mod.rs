//! Application use cases for the calls context: initiate, accept, and terminate calls.
//!
//! One file per use case is added as the context is built.

pub mod accept_call;
pub mod cancel_queued_call;
pub mod connect_queued_call;
pub mod decline_call;
pub mod end_call;
pub mod enqueue_call_if_needed;
pub mod get_call_history;
pub mod get_call_session;
pub mod get_queue_position;
pub mod handle_livekit_webhook;
pub mod initiate_call;
pub mod initiate_call_workflow;
pub mod join_call;
pub mod leave_call;
pub mod list_call_participants;
pub mod mark_reviewing;
pub(crate) mod participant_access;
pub mod run_bulk_dispatch;
pub mod share_calculator;
pub mod start_offline_contact_call;
pub mod trigger_pstn_fallback;
pub mod update_questionnaire;

#[cfg(test)]
pub mod testing;
