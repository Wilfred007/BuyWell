use anyhow;
use base64::{engine::general_purpose, Engine as _};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use crate::config::MonnifyConfig;

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyLoginResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<LoginResponseBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LoginResponseBody {
    #[serde(rename = "accessToken")]
    pub access_token: String,
    #[serde(rename = "expiresIn")]
    pub expires_in: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyReservedAccountRequest {
    #[serde(rename = "accountReference")]
    pub account_reference: String,
    #[serde(rename = "accountName")]
    pub account_name: String,
    #[serde(rename = "currencyCode")]
    pub currency_code: String,
    #[serde(rename = "contractCode")]
    pub contract_code: String,
    #[serde(rename = "customerEmail")]
    pub customer_email: String,
    #[serde(rename = "customerName")]
    pub customer_name: String,
    pub bvn: Option<String>,
    pub nin: Option<String>,
    #[serde(rename = "getAllAvailableBanks")]
    pub get_all_available_banks: bool,
    #[serde(rename = "preferredBanks")]
    pub preferred_banks: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyCustomerAccountsResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<MonnifyPaginatedResponse<MonnifyWalletItem>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyPaginatedResponse<T> {
    pub content: Vec<T>,
    #[serde(rename = "totalElements")]
    pub total_elements: Option<u32>,
    #[serde(rename = "totalPages")]
    pub total_pages: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyWalletItem {
    #[serde(rename = "accountReference", alias = "walletReference")]
    pub wallet_reference: String,
    #[serde(rename = "accountName", alias = "walletName")]
    pub wallet_name: String,
    #[serde(rename = "accountNumber")]
    pub account_number: Option<String>,
    #[serde(rename = "topUpAccountDetails")]
    pub top_up_account_details: Option<TopUpAccountDetails>,
    #[serde(rename = "accounts")]
    pub accounts: Option<Vec<AccountDetails>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TopUpAccountDetails {
    #[serde(rename = "bankCode")]
    pub bank_code: String,
    #[serde(rename = "bankName")]
    pub bank_name: String,
    #[serde(rename = "accountNumber")]
    pub account_number: String,
    #[serde(rename = "accountName")]
    pub account_name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyReservedAccountResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<ReservedAccountResponseBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReservedAccountResponseBody {
    #[serde(rename = "contractCode")]
    pub contract_code: String,
    #[serde(rename = "accountReference")]
    pub account_reference: String,
    #[serde(rename = "accounts")]
    pub accounts: Vec<AccountDetails>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AccountDetails {
    #[serde(rename = "bankCode")]
    pub bank_code: String,
    #[serde(rename = "bankName")]
    pub bank_name: String,
    #[serde(rename = "accountNumber")]
    pub account_number: String,
    #[serde(rename = "accountName")]
    pub account_name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WalletResponseBody {
    #[serde(rename = "walletReference")]
    pub wallet_reference: String,
    #[serde(rename = "walletName")]
    pub account_name: String,
    #[serde(rename = "accountNumber")]
    pub account_number: String,
    #[serde(rename = "bankName")]
    pub bank_name: String,
    #[serde(rename = "bankCode")]
    pub bank_code: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyBankListResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<Vec<MonnifyBank>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MonnifyBank {
    pub name: String,
    pub code: String,
    #[serde(rename = "nipBankCode")]
    pub nip_bank_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyValidateAccountResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<MonnifyValidateAccountBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyValidateAccountBody {
    #[serde(rename = "accountNumber")]
    pub account_number: String,
    #[serde(rename = "accountName")]
    pub account_name: String,
    #[serde(rename = "bankCode")]
    pub bank_code: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifySingleDisbursementRequest {
    pub amount: f64,
    pub reference: String,
    pub narration: String,
    #[serde(rename = "destinationBankCode")]
    pub destination_bank_code: String,
    #[serde(rename = "destinationAccountNumber")]
    pub destination_account_number: String,
    pub currency: String,
    #[serde(rename = "sourceAccountNumber")]
    pub source_account_number: String,
    #[serde(rename = "async")]
    pub is_async: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifySingleDisbursementResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<MonnifyDisbursementBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyDisbursementBody {
    pub amount: f64,
    pub reference: String,
    pub status: String,
    #[serde(rename = "dateCreated")]
    pub date_created: Option<String>,
    #[serde(rename = "totalFee")]
    pub total_fee: Option<f64>,
    #[serde(rename = "destinationAccountName")]
    pub destination_account_name: Option<String>,
    #[serde(rename = "destinationBankName")]
    pub destination_bank_name: Option<String>,
    #[serde(rename = "destinationAccountNumber")]
    pub destination_account_number: Option<String>,
    #[serde(rename = "destinationBankCode")]
    pub destination_bank_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyInitiateTransactionRequest {
    pub amount: f64,
    #[serde(rename = "customerName")]
    pub customer_name: String,
    #[serde(rename = "customerEmail")]
    pub customer_email: String,
    #[serde(rename = "paymentReference")]
    pub payment_reference: String,
    #[serde(rename = "paymentDescription")]
    pub payment_description: String,
    #[serde(rename = "currencyCode")]
    pub currency_code: String,
    #[serde(rename = "contractCode")]
    pub contract_code: String,
    #[serde(rename = "redirectUrl")]
    pub redirect_url: String,
    #[serde(rename = "paymentMethods")]
    pub payment_methods: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyInitiateTransactionResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<InitiateTransactionResponseBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InitiateTransactionResponseBody {
    #[serde(rename = "checkoutUrl")]
    pub checkout_url: String,
    #[serde(rename = "paymentReference")]
    pub payment_reference: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyDisbursementBalanceResponse {
    #[serde(rename = "requestSuccessful")]
    pub request_successful: bool,
    #[serde(rename = "responseMessage")]
    pub response_message: String,
    #[serde(rename = "responseCode")]
    pub response_code: String,
    #[serde(rename = "responseBody")]
    pub response_body: Option<MonnifyDisbursementBalanceBody>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MonnifyDisbursementBalanceBody {
    #[serde(rename = "availableBalance")]
    pub available_balance: f64,
    #[serde(rename = "ledgerBalance")]
    pub ledger_balance: f64,
}

pub struct MonnifyService {
    config: MonnifyConfig,
    client: Client,
}

impl MonnifyService {
    pub fn new(config: MonnifyConfig) -> Self {
        let client = Client::builder()
            .user_agent("KudiCall/1.0")
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            config,
            client,
        }
    }

    pub async fn get_access_token(&self) -> Result<String, anyhow::Error> {
        let auth_str = format!("{}:{}", self.config.api_key, self.config.secret_key);
        let encoded_auth = general_purpose::STANDARD.encode(auth_str);

        // Diagnostic: print raw config value as loaded from env
        let raw_env = std::env::var("MONNIFY_BASE_URL").unwrap_or_else(|_| "NOT_SET".to_string());
        log::info!("[Monnify] Raw MONNIFY_BASE_URL from env: '{}'", raw_env);
        log::info!("[Monnify] Config base_url value: '{}'", self.config.base_url);

        // Diagnostic: check for proxy settings
        let http_proxy = std::env::var("http_proxy").unwrap_or_else(|_| "NONE".to_string());
        let https_proxy = std::env::var("https_proxy").unwrap_or_else(|_| "NONE".to_string());
        let all_proxy = std::env::var("all_proxy").unwrap_or_else(|_| "NONE".to_string());
        log::info!("[Monnify] Proxy settings: http='{}', https='{}', all='{}'", http_proxy, https_proxy, all_proxy);

        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let login_url = format!("{}/api/v1/auth/login", base_url);
        log::info!("[Monnify] Resolved login URL: '{}'", login_url);

        println!("DEBUG: [Monnify] Sending login request to: {}", login_url);
        let response = self.client
            .post(&login_url)
            .header("Authorization", format!("Basic {}", encoded_auth))
            .send()
            .await?;

        println!("DEBUG: [Monnify] Login response status: {}", response.status());
        let login_res: MonnifyLoginResponse = response.json().await?;

        if !login_res.request_successful {
            return Err(anyhow::anyhow!("Monnify login failed: {}", login_res.response_message));
        }

        let body = login_res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify login"))?;
        Ok(body.access_token)
    }

    pub async fn create_wallet(
        &self,
        reference: String,
        account_name: String,
        customer_name: String,
        customer_email: String,
        id_number: String,
        id_type: String,
    ) -> Result<AccountDetails, anyhow::Error> {
        let token = self.get_access_token().await?;

        let payload = MonnifyReservedAccountRequest {
            account_reference: reference,
            account_name,
            currency_code: "NGN".to_string(),
            contract_code: self.config.contract_code.clone(),
            customer_email,
            customer_name,
            bvn: if id_type.to_uppercase() == "BVN" { Some(id_number.clone()) } else { None },
            nin: if id_type.to_uppercase() == "NIN" { Some(id_number) } else { None },
            get_all_available_banks: false,
            preferred_banks: vec!["50515".to_string()], // Default to Moniepoint as per documentation
        };

        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let wallet_url = format!("{}/api/v2/bank-transfer/reserved-accounts", base_url);
        log::info!("Monnify Reserved Account Creation URL: {}", wallet_url);

        let response = self.client
            .post(&wallet_url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Reserved Account Response ({}): {}", status, body_str);

        let wallet_res: MonnifyReservedAccountResponse = serde_json::from_str(&body_str)?;

        if !wallet_res.request_successful {
            return Err(anyhow::anyhow!("Monnify reserved account creation failed: {}", wallet_res.response_message));
        }

        let body = wallet_res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify reserved account creation"))?;
        
        let account = body.accounts.first().ok_or_else(|| anyhow::anyhow!("No bank accounts returned by Monnify"))?;

        Ok(AccountDetails {
            bank_code: account.bank_code.clone(),
            bank_name: account.bank_name.clone(),
            account_number: account.account_number.clone(),
            account_name: account.account_name.clone(),
        })
    }

    pub async fn get_reserved_account_details(
        &self,
        account_reference: &str,
    ) -> Result<ReservedAccountResponseBody, anyhow::Error> {
        let token = self.get_access_token().await?;

        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let url = format!("{}/api/v2/bank-transfer/reserved-accounts/{}", base_url, account_reference);
        log::info!("Monnify Get Reserved Account Details URL: {}", url);

        let response = self.client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Get Reserved Account Details Response ({}): {}", status, body_str);

        let wallet_res: MonnifyReservedAccountResponse = serde_json::from_str(&body_str)?;

        if !wallet_res.request_successful {
            return Err(anyhow::anyhow!("Monnify fetch reserved account failed: {}", wallet_res.response_message));
        }

        wallet_res.response_body.ok_or_else(|| {
            anyhow::anyhow!("Missing response body in Monnify fetch reserved account")
        })
    }

    pub async fn get_customer_reserved_accounts(
        &self,
        customer_email: &str,
    ) -> Result<Vec<MonnifyWalletItem>, anyhow::Error> {
        let token = self.get_access_token().await?;

        let base_url = self.config.base_url.trim().trim_end_matches('/');
        // Use the Reserved Accounts filter endpoint which is correct for virtual accounts
        let url = format!("{}/api/v2/bank-transfer/reserved-accounts/filter?customerEmail={}", base_url, customer_email);
        log::info!("Monnify Get Customer Reserved Accounts URL: {}", url);

        let response = self.client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        
        if !status.is_success() && !body_str.contains("requestSuccessful") {
            return Err(anyhow::anyhow!("Monnify API error ({}): {}", status, body_str));
        }

        let res: MonnifyCustomerAccountsResponse = match serde_json::from_str(&body_str) {
            Ok(r) => r,
            Err(e) => {
                log::error!("Deserialization failed for Monnify response. Body: {}", body_str);
                return Err(anyhow::anyhow!("Failed to parse Monnify response: {}", e));
            }
        };

        if !res.request_successful {
            // "99" often means no records found for filter
            if res.response_code == "99" || res.response_message.contains("Cannot find") {
                return Ok(vec![]);
            }
            return Err(anyhow::anyhow!("Monnify fetch customer accounts failed: {}", res.response_message));
        }

        Ok(res.response_body.map(|b| b.content).unwrap_or_default())
    }

    pub async fn get_banks(&self) -> Result<Vec<MonnifyBank>, anyhow::Error> {
        let token = self.get_access_token().await?;
        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let url = format!("{}/api/v1/banks", base_url);
        log::info!("Monnify Get Banks URL: {}", url);

        let response = self.client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Get Banks Response ({}): {}", status, body_str);

        let res: MonnifyBankListResponse = serde_json::from_str(&body_str)?;

        if !res.request_successful {
            return Err(anyhow::anyhow!("Monnify get banks failed: {}", res.response_message));
        }

        res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify get banks"))
    }

    pub async fn validate_account(
        &self,
        account_number: &str,
        bank_code: &str,
    ) -> Result<MonnifyValidateAccountBody, anyhow::Error> {
        let token = self.get_access_token().await?;
        let base_url = self.config.base_url.trim().trim_end_matches('/');
        // The endpoint is GET /api/v1/disbursements/account/validate?accountNumber=X&bankCode=Y
        let url = format!("{}/api/v1/disbursements/account/validate?accountNumber={}&bankCode={}", base_url, account_number, bank_code);
        log::info!("Monnify Validate Account URL: {}", url);

        let response = self.client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Validate Account Response ({}): {}", status, body_str);

        let res: MonnifyValidateAccountResponse = serde_json::from_str(&body_str)?;

        if !res.request_successful {
            return Err(anyhow::anyhow!("Monnify validate account failed: {}", res.response_message));
        }

        res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify validate account"))
    }

    pub async fn initiate_single_transfer(
        &self,
        amount: f64,
        reference: String,
        narration: String,
        destination_bank_code: String,
        destination_account_number: String,
    ) -> Result<MonnifyDisbursementBody, anyhow::Error> {
        let source_account_number = self.config.source_account_number.clone()
            .ok_or_else(|| anyhow::anyhow!("MONNIFY_SOURCE_ACCOUNT must be set in .env for withdrawals"))?;
        let token = self.get_access_token().await?;
        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let url = format!("{}/api/v2/disbursements/single", base_url);
        log::info!("Monnify Single Transfer URL: {}", url);

        let payload = MonnifySingleDisbursementRequest {
            amount,
            reference,
            narration,
            destination_bank_code,
            destination_account_number,
            currency: "NGN".to_string(),
            source_account_number,
            is_async: true,
        };

        let response = self.client
            .post(&url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Single Transfer Response ({}): {}", status, body_str);

        let res: MonnifySingleDisbursementResponse = serde_json::from_str(&body_str)?;

        if !res.request_successful {
            return Err(anyhow::anyhow!("Monnify transfer failed: {}", res.response_message));
        }

        res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify transfer"))
    }

    pub async fn initiate_transaction(
        &self,
        amount: f64,
        reference: String,
        customer_name: String,
        customer_email: String,
        description: String,
        redirect_url: String,
    ) -> Result<InitiateTransactionResponseBody, anyhow::Error> {
        let token = self.get_access_token().await?;
        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let url = format!("{}/api/v1/merchant/transactions/init-transaction", base_url);
        log::info!("Monnify Initiate Transaction URL: {}", url);

        let payload = MonnifyInitiateTransactionRequest {
            amount,
            customer_name,
            customer_email,
            payment_reference: reference,
            payment_description: description,
            currency_code: "NGN".to_string(),
            contract_code: self.config.contract_code.clone(),
            redirect_url,
            payment_methods: vec!["CARD".to_string()],
        };

        println!("DEBUG: [Monnify] Sending initiate transaction request to: {}", url);
        let response = self.client
            .post(&url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await?;

        let status = response.status();
        println!("DEBUG: [Monnify] Response status: {}", status);
        let body_str = response.text().await?;

        let res: MonnifyInitiateTransactionResponse = serde_json::from_str(&body_str)?;

        if !res.request_successful {
            return Err(anyhow::anyhow!("Monnify transaction initiation failed: {}", res.response_message));
        }

        res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify transaction initiation"))
    }

    pub async fn get_disbursement_balance(&self) -> Result<MonnifyDisbursementBalanceBody, anyhow::Error> {
        let token = self.get_access_token().await?;
        let base_url = self.config.base_url.trim().trim_end_matches('/');
        let url = format!("{}/api/v1/disbursements/wallet/balance", base_url);
        log::info!("Monnify Get Disbursement Balance URL: {}", url);

        let response = self.client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?;

        let status = response.status();
        let body_str = response.text().await?;
        log::debug!("Monnify Get Disbursement Balance Response ({}): {}", status, body_str);

        let res: MonnifyDisbursementBalanceResponse = serde_json::from_str(&body_str)?;

        if !res.request_successful {
            return Err(anyhow::anyhow!("Monnify get disbursement balance failed: {}", res.response_message));
        }

        res.response_body.ok_or_else(|| anyhow::anyhow!("Missing response body in Monnify get disbursement balance"))
    }
}
