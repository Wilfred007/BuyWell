//! [`SubmitQuote`]: a vendor submits, or resubmits, a price quote for one of
//! their services, addressed to one customer.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::{Clock, ConversationId, MessageId, Money, ServiceId, ServiceQuoteId, UserId};
use kudicall_domain::commerce::{
    Price, Service, ServiceQuote, ServiceQuoteRepository, ServiceRepository,
    StoreTeamMemberRepository,
};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::messaging::{
    Conversation, ConversationRepository, Message, MessageBody, MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

/// Input for submitting, or resubmitting, a price quote.
#[derive(Debug)]
pub struct SubmitQuoteCommand {
    /// The vendor submitting the quote — must manage the service's store.
    pub actor_user_id: UserId,
    /// The service being quoted.
    pub service_id: ServiceId,
    /// The customer this quote is addressed to.
    pub customer_user_id: UserId,
    /// The proposed price.
    pub quoted_price: Money,
}

/// Submits, or resubmits, a vendor's price quote for a service, addressed to
/// one customer.
///
/// # Transaction boundary
///
/// The quote itself is a single-row upsert with no external call, so it
/// needs no explicit transaction. Posting the price notice into the
/// vendor↔customer conversation and publishing the realtime event both
/// happen after the quote is durably persisted, mirroring legacy's own
/// ordering (`quote_handler::submit_quote`): a failure past this point never
/// unwinds an already-saved quote.
///
/// # Side effects
///
/// - Finds or creates the vendor↔customer direct conversation, reusing the
///   exact [`Conversation::create_direct`]/[`MessageBody`]/[`Message`] path
///   [`crate::messaging::create_direct_conversation::CreateDirectConversation`]
///   and [`crate::messaging::send_message::SendMessage`] use, rather than a
///   second implementation of either — then posts a system-style price
///   notice into it. This step can fail the request (matches legacy, which
///   also let a chat-insert error propagate to the client).
/// - Publishes a [`RealtimeEvent::QuoteReceived`] to the customer.
///   Best-effort: a publish failure is logged and swallowed, not returned —
///   same reasoning as `SendMessage`'s own fan-out
///   (`crates/app/src/messaging/send_message.rs`).
///
/// # Errors
///
/// - `DomainError::ServiceNotFound` if `cmd.service_id` does not resolve.
/// - `DomainError::NotAuthorizedForStore` if the actor does not manage the
///   service's store.
/// - [`UseCaseError::TargetUserNotFound`] if `cmd.customer_user_id` does not
///   resolve to a real user.
/// - `DomainError::InvalidParticipants` if the vendor and customer are the
///   same user (a vendor cannot quote themselves).
pub struct SubmitQuote {
    services: Arc<dyn ServiceRepository>,
    members: Arc<dyn StoreTeamMemberRepository>,
    quotes: Arc<dyn ServiceQuoteRepository>,
    users: Arc<dyn UserRepository>,
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
    vendor_updates: Option<Arc<crate::commerce::vendor_cart_updates::CartVendorUpdates>>,
}

impl SubmitQuote {
    /// Build the use case over its domain ports.
    #[allow(clippy::too_many_arguments)] // one-time DI wiring; each port is distinct
    pub fn new(
        services: Arc<dyn ServiceRepository>,
        members: Arc<dyn StoreTeamMemberRepository>,
        quotes: Arc<dyn ServiceQuoteRepository>,
        users: Arc<dyn UserRepository>,
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            services,
            members,
            quotes,
            users,
            conversations,
            messages,
            clock,
            realtime,
            vendor_updates: None,
        }
    }

    /// Invalidate authorized vendor projections after durable quote submission.
    pub fn with_vendor_updates(
        mut self,
        updates: Arc<crate::commerce::vendor_cart_updates::CartVendorUpdates>,
    ) -> Self {
        self.vendor_updates = Some(updates);
        self
    }

    /// Validate, persist, and announce a price quote.
    pub async fn execute(&self, cmd: SubmitQuoteCommand) -> Result<ServiceQuote, UseCaseError> {
        let service = self
            .services
            .find_by_id(cmd.service_id)
            .await?
            .ok_or(DomainError::ServiceNotFound)?;
        require_manager(&self.members, service.store_id, cmd.actor_user_id).await?;
        self.users.find_by_id(cmd.customer_user_id).await?.ok_or(
            UseCaseError::TargetUserNotFound {
                user_id: cmd.customer_user_id,
            },
        )?;

        if cmd.actor_user_id == cmd.customer_user_id {
            return Err(DomainError::InvalidParticipants.into());
        }

        let now = self.clock.now();
        let fresh = ServiceQuote::new(
            ServiceQuoteId::generate(),
            cmd.service_id,
            service.store_id,
            cmd.actor_user_id,
            cmd.customer_user_id,
            Price::new(cmd.quoted_price)?,
            now,
        );
        let quote = self.quotes.upsert(&fresh).await?;
        if let Some(updates) = &self.vendor_updates {
            updates
                .publish_store(quote.customer_user_id, quote.store_id)
                .await;
        }

        self.post_price_notice(&quote, &service, now).await?;

        if let Err(e) = self
            .realtime
            .publish(
                cmd.customer_user_id,
                RealtimeEvent::QuoteReceived {
                    quote_id: quote.id,
                    service_id: quote.service_id,
                    store_id: quote.store_id,
                    quoted_price: quote.quoted_price.money(),
                },
            )
            .await
        {
            tracing::warn!("failed to publish QuoteReceived event: {e}");
        }

        Ok(quote)
    }

    /// Find or create the vendor↔customer direct conversation and post the
    /// price notice into it.
    async fn post_price_notice(
        &self,
        quote: &ServiceQuote,
        service: &Service,
        now: DateTime<Utc>,
    ) -> Result<(), UseCaseError> {
        let conversation_id = match self
            .conversations
            .find_direct_between(quote.vendor_user_id, quote.customer_user_id)
            .await?
        {
            Some(existing) => existing.id,
            None => {
                let (conversation, participants) = Conversation::create_direct(
                    ConversationId::generate(),
                    quote.vendor_user_id,
                    quote.customer_user_id,
                    now,
                )?;
                self.conversations
                    .create(&conversation, &participants)
                    .await?;
                conversation.id
            }
        };

        let amount = quote.quoted_price.money().amount().normalize();
        let body = MessageBody::parse(&format!(
            "Price updated to ₦{:.*} for {}",
            amount.scale().max(2) as usize,
            amount,
            service.name
        ))?;
        let message = Message::new(
            MessageId::generate(),
            conversation_id,
            quote.vendor_user_id,
            body,
            now,
        );
        self.messages.append(&message).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryServiceQuoteRepository, InMemoryServiceRepository,
        InMemoryStoreTeamMemberRepository,
    };
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, FakeRealtimePublisher,
        SharedStore as MessagingStore, Store as MessagingDb,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, StoreId, TestClock};
    use kudicall_domain::commerce::{NewService, StoreTeamMember, TeamRole};
    use kudicall_domain::identity::PhoneNumber;
    use kudicall_domain::realtime::RealtimeEvent;
    use kudicall_domain::DomainError;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct Fixture {
        db: Arc<Mutex<Db>>,
        messaging: MessagingStore,
        identity: Arc<Mutex<IdentityStore>>,
        realtime: Arc<FakeRealtimePublisher>,
        vendor: UserId,
        customer: UserId,
        service_id: ServiceId,
        store_id: StoreId,
    }

    fn setup() -> Fixture {
        let vendor = UserId::generate();
        let customer = UserId::generate();
        let store_id = StoreId::generate();
        let service_id = ServiceId::generate();

        let db = Arc::new(Mutex::new(Db::default()));
        {
            let mut db = db.lock().unwrap();
            db.team_members.push(StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Owner,
                now(),
            ));
            db.services.push(
                Service::new(NewService {
                    id: service_id,
                    store_id,
                    category_id: kudicall_common::CatalogCategoryId::generate(),
                    name: "Bridal styling".to_string(),
                    description: None,
                    price: Price::new(Money::new(dec!(20000.00), Currency::Ngn).unwrap()).unwrap(),
                    images: vec![],
                    now: now(),
                })
                .unwrap(),
            );
        }

        let identity = Arc::new(Mutex::new(IdentityStore {
            users: vec![
                kudicall_domain::identity::User::register(
                    vendor,
                    PhoneNumber::parse("+2348012345678").unwrap(),
                    now(),
                ),
                kudicall_domain::identity::User::register(
                    customer,
                    PhoneNumber::parse("+2348012345679").unwrap(),
                    now(),
                ),
            ],
            ..Default::default()
        }));

        Fixture {
            db,
            messaging: Arc::new(Mutex::new(MessagingDb::default())),
            identity,
            realtime: Arc::new(FakeRealtimePublisher::default()),
            vendor,
            customer,
            service_id,
            store_id,
        }
    }

    fn build(fixture: &Fixture) -> SubmitQuote {
        SubmitQuote::new(
            Arc::new(InMemoryServiceRepository {
                db: fixture.db.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository {
                db: fixture.db.clone(),
            }),
            Arc::new(InMemoryServiceQuoteRepository {
                db: fixture.db.clone(),
            }),
            Arc::new(FakeUserRepository {
                store: fixture.identity.clone(),
            }),
            Arc::new(FakeConversationRepository {
                store: fixture.messaging.clone(),
            }),
            Arc::new(FakeMessageRepository {
                store: fixture.messaging.clone(),
            }),
            Arc::new(TestClock::new(now())),
            fixture.realtime.clone(),
        )
    }

    fn command(fixture: &Fixture, price: rust_decimal::Decimal) -> SubmitQuoteCommand {
        SubmitQuoteCommand {
            actor_user_id: fixture.vendor,
            service_id: fixture.service_id,
            customer_user_id: fixture.customer,
            quoted_price: Money::new(price, Currency::Ngn).unwrap(),
        }
    }

    #[tokio::test]
    async fn a_manager_submits_a_fresh_quote_and_it_creates_a_conversation_and_message() {
        let fixture = setup();
        let quote = build(&fixture)
            .execute(command(&fixture, dec!(25000.00)))
            .await
            .unwrap();

        assert_eq!(quote.quoted_price.money().amount(), dec!(25000.00));
        assert_eq!(quote.store_id, fixture.store_id);
        assert_eq!(quote.vendor_user_id, fixture.vendor);
        assert_eq!(quote.customer_user_id, fixture.customer);
        assert_eq!(
            quote.expires_at,
            now() + kudicall_domain::commerce::ServiceQuote::VALIDITY
        );

        let messaging = fixture.messaging.lock().unwrap();
        assert_eq!(messaging.conversations.len(), 1);
        assert_eq!(messaging.messages.len(), 1);
        assert!(messaging.messages[0]
            .body
            .as_str()
            .contains("Price updated to ₦25000.00 for Bridal styling"));

        let published = fixture.realtime.published.lock().unwrap();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].0, fixture.customer);
        assert!(matches!(
            published[0].1,
            RealtimeEvent::QuoteReceived { .. }
        ));
    }

    #[tokio::test]
    async fn resubmitting_updates_the_same_row_and_reuses_the_conversation() {
        let fixture = setup();
        let uc = build(&fixture);
        let first = uc.execute(command(&fixture, dec!(25000.00))).await.unwrap();
        let second = uc.execute(command(&fixture, dec!(30000.00))).await.unwrap();

        assert_eq!(first.id, second.id);
        assert_eq!(second.quoted_price.money().amount(), dec!(30000.00));
        assert_eq!(fixture.db.lock().unwrap().service_quotes.len(), 1);

        let messaging = fixture.messaging.lock().unwrap();
        assert_eq!(messaging.conversations.len(), 1, "no second conversation");
        assert_eq!(messaging.messages.len(), 2, "one message per submission");
    }

    #[tokio::test]
    async fn the_price_notice_preserves_sub_kobo_precision() {
        let fixture = setup();
        build(&fixture)
            .execute(command(&fixture, dec!(25000.1234)))
            .await
            .unwrap();
        assert!(fixture.messaging.lock().unwrap().messages[0]
            .body
            .as_str()
            .contains("₦25000.1234"));
    }

    #[tokio::test]
    async fn a_non_manager_is_rejected() {
        let fixture = setup();
        let outsider = UserId::generate();
        let mut cmd = command(&fixture, dec!(25000.00));
        cmd.actor_user_id = outsider;

        let err = build(&fixture).execute(cmd).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn an_unknown_service_is_rejected() {
        let fixture = setup();
        let mut cmd = command(&fixture, dec!(25000.00));
        cmd.service_id = ServiceId::generate();

        let err = build(&fixture).execute(cmd).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ServiceNotFound)
        ));
    }

    #[tokio::test]
    async fn an_unknown_customer_is_rejected() {
        let fixture = setup();
        let mut cmd = command(&fixture, dec!(25000.00));
        cmd.customer_user_id = UserId::generate();

        let err = build(&fixture).execute(cmd).await.unwrap_err();
        assert!(matches!(err, UseCaseError::TargetUserNotFound { .. }));
    }

    #[tokio::test]
    async fn a_vendor_cannot_quote_themselves() {
        let fixture = setup();
        let mut cmd = command(&fixture, dec!(25000.00));
        cmd.customer_user_id = fixture.vendor;

        let err = build(&fixture).execute(cmd).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidParticipants)
        ));
        assert!(fixture.db.lock().unwrap().service_quotes.is_empty());
        assert!(fixture.messaging.lock().unwrap().conversations.is_empty());
        assert!(fixture.messaging.lock().unwrap().messages.is_empty());
        assert!(fixture.realtime.published.lock().unwrap().is_empty());
    }
}
