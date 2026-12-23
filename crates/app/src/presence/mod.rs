//! Presence use cases: recording a user's socket activity, and answering a
//! viewer's lookup of another user's online state and last seen.

pub mod check_online_status;
pub mod publish_presence;
pub mod record_activity;
pub mod view;

pub mod testing;
