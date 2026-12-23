//! `HorizonClient`: reads payments to the platform account from a Horizon server.
//!
//! One client, two ports: the live feed the watcher polls
//! ([`StellarPaymentFeed`]) and the windowed list reconciliation diffs against the
//! ledger ([`StellarPaymentFetcher`]). Both are the same `GET
//! /accounts/{id}/payments`, differing only in direction and where they stop.
//!
//! # Polling, not streaming
//!
//! Horizon can push payments over server-sent events. This polls instead: a page
//! after a stored cursor, then a pause when caught up. The semantics are the same
//! — a cursor, in order, resumable — and a poll is a plain request that a retry,
//! a proxy or a test double handles without any connection state. Ledgers close
//! about every five seconds, so a few seconds' polling interval costs nothing a
//! stream would have saved.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::StellarObservedPayment;
use kudicall_domain::wallet::port::{
    StellarPaymentFeed, StellarPaymentFetcher, StellarPaymentPage,
};
use kudicall_domain::wallet::value_object::StellarAddress;
use serde::Deserialize;

use super::payment_parser::{parse, Parsed, RawPayment};

/// Records per request. Horizon's own maximum.
const PAGE_SIZE: usize = 200;

/// A bound on one `list_since` call, so a window that somehow covers years of
/// history, or a server that never returns a short page, ends in an error rather
/// than an unbounded loop. 50 pages × 200 is 10,000 records.
const MAX_LIST_PAGES: usize = 50;

/// Where Horizon lives.
#[derive(Debug, Clone)]
pub struct HorizonConfig {
    /// The server root, e.g. `https://horizon.stellar.org` or
    /// `https://horizon-testnet.stellar.org`.
    pub base_url: String,
}

/// Horizon implementation of [`StellarPaymentFeed`] and [`StellarPaymentFetcher`].
pub struct HorizonClient {
    http: reqwest::Client,
    config: HorizonConfig,
    /// The account whose incoming payments are read.
    account: StellarAddress,
}

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "_embedded")]
    embedded: Embedded,
}

#[derive(Deserialize)]
struct Embedded {
    records: Vec<RawPayment>,
}

#[derive(Clone, Copy)]
enum Order {
    Ascending,
    Descending,
}

impl Order {
    fn as_str(self) -> &'static str {
        match self {
            Order::Ascending => "asc",
            Order::Descending => "desc",
        }
    }
}

impl HorizonClient {
    /// Build the client for `account`.
    ///
    /// The account is part of the client, not of each call, so the feed and the
    /// fetcher cannot be pointed at different accounts by mistake. It must already
    /// be a checksum-valid address; the composition root parses it from config.
    pub fn new(http: reqwest::Client, config: HorizonConfig, account: StellarAddress) -> Self {
        Self {
            http,
            config,
            account,
        }
    }

    fn url(&self) -> String {
        format!(
            "{}/accounts/{}/payments",
            self.config.base_url.trim_end_matches('/'),
            self.account
        )
    }

    async fn fetch(
        &self,
        cursor: Option<&str>,
        order: Order,
    ) -> Result<Vec<RawPayment>, DomainError> {
        let mut query = vec![
            ("order", order.as_str().to_string()),
            ("limit", PAGE_SIZE.to_string()),
            // The memo lives on the transaction, not the operation. Joining saves a
            // request per payment and means a payment is never seen without it.
            ("join", "transactions".to_string()),
            // A failed transaction is recorded and refused with a reason, not
            // invisible.
            ("include_failed", "true".to_string()),
        ];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor.to_string()));
        }

        let response = self
            .http
            .get(self.url())
            .query(&query)
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon transport: {error}")))?;

        let status = response.status();
        if !status.is_success() {
            // Includes 404 for an account that has not been created yet and 429 for
            // rate limiting — both worth failing loudly rather than reading as
            // "nothing new".
            return Err(DomainError::Storage(format!(
                "Horizon refused the payments request ({status})"
            )));
        }

        let page: Page = response.json().await.map_err(|error| {
            DomainError::Storage(format!("Horizon response ({status}): {error}"))
        })?;
        Ok(page.embedded.records)
    }
}

/// An account as Horizon reports it — only what a payout needs.
#[derive(Debug, Clone)]
pub(super) struct AccountInfo {
    /// The account's current sequence number. The next transaction uses this plus one.
    pub sequence: i64,
    /// Its balances, native and trustlines.
    pub balances: Vec<AccountBalance>,
}

/// One entry of an account's `balances`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct AccountBalance {
    pub asset_code: Option<String>,
    pub asset_issuer: Option<String>,
    pub balance: String,
    /// The trustline's ceiling. Absent for the native asset.
    pub limit: Option<String>,
    /// Whether the issuer has authorised this trustline. Absent when the issuer does
    /// not require authorisation, which means authorised.
    pub is_authorized: Option<bool>,
}

#[derive(Deserialize)]
struct RawAccount {
    sequence: String,
    balances: Vec<AccountBalance>,
}

/// A transaction as the ledger records it.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct TransactionRecord {
    /// Whether it succeeded. A failed transaction is still **on** the ledger — it
    /// consumed its sequence number and paid its fee — and can never succeed later.
    pub successful: bool,
    /// The result, base64 XDR. Says which operation failed and why.
    pub result_xdr: Option<String>,
}

/// What submitting a transaction told us.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Submission {
    /// Horizon applied it to a ledger and it succeeded.
    Applied,
    /// Anything else. **Not** proof the transaction did not apply: a `504`, or a
    /// rejection of a transaction a moment after it had been applied, looks exactly
    /// like this. The caller finds out from the ledger, not from this.
    NotConfirmed(String),
}

#[derive(Deserialize)]
struct RawRoot {
    history_latest_ledger_closed_at: Option<String>,
}

impl HorizonClient {
    fn endpoint(&self, path: &str) -> String {
        format!("{}/{path}", self.config.base_url.trim_end_matches('/'))
    }

    /// An account's sequence number and balances, or `None` if it does not exist.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] for a transport failure, any status other than `200`
    /// and `404`, or a response that cannot be read. An unreachable Horizon must
    /// never read as "no such account".
    pub(super) async fn account(
        &self,
        address: &StellarAddress,
    ) -> Result<Option<AccountInfo>, DomainError> {
        let response = self
            .http
            .get(self.endpoint(&format!("accounts/{address}")))
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon transport: {error}")))?;

        match response.status().as_u16() {
            404 => Ok(None),
            200 => {
                let raw: RawAccount = response.json().await.map_err(|error| {
                    DomainError::Storage(format!("Horizon account response: {error}"))
                })?;
                let sequence = raw.sequence.parse::<i64>().map_err(|_| {
                    DomainError::Storage("Horizon account sequence is not a number".to_string())
                })?;
                Ok(Some(AccountInfo {
                    sequence,
                    balances: raw.balances,
                }))
            }
            status => Err(DomainError::Storage(format!(
                "Horizon refused the account request ({status})"
            ))),
        }
    }

    /// A transaction by hash, or `None` if Horizon has no record of it.
    ///
    /// `None` is **not** "it did not happen": Horizon ingests a few seconds behind the
    /// network. See [`history_closed_at`](Self::history_closed_at).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] for a transport failure or any status other than `200`
    /// and `404`.
    pub(super) async fn transaction(
        &self,
        hash: &kudicall_domain::wallet::value_object::StellarTxHash,
    ) -> Result<Option<TransactionRecord>, DomainError> {
        let response = self
            .http
            .get(self.endpoint(&format!("transactions/{hash}")))
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon transport: {error}")))?;

        match response.status().as_u16() {
            404 => Ok(None),
            200 => response.json().await.map(Some).map_err(|error| {
                DomainError::Storage(format!("Horizon transaction response: {error}"))
            }),
            status => Err(DomainError::Storage(format!(
                "Horizon refused the transaction request ({status})"
            ))),
        }
    }

    /// Submit a signed envelope.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] only for a transport failure. Every answer, including
    /// a refusal, is a [`Submission`] — and none but
    /// [`Applied`](Submission::Applied) says anything about whether it applied.
    pub(super) async fn submit(&self, envelope_xdr: &str) -> Result<Submission, DomainError> {
        let response = self
            .http
            .post(self.endpoint("transactions"))
            .form(&[("tx", envelope_xdr)])
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon transport: {error}")))?;

        let status = response.status();
        if status.is_success() {
            return Ok(Submission::Applied);
        }
        // The body names the result codes; kept for the log, not interpreted.
        let detail = response.text().await.unwrap_or_default();
        Ok(Submission::NotConfirmed(format!(
            "{status}: {}",
            detail.chars().take(300).collect::<String>()
        )))
    }

    /// When the latest ledger **Horizon has ingested** closed, or `None` if it does
    /// not say.
    ///
    /// This is what makes "not found" mean something. A transaction missing from
    /// Horizon is either one that never applied or one that applied and has not been
    /// ingested yet; Horizon's own position in history tells the two apart. Once it
    /// has ingested a ledger that closed *after* the transaction's last valid moment,
    /// the transaction can no longer appear, so its absence is final.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] for a transport failure or an unreadable response.
    pub(super) async fn history_closed_at(&self) -> Result<Option<DateTime<Utc>>, DomainError> {
        let response = self
            .http
            .get(self.endpoint(""))
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon transport: {error}")))?;
        if !response.status().is_success() {
            return Err(DomainError::Storage(format!(
                "Horizon refused the root request ({})",
                response.status()
            )));
        }
        let root: RawRoot = response
            .json()
            .await
            .map_err(|error| DomainError::Storage(format!("Horizon root response: {error}")))?;

        root.history_latest_ledger_closed_at
            .map(|at| {
                DateTime::parse_from_rfc3339(&at)
                    .map(|at| at.with_timezone(&Utc))
                    .map_err(|_| {
                        DomainError::Storage(
                            "Horizon root `history_latest_ledger_closed_at` is not a timestamp"
                                .to_string(),
                        )
                    })
            })
            .transpose()
    }
}

#[async_trait]
impl StellarPaymentFeed for HorizonClient {
    async fn next_page(
        &self,
        account: &StellarAddress,
        cursor: Option<&str>,
    ) -> Result<StellarPaymentPage, DomainError> {
        // The port takes the account so a caller states what it means; this client
        // is bound to one. A mismatch is a wiring bug, never a runtime condition.
        if account != &self.account {
            return Err(DomainError::Storage(
                "HorizonClient asked to read an account it was not built for".to_string(),
            ));
        }

        let records = self.fetch(cursor, Order::Ascending).await?;

        let mut payments = Vec::new();
        for record in &records {
            if let Parsed::Deposit(payment) = parse(record, &self.account)? {
                payments.push(*payment);
            }
        }

        Ok(StellarPaymentPage {
            payments,
            // The last record examined, payment or not, so unrelated operations
            // still move the cursor.
            next_cursor: records.last().map(|record| record.paging_token.clone()),
            caught_up: records.len() < PAGE_SIZE,
        })
    }
}

#[async_trait]
impl StellarPaymentFetcher for HorizonClient {
    async fn list_since(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<StellarObservedPayment>, DomainError> {
        let mut found = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..MAX_LIST_PAGES {
            // Newest first, so reading can stop at the first record older than the
            // window instead of walking the account's entire history.
            let records = self.fetch(cursor.as_deref(), Order::Descending).await?;
            let returned = records.len();

            let mut reached_window_start = false;
            for record in &records {
                if record.created_at()? < since {
                    reached_window_start = true;
                    continue;
                }
                if let Parsed::Deposit(payment) = parse(record, &self.account)? {
                    found.push(*payment);
                }
            }

            if reached_window_start || returned < PAGE_SIZE {
                return Ok(found);
            }
            cursor = records.last().map(|record| record.paging_token.clone());
        }

        // Not "done": reconciling a truncated list would report every payment past
        // the cut as missing from the ledger.
        Err(DomainError::Storage(format!(
            "Horizon payments list exceeded {MAX_LIST_PAGES} pages; the window is too wide"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const SENDER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";

    fn account() -> StellarAddress {
        StellarAddress::parse(PLATFORM).unwrap()
    }

    fn client(server: &MockServer) -> HorizonClient {
        HorizonClient::new(
            reqwest::Client::new(),
            HorizonConfig {
                base_url: server.uri(),
            },
            account(),
        )
    }

    fn tx_hash(n: u64) -> String {
        format!("{n:064x}")
    }

    /// A USDC payment to the platform account; `n` makes its hash and ids unique.
    fn payment(n: u64, created_at: &str) -> Value {
        let id = ((100 + n) << 32) | (1 << 12) | 1;
        json!({
            "id": id.to_string(), "paging_token": id.to_string(),
            "type": "payment", "created_at": created_at,
            "transaction_hash": tx_hash(n), "transaction_successful": true,
            "from": SENDER, "to": PLATFORM, "amount": "50.0000000",
            "asset_type": "credit_alphanum4", "asset_code": "USDC", "asset_issuer": ISSUER,
            "transaction": { "memo_type": "id", "memo": "4242" }
        })
    }

    fn other_operation(n: u64) -> Value {
        let id = ((100 + n) << 32) | (1 << 12) | 1;
        json!({
            "id": id.to_string(), "paging_token": id.to_string(),
            "type": "change_trust", "created_at": "2026-07-01T10:00:00Z"
        })
    }

    fn body(records: Vec<Value>) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "_embedded": { "records": records } }))
    }

    fn endpoint() -> String {
        format!("/accounts/{PLATFORM}/payments")
    }

    #[tokio::test]
    async fn the_feed_asks_for_ascending_joined_payments_after_the_cursor() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(endpoint()))
            .and(query_param("order", "asc"))
            .and(query_param("join", "transactions"))
            .and(query_param("include_failed", "true"))
            .and(query_param("limit", "200"))
            .and(query_param("cursor", "12345"))
            .respond_with(body(vec![payment(1, "2026-07-01T10:00:00Z")]))
            .expect(1)
            .mount(&server)
            .await;

        let page = client(&server)
            .next_page(&account(), Some("12345"))
            .await
            .expect("read");

        assert_eq!(page.payments.len(), 1);
    }

    #[tokio::test]
    async fn the_feed_starts_from_the_beginning_when_there_is_no_cursor() {
        let server = MockServer::start().await;
        // A mock that fails if a `cursor` parameter is sent at all.
        Mock::given(method("GET"))
            .and(path(endpoint()))
            .respond_with(body(vec![]))
            .mount(&server)
            .await;

        client(&server)
            .next_page(&account(), None)
            .await
            .expect("read");

        let requests = server.received_requests().await.unwrap();
        assert!(
            !requests[0].url.query().unwrap().contains("cursor"),
            "{:?}",
            requests[0].url.query()
        );
    }

    #[tokio::test]
    async fn unrelated_operations_still_move_the_cursor_but_are_not_payments() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(body(vec![
                payment(1, "2026-07-01T10:00:00Z"),
                other_operation(2),
                other_operation(3),
            ]))
            .mount(&server)
            .await;

        let page = client(&server)
            .next_page(&account(), None)
            .await
            .expect("read");

        assert_eq!(page.payments.len(), 1);
        assert_eq!(
            page.next_cursor,
            Some((((100 + 3u64) << 32) | (1 << 12) | 1).to_string()),
            "the cursor is the last record examined, not the last payment"
        );
        assert!(page.caught_up, "three of two hundred is a short page");
    }

    #[tokio::test]
    async fn a_full_page_is_not_caught_up() {
        let server = MockServer::start().await;
        let records = (0..PAGE_SIZE as u64).map(other_operation).collect();
        Mock::given(method("GET"))
            .respond_with(body(records))
            .mount(&server)
            .await;

        let page = client(&server)
            .next_page(&account(), None)
            .await
            .expect("read");

        assert!(!page.caught_up, "more may be waiting");
    }

    #[tokio::test]
    async fn an_empty_page_has_no_cursor_and_is_caught_up() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(body(vec![]))
            .mount(&server)
            .await;

        let page = client(&server)
            .next_page(&account(), None)
            .await
            .expect("read");

        assert_eq!(page.next_cursor, None);
        assert!(page.caught_up);
    }

    #[tokio::test]
    async fn a_malformed_payment_to_us_fails_the_page_rather_than_vanishing() {
        let server = MockServer::start().await;
        let mut bad = payment(1, "2026-07-01T10:00:00Z");
        bad["amount"] = json!("lots");
        Mock::given(method("GET"))
            .respond_with(body(vec![bad]))
            .mount(&server)
            .await;

        let result = client(&server).next_page(&account(), None).await;

        assert!(matches!(result, Err(DomainError::Storage(_))));
    }

    #[tokio::test]
    async fn an_http_error_is_an_error_not_an_empty_page() {
        for status in [404, 429, 500] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;

            let result = client(&server).next_page(&account(), None).await;

            assert!(
                matches!(result, Err(DomainError::Storage(_))),
                "{status} must not read as 'nothing new'"
            );
        }
    }

    #[tokio::test]
    async fn the_feed_refuses_an_account_it_was_not_built_for() {
        let server = MockServer::start().await;
        let other = StellarAddress::parse(SENDER).unwrap();

        let result = client(&server).next_page(&other, None).await;

        assert!(result.is_err());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn listing_stops_at_the_start_of_the_window_and_reads_newest_first() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(endpoint()))
            .and(query_param("order", "desc"))
            .respond_with(body(vec![
                payment(3, "2026-07-03T00:00:00Z"),
                payment(2, "2026-07-02T00:00:00Z"),
                payment(1, "2026-06-01T00:00:00Z"), // before the window
            ]))
            .expect(1)
            .mount(&server)
            .await;

        let since = DateTime::parse_from_rfc3339("2026-07-01T00:00:00Z")
            .unwrap()
            .into();
        let found = client(&server).list_since(since).await.expect("listed");

        assert_eq!(found.len(), 2, "the June payment is outside the window");
    }

    #[tokio::test]
    async fn listing_follows_full_pages_to_the_end_of_the_window() {
        let server = MockServer::start().await;
        let first: Vec<Value> = (0..PAGE_SIZE as u64)
            .map(|n| payment(1000 + n, "2026-07-03T00:00:00Z"))
            .collect();
        let last_token = first.last().unwrap()["paging_token"]
            .as_str()
            .unwrap()
            .to_string();
        Mock::given(method("GET"))
            .and(query_param("order", "desc"))
            .and(wiremock::matchers::query_param_is_missing("cursor"))
            .respond_with(body(first))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(query_param("cursor", last_token.as_str()))
            .respond_with(body(vec![payment(5, "2026-07-02T00:00:00Z")]))
            .mount(&server)
            .await;

        let since = DateTime::parse_from_rfc3339("2026-07-01T00:00:00Z")
            .unwrap()
            .into();
        let found = client(&server).list_since(since).await.expect("listed");

        assert_eq!(found.len(), PAGE_SIZE + 1);
    }

    #[tokio::test]
    async fn a_list_that_never_ends_is_an_error_not_a_truncated_success() {
        let server = MockServer::start().await;
        let full: Vec<Value> = (0..PAGE_SIZE as u64)
            .map(|n| payment(n, "2026-07-03T00:00:00Z"))
            .collect();
        Mock::given(method("GET"))
            .respond_with(body(full))
            .mount(&server)
            .await;

        let since = DateTime::parse_from_rfc3339("2026-07-01T00:00:00Z")
            .unwrap()
            .into();
        let result = client(&server).list_since(since).await;

        assert!(
            matches!(result, Err(DomainError::Storage(_))),
            "reconciling a truncated list would report the rest as missing"
        );
    }
}
