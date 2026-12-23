//! Postgres adapters for the `promotion` bounded context.

mod activity_event_repository;

pub use activity_event_repository::PgActivityEventRepository;
