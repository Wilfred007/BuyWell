//! The contacts application layer: phone-discovery use cases in this task
//! (`SyncContacts`, `CheckContact`, `GetContactSettings`,
//! `UpdateContactSettings`); circle use cases join in Task 5.

pub mod add_circle_member;
pub mod check_contact;
pub mod create_circle;
pub mod get_circle_with_members;
pub mod get_contact_settings;
pub mod list_user_circles;
pub mod sync_contacts;
pub mod update_contact_settings;

#[cfg(test)]
pub mod testing;
