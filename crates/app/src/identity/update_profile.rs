//! [`UpdateProfile`]: apply a partial update to the caller's own profile.

use std::sync::Arc;

use chrono::NaiveDate;
use kudicall_common::{Clock, UserId};
use kudicall_domain::identity::{Email, Url, User, UserRepository};

use crate::error::UseCaseError;

/// A partial profile update. `None` on any field means "leave it unchanged";
/// `Some(v)` means "set it to `v`". No way to clear a field to empty in this
/// version.
pub struct UpdateProfileCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// Given name.
    pub first_name: Option<String>,
    /// Family name.
    pub last_name: Option<String>,
    /// Contact email.
    pub email: Option<Email>,
    /// Free-text country name.
    pub country: Option<String>,
    /// Free-text state/region name.
    pub state: Option<String>,
    /// Free-text city name.
    pub city: Option<String>,
    /// Personal or business website.
    pub website: Option<Url>,
    /// Date of birth.
    pub date_of_birth: Option<NaiveDate>,
    /// Opaque reference to a stored profile image.
    pub profile_image_id: Option<String>,
}

/// Merges a partial update onto the caller's current profile and persists it.
pub struct UpdateProfile {
    repo: Arc<dyn UserRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateProfile {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn UserRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// Apply `cmd` to the caller's profile and return the updated user.
    ///
    /// # Errors
    /// - [`UseCaseError::UserNotFound`] if the acting user's own record does
    ///   not exist (see that variant's doc comment).
    /// - [`UseCaseError::Domain`]`(`[`kudicall_domain::error::DomainError::InvalidDateOfBirth`]`)`
    ///   if `cmd.date_of_birth` is in the future. Checked here, against the
    ///   injected `Clock`, never `Utc::now()` directly.
    pub async fn execute(&self, cmd: UpdateProfileCommand) -> Result<User, UseCaseError> {
        if let Some(dob) = cmd.date_of_birth {
            if dob > self.clock.now().date_naive() {
                return Err(kudicall_domain::error::DomainError::InvalidDateOfBirth.into());
            }
        }

        let mut user = self
            .repo
            .find_by_id(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;

        if cmd.first_name.is_some() {
            user.profile.first_name = cmd.first_name;
        }
        if cmd.last_name.is_some() {
            user.profile.last_name = cmd.last_name;
        }
        if cmd.email.is_some() {
            user.profile.email = cmd.email;
        }
        if cmd.country.is_some() {
            user.profile.country = cmd.country;
        }
        if cmd.state.is_some() {
            user.profile.state = cmd.state;
        }
        if cmd.city.is_some() {
            user.profile.city = cmd.city;
        }
        if cmd.website.is_some() {
            user.profile.website = cmd.website;
        }
        if cmd.date_of_birth.is_some() {
            user.profile.date_of_birth = cmd.date_of_birth;
        }
        if cmd.profile_image_id.is_some() {
            user.profile.profile_image_id = cmd.profile_image_id;
        }

        self.repo.save_profile(cmd.user_id, &user.profile).await?;
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::{FakeUserRepository, Store};
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::Clock;
    use kudicall_domain::identity::{PhoneNumber, User as DomainUser};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct FixedClock(chrono::DateTime<Utc>);
    impl Clock for FixedClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            self.0
        }
    }

    fn seeded_store_with_one_user() -> (Arc<Mutex<Store>>, UserId) {
        let id = UserId::generate();
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let user = DomainUser::register(id, phone, t0());
        let store = Arc::new(Mutex::new(Store {
            users: vec![user],
            ..Default::default()
        }));
        (store, id)
    }

    fn empty_cmd(user_id: UserId) -> UpdateProfileCommand {
        UpdateProfileCommand {
            user_id,
            first_name: None,
            last_name: None,
            email: None,
            country: None,
            state: None,
            city: None,
            website: None,
            date_of_birth: None,
            profile_image_id: None,
        }
    }

    #[tokio::test]
    async fn sets_only_the_fields_provided() {
        let (store, id) = seeded_store_with_one_user();
        let uc = UpdateProfile::new(
            Arc::new(FakeUserRepository {
                store: store.clone(),
            }),
            Arc::new(FixedClock(t0())),
        );
        uc.execute(UpdateProfileCommand {
            first_name: Some("Ada".to_string()),
            ..empty_cmd(id)
        })
        .await
        .unwrap();

        let updated = store.lock().unwrap().users[0].clone();
        assert_eq!(updated.profile.first_name, Some("Ada".to_string()));
        assert_eq!(updated.profile.last_name, None);
    }

    #[tokio::test]
    async fn a_second_partial_update_preserves_the_first() {
        let (store, id) = seeded_store_with_one_user();
        let uc = UpdateProfile::new(
            Arc::new(FakeUserRepository {
                store: store.clone(),
            }),
            Arc::new(FixedClock(t0())),
        );
        uc.execute(UpdateProfileCommand {
            first_name: Some("Ada".to_string()),
            ..empty_cmd(id)
        })
        .await
        .unwrap();

        uc.execute(UpdateProfileCommand {
            last_name: Some("Lovelace".to_string()),
            ..empty_cmd(id)
        })
        .await
        .unwrap();

        let updated = store.lock().unwrap().users[0].clone();
        assert_eq!(updated.profile.first_name, Some("Ada".to_string()));
        assert_eq!(updated.profile.last_name, Some("Lovelace".to_string()));
    }

    #[tokio::test]
    async fn rejects_a_future_date_of_birth() {
        let (store, id) = seeded_store_with_one_user();
        let uc = UpdateProfile::new(
            Arc::new(FakeUserRepository { store }),
            Arc::new(FixedClock(t0())),
        );
        let future = (t0() + Duration::days(1)).date_naive();
        let err = uc
            .execute(UpdateProfileCommand {
                date_of_birth: Some(future),
                ..empty_cmd(id)
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::error::DomainError::InvalidDateOfBirth)
        ));
    }

    #[tokio::test]
    async fn errors_when_the_user_does_not_exist() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = UpdateProfile::new(
            Arc::new(FakeUserRepository { store }),
            Arc::new(FixedClock(t0())),
        );
        let err = uc.execute(empty_cmd(UserId::generate())).await.unwrap_err();
        assert!(matches!(err, UseCaseError::UserNotFound));
    }
}
