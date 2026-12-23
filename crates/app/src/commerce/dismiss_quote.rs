//! Expire a customer's negotiated quote and invalidate authorized vendor views.

use crate::error::UseCaseError;
use kudicall_common::{Clock, ServiceQuoteId, UserId};
use kudicall_domain::commerce::port::quote_dismissal_repository::QuoteDismissalRepository;
use kudicall_domain::commerce::VendorCartRepository;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use std::{collections::BTreeSet, sync::Arc};

/// Dismiss negotiated quotes independently of the canonical product cart.
/// Service selections are not product cart lines; this use case neither creates
/// service checkout nor changes prices or charges the customer's wallet.
pub struct DismissQuote {
    quotes: Arc<dyn QuoteDismissalRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
    vendors: Arc<dyn VendorCartRepository>,
}

impl DismissQuote {
    /// Bind quote persistence, injected time and authorized vendor notifications.
    pub fn new(
        quotes: Arc<dyn QuoteDismissalRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
        vendors: Arc<dyn VendorCartRepository>,
    ) -> Self {
        Self {
            quotes,
            clock,
            realtime,
            vendors,
        }
    }

    /// Expire the caller's quote; the caller refetches after the success response.
    ///
    /// # Transaction boundary
    /// Ownership and expiration are one atomic repository operation. Audience
    /// resolution and realtime publication run after persistence. Failures there
    /// are best effort because clients recover by refetching the committed state.
    ///
    /// # Errors
    /// Foreign and unknown quotes fail identically; persistence failures propagate.
    pub async fn execute(
        &self,
        customer: UserId,
        quote: ServiceQuoteId,
    ) -> Result<(), UseCaseError> {
        let store_id = self
            .quotes
            .dismiss(customer, quote, self.clock.now())
            .await?;
        let recipients = match self.vendors.audience(store_id, customer).await {
            Ok(recipients) => recipients,
            Err(error) => {
                tracing::warn!(%store_id, %error, "failed to resolve dismissed quote vendor audience");
                return Ok(());
            }
        };
        for recipient in recipients
            .into_iter()
            .filter(|recipient| *recipient != customer)
            .collect::<BTreeSet<_>>()
        {
            // Realtime cannot undo an already durable quote expiration.
            if let Err(error) = self
                .realtime
                .publish(
                    recipient,
                    RealtimeEvent::VendorCartUpdated {
                        store_id,
                        customer_user_id: customer,
                    },
                )
                .await
            {
                tracing::warn!(%store_id, %recipient, %error, "failed to publish dismissed quote vendor invalidation");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_common::{StoreId, TestClock};
    use kudicall_domain::{commerce::VendorCartView, error::DomainError};
    use std::sync::Mutex;

    struct Quotes {
        store: StoreId,
        fail: bool,
        calls: Mutex<Vec<(UserId, ServiceQuoteId, DateTime<Utc>)>>,
    }
    #[async_trait]
    impl QuoteDismissalRepository for Quotes {
        async fn dismiss(
            &self,
            customer: UserId,
            quote: ServiceQuoteId,
            now: DateTime<Utc>,
        ) -> Result<StoreId, DomainError> {
            self.calls.lock().unwrap().push((customer, quote, now));
            if self.fail {
                Err(DomainError::NotAuthorizedForStore)
            } else {
                Ok(self.store)
            }
        }
    }
    struct Vendors {
        recipients: Vec<UserId>,
        fail: bool,
        calls: Mutex<Vec<(StoreId, UserId)>>,
    }
    #[async_trait]
    impl VendorCartRepository for Vendors {
        async fn read(
            &self,
            _: UserId,
            _: StoreId,
            _: UserId,
            _: DateTime<Utc>,
        ) -> Result<VendorCartView, DomainError> {
            Err(DomainError::NotAuthorizedForStore)
        }
        async fn audience(
            &self,
            store: StoreId,
            customer: UserId,
        ) -> Result<Vec<UserId>, DomainError> {
            self.calls.lock().unwrap().push((store, customer));
            if self.fail {
                Err(DomainError::Storage("audience unavailable".into()))
            } else {
                Ok(self.recipients.clone())
            }
        }
    }
    struct Publisher {
        fail: bool,
        events: Mutex<Vec<(UserId, RealtimeEvent)>>,
    }
    #[async_trait]
    impl RealtimePublisher for Publisher {
        async fn publish(&self, user: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
            self.events.lock().unwrap().push((user, event));
            if self.fail {
                Err(DomainError::Storage("publisher unavailable".into()))
            } else {
                Ok(())
            }
        }
    }

    #[tokio::test]
    async fn commits_before_vendor_metadata_notifications_and_deduplicates_recipients() {
        let customer = UserId::generate();
        let quote = ServiceQuoteId::generate();
        let store = StoreId::generate();
        let vendor = UserId::generate();
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let quotes = Arc::new(Quotes {
            store,
            fail: false,
            calls: Mutex::new(Vec::new()),
        });
        let vendors = Arc::new(Vendors {
            recipients: vec![vendor, vendor, customer],
            fail: false,
            calls: Mutex::new(Vec::new()),
        });
        let publisher = Arc::new(Publisher {
            fail: false,
            events: Mutex::new(Vec::new()),
        });
        DismissQuote::new(
            quotes.clone(),
            Arc::new(TestClock::new(now)),
            publisher.clone(),
            vendors.clone(),
        )
        .execute(customer, quote)
        .await
        .unwrap();
        assert_eq!(*quotes.calls.lock().unwrap(), vec![(customer, quote, now)]);
        assert_eq!(*vendors.calls.lock().unwrap(), vec![(store, customer)]);
        assert_eq!(
            *publisher.events.lock().unwrap(),
            vec![(
                vendor,
                RealtimeEvent::VendorCartUpdated {
                    store_id: store,
                    customer_user_id: customer
                }
            )]
        );
    }

    #[tokio::test]
    async fn failed_persistence_never_resolves_or_notifies_an_audience() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let vendors = Arc::new(Vendors {
            recipients: vec![UserId::generate()],
            fail: false,
            calls: Mutex::new(Vec::new()),
        });
        let publisher = Arc::new(Publisher {
            fail: false,
            events: Mutex::new(Vec::new()),
        });
        let result = DismissQuote::new(
            Arc::new(Quotes {
                store: StoreId::generate(),
                fail: true,
                calls: Mutex::new(Vec::new()),
            }),
            Arc::new(TestClock::new(now)),
            publisher.clone(),
            vendors.clone(),
        )
        .execute(UserId::generate(), ServiceQuoteId::generate())
        .await;
        assert!(matches!(
            result,
            Err(UseCaseError::Domain(DomainError::NotAuthorizedForStore))
        ));
        assert!(vendors.calls.lock().unwrap().is_empty());
        assert!(publisher.events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn audience_and_publish_failures_do_not_fail_durable_dismissal() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        for audience_fails in [true, false] {
            let vendors = Arc::new(Vendors {
                recipients: vec![UserId::generate()],
                fail: audience_fails,
                calls: Mutex::new(Vec::new()),
            });
            let publisher = Arc::new(Publisher {
                fail: true,
                events: Mutex::new(Vec::new()),
            });
            DismissQuote::new(
                Arc::new(Quotes {
                    store: StoreId::generate(),
                    fail: false,
                    calls: Mutex::new(Vec::new()),
                }),
                Arc::new(TestClock::new(now)),
                publisher.clone(),
                vendors,
            )
            .execute(UserId::generate(), ServiceQuoteId::generate())
            .await
            .unwrap();
            assert_eq!(
                publisher.events.lock().unwrap().len(),
                usize::from(!audience_fails)
            );
        }
    }
}
