use anyhow;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::env;
use log::{info, error};
use uuid;

#[derive(Serialize)]
struct PaystackCustomer {
    email: String,
    first_name: String,
    last_name: String,
}

#[derive(Deserialize)]
pub struct DedicatedAccountResponse {
    pub data: DedicatedAccountData,
}

#[derive(Debug, Clone)]
pub struct PaystackDedicatedAccount {
    pub account_number: String,
    pub bank_name: String,
    pub bank_code: String,
}

#[derive(Deserialize)]
pub struct DedicatedAccountData {
    pub account_name: String,
    pub account_number: String,
    pub bank: Bank,
}

#[derive(Deserialize)]
pub struct Bank {
    pub name: String,
    #[serde(default)]
    pub slug: Option<String>, // Bank slug (e.g., "test-bank", "paystack", etc.)
    #[serde(default)]
    pub code: Option<String>, // Bank code
}

#[derive(Deserialize)]
pub struct BankTransferRequest {
    pub amount: i64, // in naira
    pub bank_code: String,
    pub account_number: String,
    pub narration: Option<String>,
}

pub async fn create_dedicated_account(
    email: String,
    first_name: String,
    last_name: String,
    phone_number: String,
) -> Result<DedicatedAccountData, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let customer_payload = serde_json::json!({
        "email": email,
        "first_name": first_name,
        "last_name": last_name,
        "phone": phone_number,
    });

    // Create customer
    let customer_res = client
        .post("https://api.paystack.co/customer")
        .bearer_auth(&secret_key)
        .json(&customer_payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if customer_res.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = customer_res
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    let customer_code = customer_res["data"]["customer_code"]
        .as_str()
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Missing customer code in Paystack response: {:?}",
                customer_res
            )
        })?;

    // Check if phone is null in response and update customer if needed
    let customer_phone = customer_res["data"]["phone"].as_str();
    if customer_phone.is_none() || customer_phone == Some("") {
        println!("Customer phone is null/empty, updating customer with phone number");

        // Update customer with phone number
        let update_payload = serde_json::json!({
            "first_name": first_name,
            "last_name": last_name,
            "phone": phone_number,
        });

        let update_res = client
            .put(&format!(
                "https://api.paystack.co/customer/{}",
                customer_code
            ))
            .bearer_auth(&secret_key)
            .json(&update_payload)
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        if update_res.get("status") == Some(&serde_json::Value::Bool(false)) {
            let msg = update_res
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Unknown error");
            return Err(anyhow::anyhow!("Paystack customer update error: {}", msg));
        }
    }

    // Create dedicated account
    let preferred_bank =
        env::var("PAYSTACK_PREFERRED_BANK").unwrap_or_else(|_| "test-bank".to_string());
    let payload = serde_json::json!({
        "customer": customer_code,
        "preferred_bank": preferred_bank
    });

    let res = client
        .post("https://api.paystack.co/dedicated_account")
        .bearer_auth(secret_key)
        .json(&payload)
        .send()
        .await?;

    let res_json = res.json::<serde_json::Value>().await?;

    if res_json.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = res_json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    // Deserialize only the "data" section into our DedicatedAccountData model.
    // In test mode for the Test Bank, Paystack may omit a numeric bank code; our Bank
    // struct already treats code/slug as Option, so we don't hard-fail here.
    let data =
        serde_json::from_value::<DedicatedAccountData>(res_json["data"].clone()).map_err(|_| {
            anyhow::anyhow!(
                "Invalid dedicated account data from Paystack: {:?}",
                res_json
            )
        })?;

    Ok(data)
}

pub async fn initiate_paystack_transfer(
    amount: i64,
    bank_code: &str,
    account_number: &str,
    narration: Option<&str>,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    // Step 1: Create transfer recipient
    let recipient_payload = serde_json::json!({
        "type": "nuban",
        "name": "Withdrawal Recipient",
        "account_number": account_number,
        "bank_code": bank_code,
        "currency": "NGN"
    });
    let recipient_res = client
        .post("https://api.paystack.co/transferrecipient")
        .bearer_auth(&secret_key)
        .json(&recipient_payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;
    if recipient_res.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = recipient_res
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }
    let recipient_code = recipient_res["data"]["recipient_code"]
        .as_str()
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Missing recipient_code in Paystack response: {:?}",
                recipient_res
            )
        })?;

    // Step 2: Initiate transfer
    let transfer_payload = serde_json::json!({
        "source": "balance",
        "amount": amount * 100, // convert to kobo
        "recipient": recipient_code,
        "reason": narration.unwrap_or("")
    });
    let transfer_res = client
        .post("https://api.paystack.co/transfer")
        .bearer_auth(&secret_key)
        .json(&transfer_payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;
    if transfer_res.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = transfer_res
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }
    Ok(transfer_res)
}

/// Get list of banks from Paystack
pub async fn get_banks() -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    info!("Fetching banks from Paystack");
    let response = client
        .get("https://api.paystack.co/bank")
        .bearer_auth(&secret_key)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        error!("Paystack API error retrieving banks: {}", msg);
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    let banks_count = response["data"].as_array().map(|a| a.len()).unwrap_or(0);
    info!("Successfully fetched {} banks from Paystack", banks_count);

    Ok(response)
}

/// Resolve bank account details (Name Enquiry)
pub async fn resolve_account(
    account_number: &str,
    bank_code: &str,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let url = format!(
        "https://api.paystack.co/bank/resolve?account_number={}&bank_code={}",
        account_number, bank_code
    );

    let response = client
        .get(&url)
        .bearer_auth(&secret_key)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Initialize a Paystack payment for wallet funding
pub async fn initialize_wallet_payment(
    email: String,
    amount: i64, // amount in NGN (will be converted to kobo)
    account_number: String,
    callback_url: Option<String>,
    save_card: Option<bool>, // Optional flag to save card
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    // Determine redirect callback for Paystack to send the user back to the mobile app
    let redirect_url = callback_url
        .or_else(|| env::var("PAYSTACK_CALLBACK_URL").ok())
        .unwrap_or_else(|| "kudicall://payment-callback".to_string());

    // Preserve webhook URL in metadata so backend knows where webhooks should arrive
    let webhook_url = env::var("PAYSTACK_WEBHOOK_URL").ok();

    let mut metadata = serde_json::json!({
        "account_number": account_number,
        "wallet_topup": true,
        "payment_source": "card_on_paystack"
    });

    // Add save_card flag if provided
    if let Some(save) = save_card {
        metadata["save_card"] = serde_json::Value::Bool(save);
    }

    if let Some(webhook) = webhook_url {
        metadata["webhook_url"] = serde_json::Value::String(webhook);
    }

    let payload = serde_json::json!({
        "email": email,
        "amount": amount * 100, // Convert NGN to kobo
        "currency": "NGN",
        "metadata": metadata,
        "callback_url": redirect_url
    });

    let response = client
        .post("https://api.paystack.co/transaction/initialize")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Initialize Paystack payment for product purchase
pub async fn initialize_product_payment(
    email: String,
    amount: i64, // amount in NGN (will be converted to kobo)
    account_number: String,
    product_id: i32,
    callback_url: Option<String>,
    save_card: Option<bool>,                    // Optional flag to save card
    items_breakdown: Option<serde_json::Value>, // Optional full breakdown of items
    address: Option<String>,                    // Optional delivery address
    additional_note: Option<String>,            // Optional additional notes
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    // Determine redirect callback so Paystack returns user to the mobile app
    let redirect_url = callback_url
        .or_else(|| env::var("PAYSTACK_PRODUCT_CALLBACK_URL").ok())
        .or_else(|| env::var("PAYSTACK_CALLBACK_URL").ok())
        .unwrap_or_else(|| "kudicall://(wallet)/PaymentCallback".to_string());

    // Preserve webhook reference inside metadata
    let webhook_url = env::var("PAYSTACK_WEBHOOK_URL").ok();

    let mut metadata = serde_json::json!({
        "account_number": account_number,
        "product_purchase": true,
        "product_id": product_id,
        "payment_source": "card_on_paystack"
    });

    // Add items breakdown if provided
    if let Some(items) = items_breakdown {
        metadata["items"] = items;
    }

    // Add address if provided
    if let Some(addr) = address {
        metadata["address"] = serde_json::Value::String(addr);
    }

    // Add additional note if provided
    if let Some(note) = additional_note {
        metadata["additional_note"] = serde_json::Value::String(note);
    }

    // Add save_card flag if provided
    if let Some(save) = save_card {
        metadata["save_card"] = serde_json::Value::Bool(save);
    }

    if let Some(webhook) = webhook_url {
        metadata["webhook_url"] = serde_json::Value::String(webhook);
    }

    let payload = serde_json::json!({
        "email": email,
        "amount": amount * 100, // Convert NGN to kobo
        "currency": "NGN",
        "metadata": metadata,
        "callback_url": redirect_url
    });

    let response = client
        .post("https://api.paystack.co/transaction/initialize")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Initialize Paystack payment for multi-store cart purchase.
/// The cart is cached client-side; the mobile app sends a flat list of items and we embed
/// a full breakdown in Paystack metadata so the webhook can distribute funds per seller.
pub async fn initialize_multi_store_payment(
    email: String,
    amount: i64, // total amount in NGN (sum of all items, will be converted to kobo)
    buyer_account_number: String,
    checkout_id: uuid::Uuid,
    stores: serde_json::Value, // expected to be an array of store order objects
    callback_url: Option<String>,
    save_card: Option<bool>,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    // Determine redirect callback so Paystack returns user to the mobile app
    let redirect_url = callback_url
        .or_else(|| env::var("PAYSTACK_PRODUCT_CALLBACK_URL").ok())
        .or_else(|| env::var("PAYSTACK_CALLBACK_URL").ok())
        .unwrap_or_else(|| "kudicall://(wallet)/PaymentCallback".to_string());

    let webhook_url = env::var("PAYSTACK_WEBHOOK_URL").ok();

    // Metadata will drive the multi-store settlement in the webhook handler.
    // `stores` should be shaped like:
    // [
    //   {
    //     "store_id": "...", "store_name": "...", "store_image": "...",
    //     "product_id": 1, "price": 2500.0, "quantity": 1,
    //     "complimentary": [...], "extras": [...],
    //     "address": "...", "additional_note": "...", "total_amount": 5500.0
    //   },
    //   ...
    // ]
    let mut metadata = serde_json::json!({
        "buyer_account_number": buyer_account_number,
        "checkout_id": checkout_id.to_string(),
        "multi_store_purchase": true,
        "stores": stores,
        "payment_source": "card_on_paystack"
    });

    if let Some(save) = save_card {
        metadata["save_card"] = serde_json::Value::Bool(save);
    }

    if let Some(webhook) = webhook_url {
        metadata["webhook_url"] = serde_json::Value::String(webhook);
    }

    let payload = serde_json::json!({
        "email": email,
        "amount": amount * 100, // Convert NGN to kobo
        "currency": "NGN",
        "metadata": metadata,
        "callback_url": redirect_url
    });

    let response = client
        .post("https://api.paystack.co/transaction/initialize")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Charge a saved card for wallet funding
pub async fn charge_saved_card(
    authorization_code: String,
    email: String,
    amount: i64, // amount in NGN (will be converted to kobo)
    account_number: String,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let payload = serde_json::json!({
        "authorization_code": authorization_code,
        "email": email,
        "amount": amount * 100, // Convert NGN to kobo
        "currency": "NGN",
        "metadata": {
            "account_number": account_number,
            "wallet_topup": true,
            "payment_source": "card_on_paystack"
        }
    });

    let response = client
        .post("https://api.paystack.co/transaction/charge_authorization")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Transfer funds from Paystack balance to a dedicated NUBAN account
/// This is used for wallet-to-wallet transfers
/// NOTE: Paystack transfers can only be initiated from Paystack's main balance (source: "balance"),
/// not directly from one dedicated account to another.
/// When money is deposited into a dedicated account, it's held by Paystack.
/// This function transfers from Paystack's balance to the destination dedicated account.
/// To make this work properly, ensure Paystack balance is funded (either manually or via webhook deposits).
///
/// TEST MODE: If SKIP_PAYSTACK_TRANSFERS environment variable is set to "true", this function
/// will skip the actual Paystack API calls and return a mock success response. This is useful
/// for testing without needing valid bank codes or Paystack balance.
pub async fn transfer_between_dedicated_accounts(
    _source_account_number: &str, // Not used directly, but kept for API compatibility
    destination_account_number: &str,
    destination_bank_code: &str, // Bank code associated with the destination dedicated account
    amount: f64,                 // amount in NGN
    narration: Option<&str>,
) -> Result<serde_json::Value, anyhow::Error> {
    // Check if test mode is enabled (skip Paystack transfers)
    let skip_paystack_transfers = env::var("SKIP_PAYSTACK_TRANSFERS")
        .unwrap_or_else(|_| "false".to_string())
        .to_lowercase()
        == "true";

    if skip_paystack_transfers {
        println!(
            "[TEST MODE] Skipping Paystack transfer - Transfer {} NGN to account {} (bank: {})",
            amount, destination_account_number, destination_bank_code
        );

        // Generate a mock transfer reference using timestamp
        use std::time::{SystemTime, UNIX_EPOCH};
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mock_reference = format!("TEST-{}", timestamp);
        let timestamp_rfc3339 = format!("{}", timestamp);

        // Return a mock Paystack transfer response that matches the expected structure
        let mock_response = serde_json::json!({
            "status": true,
            "message": "Transfer queued (TEST MODE)",
            "data": {
                "integration": 0,
                "domain": "test",
                "amount": (amount * 100.0) as i64,
                "currency": "NGN",
                "source": "balance",
                "reason": narration.unwrap_or("Wallet transfer (TEST MODE)"),
                "recipient": {
                    "type": "nuban",
                    "name": "Wallet Transfer Recipient",
                    "account_number": destination_account_number,
                    "bank_code": destination_bank_code,
                    "currency": "NGN"
                },
                "status": "pending",
                "transfer_code": mock_reference.clone(),
                "id": 1,
                "createdAt": timestamp_rfc3339.clone(),
                "updatedAt": timestamp_rfc3339,
                "reference": mock_reference
            }
        });

        return Ok(mock_response);
    }

    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    // Use the bank code stored alongside the wallet's dedicated account
    let bank_code = destination_bank_code.to_string();

    // Step 1: Create or get transfer recipient for destination (dedicated account)
    // Note: We can reuse recipients, but for simplicity, we create a new one each time
    let recipient_payload = serde_json::json!({
        "type": "nuban",
        "name": "Wallet Transfer Recipient",
        "account_number": destination_account_number,
        "bank_code": bank_code,
        "currency": "NGN"
    });

    let recipient_res = client
        .post("https://api.paystack.co/transferrecipient")
        .bearer_auth(&secret_key)
        .json(&recipient_payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if recipient_res.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = recipient_res
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Failed to create recipient: {}", msg));
    }

    let recipient_code = recipient_res["data"]["recipient_code"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing recipient_code in Paystack response"))?;

    // Step 2: Initiate transfer from Paystack's main balance to destination dedicated account
    // IMPORTANT: This requires Paystack's balance to have sufficient funds.
    // Money deposited into dedicated accounts is held by Paystack, but transfers must
    // come from Paystack's main balance, not from individual dedicated accounts.
    let amount_kobo = (amount * 100.0) as i64;
    let transfer_payload = serde_json::json!({
        "source": "balance",
        "amount": amount_kobo,
        "recipient": recipient_code,
        "reason": narration.unwrap_or("Wallet transfer")
    });

    let transfer_res = client
        .post("https://api.paystack.co/transfer")
        .bearer_auth(&secret_key)
        .json(&transfer_payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if transfer_res.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = transfer_res
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!(
            "Transfer failed: {}. Note: Ensure Paystack balance has sufficient funds.",
            msg
        ));
    }

    Ok(transfer_res)
}

/// Get Paystack public key for frontend use
pub fn get_public_key() -> Result<String, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");

    // Convert secret key to public key (replace sk_ with pk_)
    if secret_key.starts_with("sk_test_") {
        Ok(secret_key.replace("sk_test_", "pk_test_"))
    } else if secret_key.starts_with("sk_live_") {
        Ok(secret_key.replace("sk_live_", "pk_live_"))
    } else {
        Err(anyhow::anyhow!("Invalid Paystack secret key format"))
    }
}

/// Charge a card directly using card details
/// Returns a response that may require additional steps (PIN, OTP, etc.)
pub async fn charge_card_directly(
    email: String,
    amount: i64, // amount in NGN
    card_number: String,
    cvv: String,
    expiry_month: String,
    expiry_year: String,
    account_number: String,
    pin: Option<String>,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let mut payload = serde_json::json!({
        "email": email,
        "amount": amount * 100, // Convert NGN to kobo
        "card": {
            "number": card_number,
            "cvv": cvv,
            "expiry_month": expiry_month,
            "expiry_year": expiry_year
        },
        "metadata": {
            "account_number": account_number,
            "wallet_topup": true,
            "payment_source": "card_on_paystack"
        }
    });

    // Add PIN if provided
    if let Some(pin_value) = pin {
        payload["pin"] = serde_json::Value::String(pin_value);
    }

    let response = client
        .post("https://api.paystack.co/charge")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Submit PIN for a charge
pub async fn submit_pin(
    reference: String,
    pin: String,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let payload = serde_json::json!({
        "reference": reference,
        "pin": pin
    });

    let response = client
        .post("https://api.paystack.co/charge/submit_pin")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}

/// Submit OTP for a charge
pub async fn submit_otp(
    reference: String,
    otp: String,
) -> Result<serde_json::Value, anyhow::Error> {
    let secret_key = env::var("PAYSTACK_SECRET_KEY").expect("PAYSTACK_SECRET_KEY must be set");
    let client = Client::new();

    let payload = serde_json::json!({
        "reference": reference,
        "otp": otp
    });

    let response = client
        .post("https://api.paystack.co/charge/submit_otp")
        .bearer_auth(&secret_key)
        .json(&payload)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    if response.get("status") == Some(&serde_json::Value::Bool(false)) {
        let msg = response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(anyhow::anyhow!("Paystack error: {}", msg));
    }

    Ok(response)
}
