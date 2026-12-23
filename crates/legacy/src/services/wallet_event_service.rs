use chrono::Utc;
use log::{error, info};
use serde_json;

use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};

#[derive(Clone)]
pub struct WalletEventService {
    user_connections: UserConnMap,
}

impl WalletEventService {
    pub fn new(user_connections: UserConnMap) -> Self {
        Self { user_connections }
    }

    /// Broadcast wallet balance update to a specific user
    pub async fn broadcast_balance_update(
        &self,
        user_id: &str,
        new_balance: f64,
        transaction_type: &str,
        amount: f64,
        transaction_id: &str,
    ) {
        let timestamp = Utc::now().to_rfc3339();

        let message = WsOutgoingMessage::WalletBalanceUpdated {
            user_id: user_id.to_string(),
            new_balance,
            transaction_type: transaction_type.to_string(),
            amount,
            transaction_id: transaction_id.to_string(),
            timestamp,
        };

        self.send_message_to_user(user_id, message).await;
    }

    /// Broadcast an order status change to everyone with access to the order
    /// (buyer, seller, and anyone in `shared_order_access`).
    pub async fn broadcast_order_status_updated(
        &self,
        recipient_user_ids: &[String],
        order_id: &str,
        new_status: &str,
    ) {
        let timestamp = Utc::now().to_rfc3339();
        let message = WsOutgoingMessage::OrderStatusUpdated {
            order_id: order_id.to_string(),
            new_status: new_status.to_string(),
            timestamp,
        };

        for user_id in recipient_user_ids {
            self.send_message_to_user(user_id, message.clone()).await;
        }
    }

    /// Broadcast wallet transaction notification to a specific user
    pub async fn broadcast_transaction_notification(
        &self,
        user_id: &str,
        transaction_type: &str,
        amount: f64,
        description: &str,
        transaction_id: &str,
    ) {
        let timestamp = Utc::now().to_rfc3339();

        let message = WsOutgoingMessage::WalletTransactionNotification {
            user_id: user_id.to_string(),
            transaction_type: transaction_type.to_string(),
            amount,
            description: description.to_string(),
            transaction_id: transaction_id.to_string(),
            timestamp,
        };

        self.send_message_to_user(user_id, message).await;
    }

    /// Broadcast deposit notification
    pub async fn broadcast_deposit(
        &self,
        user_id: &str,
        new_balance: f64,
        amount: f64,
        transaction_id: &str,
    ) {
        // Send balance update
        self.broadcast_balance_update(user_id, new_balance, "deposit", amount, transaction_id)
            .await;

        // Send transaction notification
        let description = format!("Wallet funded with ₦{:.2}", amount); // Expecting Naira
        self.broadcast_transaction_notification(
            user_id,
            "deposit",
            amount,
            &description,
            transaction_id,
        )
        .await;
    }

    /// Broadcast withdrawal notification
    pub async fn broadcast_withdrawal(
        &self,
        user_id: &str,
        new_balance: f64,
        amount: f64,
        transaction_id: &str,
    ) {
        // Send balance update
        self.broadcast_balance_update(user_id, new_balance, "withdrawal", amount, transaction_id)
            .await;

        // Send transaction notification
        let description = format!("Withdrawal of ₦{:.2} initiated", amount);
        self.broadcast_transaction_notification(
            user_id,
            "withdrawal",
            amount,
            &description,
            transaction_id,
        )
        .await;
    }

    /// Broadcast transfer notifications (for both sender and receiver)
    pub async fn broadcast_transfer(
        &self,
        sender_id: &str,
        receiver_id: &str,
        sender_new_balance: f64,
        receiver_new_balance: f64,
        amount: f64,
        transaction_id: &str,
    ) {
        // Notify sender
        self.broadcast_balance_update(
            sender_id,
            sender_new_balance,
            "transfer_out",
            amount,
            transaction_id,
        )
        .await;

        let sender_description = format!("Transfer of ₦{:.2} sent", amount);
        self.broadcast_transaction_notification(
            sender_id,
            "transfer_out",
            amount,
            &sender_description,
            transaction_id,
        )
        .await;

        // Notify receiver
        self.broadcast_balance_update(
            receiver_id,
            receiver_new_balance,
            "transfer_in",
            amount,
            transaction_id,
        )
        .await;

        let receiver_description = format!("Transfer of ₦{:.2} received", amount);
        self.broadcast_transaction_notification(
            receiver_id,
            "transfer_in",
            amount,
            &receiver_description,
            transaction_id,
        )
        .await;
    }

    /// Helper method to send a message to a specific user
    async fn send_message_to_user(&self, user_id: &str, message: WsOutgoingMessage) {
        if let Some(sessions) = self.user_connections.get(user_id) {
            match serde_json::to_string(&message) {
                Ok(json) => {
                    info!("Sending wallet event to user {} ({} session(s)): {:?}", user_id, sessions.len(), message);
                    for addr in sessions.iter() {
                        addr.do_send(SendText(json.clone()));
                    }
                }
                Err(e) => {
                    error!("Failed to serialize wallet event message: {}", e);
                }
            }
        } else {
            info!(
                "User {} not connected, skipping wallet event notification",
                user_id
            );
        }
    }

    /// Check if a user is connected
    pub fn is_user_connected(&self, user_id: &str) -> bool {
        self.user_connections.contains_key(user_id)
    }

    /// Get the number of connected users
    pub fn connected_users_count(&self) -> usize {
        self.user_connections.len()
    }

    /// Broadcast escrow created notification to seller
    pub async fn broadcast_escrow_created(
        &self,
        seller_id: &str,
        order_id: &str,
        amount: f64,
        release_type: &str, // "on_delivery" or "custom_date"
        release_date: Option<chrono::DateTime<chrono::Utc>>,
    ) {
        let timestamp = Utc::now().to_rfc3339();
        let release_date_str = release_date.map(|d| d.to_rfc3339());

        let (release_in_hours, message) = if release_type == "custom_date" {
            if let Some(rd) = release_date {
                let hours = (rd - Utc::now()).num_hours();
                (
                    Some(hours),
                    format!(
                        "Payment of ₦{:.2} will be released in {} hours",
                        amount, hours
                    ),
                )
            } else {
                (None, format!("Payment of ₦{:.2} is held in escrow", amount))
            }
        } else {
            (
                None,
                format!(
                    "Payment of ₦{:.2} will be released when order is delivered",
                    amount
                ),
            )
        };

        let message_ws = WsOutgoingMessage::EscrowCreated {
            order_id: order_id.to_string(),
            amount,
            release_type: release_type.to_string(),
            release_date: release_date_str,
            release_in_hours,
            message,
            timestamp,
        };

        self.send_message_to_user(seller_id, message_ws).await;
    }

    /// Broadcast escrow released notification to seller
    pub async fn broadcast_escrow_released(
        &self,
        seller_id: &str,
        order_id: &str,
        escrow_id: &str,
        amount: f64,
        new_balance: f64,
    ) {
        let timestamp = Utc::now().to_rfc3339();

        let message = WsOutgoingMessage::EscrowReleased {
            order_id: order_id.to_string(),
            escrow_id: escrow_id.to_string(),
            amount,
            new_balance,
            timestamp,
        };

        self.send_message_to_user(seller_id, message).await;

        // Also send balance update
        self.broadcast_balance_update(seller_id, new_balance, "escrow_release", amount, escrow_id)
            .await;

        // Send transaction notification
        let description = format!("Escrow payment of ₦{:.2} released", amount);
        self.broadcast_transaction_notification(
            seller_id,
            "escrow_release",
            amount,
            &description,
            escrow_id,
        )
        .await;
    }
}
