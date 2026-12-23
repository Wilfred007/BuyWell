# BuyWell

A real-time communication and commerce platform backend built with Rust. Kudicall enables voice/video calling, end-to-end encrypted messaging, and in-app payments — designed for the Nigerian market with PSTN fallback via physical SIM cards.

---

## Table of Contents

- [Overview](#overview)
- [Tech Stack](#tech-stack)
- [Architecture](#architecture)
- [Features](#features)
- [Getting Started](#getting-started)
- [Environment Variables](#environment-variables)
- [API Reference](#api-reference)
- [WebSocket Protocol](#websocket-protocol)
- [Push Notifications](#push-notifications)
- [Database](#database)
- [Deployment](#deployment)

---

## Overview

Kudicall is a super-app combining:

- **Real-time calling** — WebRTC voice/video via LiveKit with iOS CallKit and Android ConnectionService integration
- **Encrypted messaging** — AES-256-GCM per-conversation encryption with RSA key exchange
- **Commerce** — Product catalog, cart, orders, escrow, and wallet-to-wallet payments
- **PSTN fallback** — When a callee is offline, the system dials their real phone number through LiveKit SIP trunks backed by up to 8 physical SIM cards

---

## Tech Stack

| Layer | Technology |
|---|---|
| Language | Rust (edition 2021) |
| Web Framework | Actix-Web 4 |
| Database | PostgreSQL 15 via SQLx 0.8 |
| Cache / Pub-Sub | Redis |
| Real-time | WebSockets (actix-web-actors) + LiveKit WebRTC |
| Search | Typesense 0.25 |
| Vector Search | Qdrant + CLIP embeddings |
| AI | Google Gemini API, Google Vision API |
| Push Notifications | Apple APNs (VoIP/PushKit) + Firebase FCM HTTP v1 |
| File Storage | Cloudflare Images + Cloudflare R2 |
| Payments | Monnify, Paystack |
| OTP / SMS | Termii |
| Auth | JWT (HS256), Argon2/bcrypt, OTP-based phone auth |

---

## Architecture

```
src/
├── main.rs                    # App bootstrap, service wiring, HTTP server
├── config/                    # Config structs loaded from environment
├── db/                        # SQLx connection pool
├── routes/                    # Route registration (all under /v1/*)
├── handlers/                  # HTTP + WebSocket request handlers
│   ├── ws_handler.rs          # WebSocket actor (calls, chat, wallet events)
│   └── ws_message_handlers/   # StartCall, UpdateCallStatus handlers
├── services/                  # Business logic layer (60+ services)
│   ├── call/                  # Call lifecycle: initiation, notification, timeout
│   ├── apns_service.rs        # Apple PushKit VoIP push notifications
│   ├── firebase_service.rs    # Android FCM push notifications
│   ├── direct_call_service.rs # PSTN fallback via LiveKit SIP
│   └── pstn_fallback_service.rs
├── models/                    # Data models and DTOs
├── middleware/                # Auth, rate limiting, interaction tracking
├── jobs/                      # Background workers (image processing, Typesense sync)
└── utils/                     # JWT, LiveKit token generation, pagination
```

**Request flow:** HTTP → actix-web middleware (JWT auth, rate limit) → handler → service → SQLx → response

**WebSocket flow:** Client connects to `/v1/ws?token=<jwt>` → actor registered in shared `DashMap` → messages dispatched to handlers → responses pushed directly to target user's actor address

---

## Features

### Calling
- WebSocket-based call signaling (`StartCall` → `IncomingCall` → `CallAccepted`)
- LiveKit WebRTC rooms for audio/video
- iOS VoIP pushes via APNs PushKit (wakes locked/silent devices, triggers CallKit)
- Android FCM high-priority pushes with full-screen intent
- Call questionnaire system (intent, urgency, description) for vendor calls
- PSTN fallback — dials callee's real phone when offline (up to 8 SIM cards)
- Call queue management and availability modes
- 30-second timeout with automatic cleanup

### Messaging
- End-to-end encrypted chat (AES-256-GCM, per-conversation symmetric keys)
- Message types: text, image, file, audio, video, money request, cart, custom
- Real-time delivery via WebSocket
- Typing indicators, read receipts, reactions, replies, forwarding, editing, deletion
- Chat assignment and routing for vendor teams

### Commerce
- Store management with business hours, KYC, and analytics
- Product catalog with CLIP-based visual search
- Service listings with flexible pricing (fixed, hourly, range)
- **No approval required** — Products and services are immediately available after creation
- **Client-side cart** — Cart state lives in local SQLite database on buyer's device
- **Server-side quote locking** — Vendors submit locked quotes for hourly/range services via REST API
- **Real-time cart sync** — Multi-device cart synchronization via WebSocket + silent background pushes
- **Polymorphic checkout** — Single endpoint handles both product and service payments
- Order management and order edit proposals
- Keyword/category-based chat routing
- Instant products and services (created on-the-fly during calls)

### Payments & Wallet
- In-app wallets backed by Monnify (virtual bank accounts)
- Wallet-to-wallet transfers with PIN verification
- Escrow for orders with configurable release conditions
- Real-time balance updates via WebSocket
- Withdrawals to bank accounts

---

## Getting Started

### Prerequisites

- Rust (stable, 1.75+)
- Docker and Docker Compose
- PostgreSQL client (`psql`) for database inspection

### 1. Clone the repository

```bash
git clone https://github.com/KudiCall/kudicall-backend.git
cd kudicall-backend
```

### 2. Start infrastructure services

```bash
docker-compose up -d
```

This starts:
| Service | Port |
|---|---|
| PostgreSQL 15 | 5434 |
| Redis Stack | 6379 |
| LiveKit Server | 7880 / 7881 |
| Typesense | 8108 |

### 3. Configure environment

```bash
cp .env.example .env
```

Fill in the required values — see [Environment Variables](#environment-variables).

### 4. Add APNs VoIP key

Place your `.p8` key file from Apple Developer Portal at `config/apns_voip_key.p8`, then convert it to SEC1 format:

```bash
# Apple provides P8 keys in PKCS#8 format (BEGIN PRIVATE KEY)
# The Rust APNs library requires SEC1 format (BEGIN EC PRIVATE KEY)
openssl ec -in config/apns_voip_key.p8 -out config/apns_voip_key_sec1.p8

# Update .env to use the converted key
# APNS_VOIP_KEY_PATH=config/apns_voip_key_sec1.p8
```

**Why this is needed:** The `openssl ec` command reads the PKCS#8 key from Apple and outputs it in SEC1 format that the Rust APNs library expects. No code changes or new Apple credentials are required.

### 5. Run the server

```bash
cargo run
```

The server starts on `http://0.0.0.0:8080`. Migrations run automatically on startup.

### 6. Verify

```bash
curl http://localhost:8080/v1/health
```

Expected response:
```json
{
  "success": true,
  "message": "System status: healthy",
  "data": { "status": "healthy", ... }
}
```

---

## Environment Variables

| Variable | Required | Description |
|---|---|---|
| `DATABASE_URL` | ✅ | PostgreSQL connection string |
| `REDIS_URL` | ✅ | Redis connection string |
| `SERVER_HOST` | | Bind host (default: `0.0.0.0`) |
| `SERVER_PORT` | | Bind port (default: `8080`) |
| `JWT_SECRET` | ✅ | Secret for signing JWT tokens |
| `SESSION_DURATION_HOURS` | | JWT expiry in hours (default: `192`) |
| `TERMII_API_KEY` | ✅ | Termii API key for OTP SMS delivery |
| `GOOGLE_GEMINI_API_KEY` | | Google Gemini API key for AI features |
| `PAYSTACK_SECRET_KEY` | ✅ | Paystack secret key for KYC and payments |
| `MONNIFY_API_KEY` | ✅ | Monnify API key for wallet provider |
| `MONNIFY_SECRET_KEY` | ✅ | Monnify secret key |
| `MONNIFY_CONTRACT_CODE` | ✅ | Monnify contract code |
| `CLOUDFLARE_ACCOUNT_ID` | ✅ | Cloudflare account ID for image storage |
| `CLOUDFLARE_API_TOKEN` | ✅ | Cloudflare API token |
| `CLOUDFLARE_R2_BUCKET_NAME` | | R2 bucket name for file storage |
| `CLOUDFLARE_R2_ACCESS_KEY_ID` | | R2 access key |
| `CLOUDFLARE_R2_SECRET_ACCESS_KEY` | | R2 secret key |
| `CLOUDFLARE_R2_ENDPOINT` | | R2 endpoint URL |
| `TYPESENSE_HOST` | ✅ | Typesense host URL |
| `TYPESENSE_API_KEY` | ✅ | Typesense API key |
| `QDRANT_URL` | | Qdrant vector DB URL |
| `QDRANT_API_KEY` | | Qdrant API key |
| `FIREBASE_SERVICE_ACCOUNT_JSON_BASE64` | ✅ (Android push) | Base64-encoded Firebase service account JSON |
| `FIREBASE_PROJECT_ID` | ✅ (Android push) | Firebase project ID |
| `APNS_KEY_ID` | ✅ (iOS push) | APNs auth key ID (from Apple Developer Portal) |
| `APNS_TEAM_ID` | ✅ (iOS push) | Apple Team ID |
| `APNS_BUNDLE_ID` | ✅ (iOS push) | iOS app bundle ID |
| `APNS_VOIP_KEY_PATH` | ✅ (iOS push) | Path to converted `.p8` VoIP key file in SEC1 format (use `config/apns_voip_key_sec1.p8`) |
| `LIVEKIT_API_KEY` | ✅ | LiveKit API key |
| `LIVEKIT_API_SECRET` | ✅ | LiveKit API secret |
| `LIVEKIT_API_URL` | ✅ | LiveKit server URL (`wss://...`) |
| `MTN_SIM_NUMBER` | | Primary SIM phone number for PSTN fallback |
| `MTN_SIM2_NUMBER` … `MTN_SIM8_NUMBER` | | Additional SIM numbers (up to 8) |
| `CLIP_INSTALL_ENABLED` | | Enable CLIP ML model (default: `false`) |
| `WALLET_PROVIDER` | | `monnify` or `paystack` (default: `monnify`) |

See `.env.example` for a full template.

---

## API Reference

All endpoints are prefixed with `/v1`.

### Authentication

| Method | Endpoint | Description |
|---|---|---|
| `POST` | `/auth/initiate-auth` | Request OTP for phone number |
| `POST` | `/auth/verify-phone` | Verify OTP and receive JWT |
| `POST` | `/auth/logout` | Invalidate session |

### Users

| Method | Endpoint | Description |
|---|---|---|
| `GET` | `/user/me` | Get current user profile |
| `PUT` | `/user/update` | Update user profile |
| `POST` | `/user/device-token` | Register Android FCM token |
| `POST` | `/user/voip-token` | Register iOS VoIP token (PushKit) |

### Calls

| Method | Endpoint | Description |
|---|---|---|
| `GET` | `/v1/ws?token=<jwt>` | WebSocket connection (calls + chat) |
| `GET` | `/call/{channel_id}` | Get call details by channel ID |
| `GET` | `/call-settings` | Get call availability settings |
| `PUT` | `/call-settings` | Update call availability settings |

### Stores & Products

| Method | Endpoint | Description |
|---|---|---|
| `GET` | `/stores` | List stores |
| `POST` | `/stores` | Create store |
| `GET` | `/stores/{id}` | Get store by ID |
| `GET` | `/stores/{id}/details` | Get comprehensive store details (includes `logo_image_url`) |
| `GET` | `/products` | List products |
| `POST` | `/products` | Create product (immediately available) |
| `GET` | `/services` | List services |
| `POST` | `/services` | Create service (immediately available) |
| `GET` | `/product-search` | Search products (Typesense) |

### Cart & Checkout

| Method | Endpoint | Description |
|---|---|---|
| `GET` | `/cart` | Get user's cart |
| `POST` | `/cart/add/{store_id}` | Add product to cart |
| `POST` | `/cart/add-service/{store_id}` | Add service to cart |
| `PUT` | `/cart/items/{item_id}` | Update cart item quantity |
| `DELETE` | `/cart/items/{item_id}` | Remove item from cart |
| `DELETE` | `/cart/clear` | Clear cart |
| `POST` | `/cart/checkout/{store_id}` | Checkout cart (creates payment request) |
| `GET` | `/cart/vendor/{store_id}/{customer_id}` | Vendor views customer's cart |
| `GET` | `/cart/quotes/{item_id}` | Get service quote |
| `POST` | `/wallets/cart/pay` | Combined checkout + payment |

### Service Quotes

| Method | Endpoint | Description |
|---|---|---|
| `POST` | `/quotes` | Vendor submits a locked price quote for a service in customer's cart |
| `GET` | `/quotes` | Buyer fetches all their active quotes (for cart rebuild after app restart) |

**POST /v1/quotes** - Submit Service Quote (Vendor)
```json
// Request
{
  "cart_item_id": 89,
  "service_id": 89,
  "final_price": 12000.00,
  "customer_id": "a0981229-32aa-4abf-abb0-baf30cdd6c0a"
}

// Response
{
  "success": true,
  "message": "Quote submitted successfully",
  "data": {
    "id": 42,
    "cart_item_id": 89,
    "service_id": 89,
    "final_price": 12000.00,
    "customer_id": "a0981229-32aa-4abf-abb0-baf30cdd6c0a",
    "store_id": "75c02175-3879-4db1-99bf-dbedb05fa8a7",
    "created_at": "2026-06-03T10:30:00Z",
    "updated_at": "2026-06-03T10:30:00Z"
  }
}
```

**Side Effects:**
- Auto-creates conversation between vendor and customer if it doesn't exist
- Inserts system message: `"Price updated to ₦12,000.00 for Emergency Pipe Repair"`
- Sends WebSocket `ServiceQuoteReceived` notification to buyer (all devices)
- UPSERT logic: Updates existing quote if one already exists for this cart item

**GET /v1/quotes** - Fetch Active Quotes (Buyer)
```json
// Response
{
  "success": true,
  "message": "Active quotes retrieved successfully",
  "data": [
    {
      "id": 42,
      "cart_item_id": 89,
      "service_id": 89,
      "final_price": 12000.00,
      "customer_id": "a0981229-32aa-4abf-abb0-baf30cdd6c0a",
      "store_id": "75c02175-3879-4db1-99bf-dbedb05fa8a7",
      "created_at": "2026-06-03T10:30:00Z",
      "updated_at": "2026-06-03T10:30:00Z"
    }
  ]
}
```

**Quote Auto-Deletion:**
- Deleted when cart item is removed via WebSocket `CartAction` with action `REMOVE`
- Deleted after successful payment for that service
- Quotes expire after 24 hours (tracked in `expires_at` field)

### Wallet & Payments

| Method | Endpoint | Description |
|---|---|---|
| `GET` | `/wallet` | Get wallet balance |
| `POST` | `/wallet/transfer` | Transfer to another user |
| `POST` | `/wallet/withdraw` | Withdraw to bank account |
| `POST` | `/wallets/products/pay` | Pay for products/services with wallet (polymorphic) |
| `POST` | `/payment/webhook` | Monnify/Paystack webhook receiver |

### Device Tokens

| Method | Endpoint | Description |
|---|---|---|
| `POST` | `/user/device-token` | Register Android FCM token (legacy) |
| `POST` | `/user/voip-token` | Register iOS VoIP token (PushKit) |
| `PUT` | `/user/push-tokens` | Register APNs/FCM tokens (iOS silent pushes + Android) |

---

## WebSocket Protocol

Connect to `ws://<host>/v1/ws?token=<jwt>`

### Incoming messages (client → server)

**Start a call:**
```json
{
  "type": "StartCall",
  "callee_id": "<user-uuid>",
  "call_type": "audio"
}
```

**Update call status:**
```json
{
  "type": "UpdateCallStatus",
  "channel_id": "<channel-uuid>",
  "status": "accepted"
}
```
Valid statuses: `accepted`, `declined`, `ended`

### Outgoing messages (server → client)

**Incoming call (sent to callee):**
```json
{
  "type": "IncomingCall",
  "channel_id": "<uuid>",
  "caller_id": "<uuid>",
  "caller_name": "John",
  "caller_full_name": "John Doe",
  "caller_profile_image_url": "https://...",
  "call_type": "audio",
  "token": "<livekit-jwt>",
  "status": "ringing"
}
```

**Call accepted:**
```json
{
  "type": "CallAccepted",
  "channel_id": "<uuid>",
  "token": "<livekit-jwt>",
  "server_url": "wss://...",
  "participants": ["<uuid>"],
  "participant_profiles": [...]
}
```

**Service quote set (vendor → customer):**
```json
{
  "type": "ServiceQuoteSet",
  "item_id": 123,
  "service_id": 456,
  "final_price": 15000.00,
  "customer_id": "<uuid>",
  "vendor_id": "<uuid>",
  "store_id": "<uuid>",
  "vendor_message": "Includes parts and labor"
}
```

**Service quote received (customer notification):**
```json
{
  "type": "ServiceQuoteReceived",
  "cart_item_id": 123,
  "service_id": 456,
  "final_price": 15000.00,
  "store_id": "75c02175-3879-4db1-99bf-dbedb05fa8a7",
  "store_name": "John's Plumbing Services",
  "service_name": "Emergency Pipe Repair"
}
```

**IMPORTANT:** This notification is sent to ALL connected buyer devices when a vendor submits a quote. The buyer's app should use this to update the cart UI in real-time.

**Cart action broadcast (vendor notification):**
```json
{
  "type": "CartActionBroadcast",
  "customer_id": "<uuid>",
  "action": "ADD",
  "store_id": "<uuid>",
  "item_id": 123,
  "quantity": 2,
  "timestamp": "2026-06-03T10:30:00Z"
}
```

**Cart sync request (vendor → backend → buyer):**
```json
{
  "type": "request_cart_sync",
  "customer_id": "<uuid>",
  "store_id": "<uuid>"
}
```

**Cart sync response (buyer → vendor):**
```json
{
  "type": "CartSyncResponse",
  "customer_id": "<uuid>",
  "store_id": "<uuid>",
  "cart_data": { /* SQLite cart snapshot */ }
}
```

**Call ended:**
```json
{
  "type": "CallEnded",
  "channel_id": "<uuid>",
  "ended_by": "<user-uuid>"
}
```

---

## Push Notifications

### iOS — APNs VoIP (PushKit) and Silent Pushes

The backend sends two types of iOS pushes:

**1. VoIP Pushes (for calls):**
- Uses VoIP token registered via `POST /v1/user/voip-token`
- **Topic:** `<bundle_id>.voip`
- **Push type:** `voip`
- **Priority:** `10`
- **Payload:** No `aps.alert` or `aps.sound` — only `content-available: 1` plus call data
- Wakes locked/silent iPhone and triggers CallKit UI

**2. Silent Background Pushes (for cart sync):**
- Uses APNs token registered via `PUT /v1/user/push-tokens`
- **Topic:** `<bundle_id>`
- **Push type:** `background`
- **Priority:** `5`
- **Payload:** `content-available: 1` with data payload `{ "action": "SYNC_CART_REQUEST", "store_id": "..." }`
- Wakes app in background to sync cart state

The mobile app must implement:
- `PKPushRegistry` with `.voIP` type for call pushes
- `@react-native-community/push-notification-ios` for APNs token registration
- Background fetch handler for silent cart sync pushes

### Android — Firebase FCM

High-priority FCM messages are sent via the HTTP v1 API with OAuth2 service account authentication.

**For Calls:**
- **Priority:** `high`
- **Channel:** `call_notifications`
- **Data payload includes:** `type`, `channel_id`, `caller_id`, `token`, `fullScreenIntent: true`

**For Cart Sync:**
- **Priority:** `high`
- **Data payload includes:** `action: "SYNC_CART_REQUEST"`, `store_id`
- Uses `content_available: true` to wake app in background

### Device Token Registration

After login, the mobile app must register tokens:

**iOS (Calls + Silent Pushes):**
```
POST /v1/user/voip-token
Authorization: Bearer <jwt>
{ "voip_token": "<pushkit-token>" }

PUT /v1/user/push-tokens
Authorization: Bearer <jwt>
{ 
  "apns_token": "<apns-token>",
  "fcm_token": null,
  "platform": "ios"
}
```

**Android:**
```
PUT /v1/user/push-tokens
Authorization: Bearer <jwt>
{ 
  "apns_token": null,
  "fcm_token": "<fcm-token>",
  "platform": "android"
}
```

---

## Database

The project uses SQLx with compile-time verified queries and automatic migrations.

Migrations run on startup:
```rust
sqlx::migrate!("./migrations").run(&pool).await
```

To run migrations manually:
```bash
sqlx migrate run --database-url $DATABASE_URL
```

To add a new migration:
```bash
sqlx migrate add <migration_name>
```

Key tables: `users`, `user_devices`, `calls`, `call_sessions`, `call_participants`, `stores`, `products`, `services`, `service_packages`, `carts`, `cart_items`, `service_quotes`, `conversations`, `messages`, `wallets`, `transactions`, `orders`

**`service_quotes` Table Structure:**
```sql
CREATE TABLE service_quotes (
    id SERIAL PRIMARY KEY,
    cart_item_id INTEGER NOT NULL,  -- Client-side cart item ID (not unique across customers)
    service_id INTEGER NOT NULL REFERENCES services(id),
    customer_id UUID NOT NULL REFERENCES users(id),
    vendor_id UUID NOT NULL REFERENCES users(id),
    store_id UUID NOT NULL REFERENCES stores(id),
    quoted_price DECIMAL(10, 2) NOT NULL,
    final_price DECIMAL(10, 2) NOT NULL,  -- Alias for quoted_price (API consistency)
    vendor_message TEXT,
    status VARCHAR(50) DEFAULT 'pending',  -- 'pending', 'accepted', 'rejected', 'expired'
    expires_at TIMESTAMP,  -- 24 hours from creation
    created_at TIMESTAMP DEFAULT NOW(),
    updated_at TIMESTAMP DEFAULT NOW(),
    UNIQUE (cart_item_id, customer_id, store_id)  -- Composite unique constraint
);
```

**Important:** `cart_item_id` is NOT a foreign key because cart state lives on the client (SQLite). The backend only stores locked price quotes.

### Important Notes

- **Approval Status**: The `approval_status` field exists in `products` and `services` tables but is **no longer enforced**. Products and services are immediately available after creation without requiring admin approval.
- **Service Quotes**: Service pricing can be negotiated in real-time via WebSocket. Quotes are stored in `service_quotes` table and validated server-side during checkout.

---

## Recent Changes

### June 2026 - Service Quotes Bug Fixes & Production Deployment

**Critical Bug Fixes** (June 3, 2026)
- **Fixed: Missing `service_quotes` table** 
  - Created migrations `20260528000000_add_service_quotes.sql` and `20260602000000_update_service_quotes_for_client_cart.sql`
  - Table now properly created with composite unique constraint on `(cart_item_id, customer_id, store_id)`
  - Removed foreign key constraint on `cart_item_id` since cart is client-side
  - Added `final_price` column (alias for `quoted_price` for API consistency)
  - **Migration runs automatically on container startup** - no manual intervention needed

- **Fixed: Quote routes returning 404**
  - Route nesting bug: `/v1/quotes` scope was nested inside `/v1` parent scope
  - This caused routes to be registered at `/v1/v1/quotes` instead of `/v1/quotes`
  - **Solution:** Changed `web::scope("/v1/quotes")` to `web::scope("/quotes")` in `quote_route.rs`
  - Committed in `31a50ab` - "fix: Remove nested /v1 prefix from quote routes"

- **Deployed to production via Coolify**
  - Latest commit: `2ce7d70` - "chore: force rebuild for migration"
  - Auto-deploy triggered on push to main branch
  - Migrations run automatically on container startup (see `main.rs` lines 73-76)
  - Service quotes endpoints now working correctly in production

**Frontend Error Context:**
If your React Native frontend gets this error:
```
[ChatCart] POST /quotes failed: 500 Request failed with status code 500
Requested application data is not configured correctly. View/enable debug logs for more details.
```

This was caused by the missing `service_quotes` table. Fixed in production as of June 3, 2026.

### June 2026 - WebSocket Protocol Alignment & iOS VoIP Fixes

**Protocol Alignment Improvements** (June 15, 2026)
- Enhanced WebSocket logging clarity for Custom events
  - CustomEvent messages now correctly logged as "call event" instead of "chat message"
  - Added explicit logging for chat context Custom messages with conversation_id
- Added defensive PascalCase support for `UpdateCallStatus` messages
  - Handles both `{"type": "UpdateCallStatus"}` and `{"type": "update_call_status"}`
  - Improves compatibility with legacy frontend code
- Verified frontend/backend enum alignment: ✅ All working correctly
  - `intent_type`, `urgency_level`, `location_type`, `frequency_type` match exactly
  - Questionnaire updates forwarded properly to call participants
  - CallAccepted broadcasts to all team members as expected

**iOS VoIP Push Notification Fix** (June 12, 2026)
- Fixed APNs key format issue preventing iOS VoIP pushes
  - Apple provides P8 keys in PKCS#8 format (`BEGIN PRIVATE KEY`)
  - Rust APNs library requires SEC1 format (`BEGIN EC PRIVATE KEY`)
  - Added conversion step using OpenSSL in setup instructions
- Updated environment variable: `APNS_VOIP_KEY_PATH=config/apns_voip_key_sec1.p8`
- VoIP tokens are registered correctly via `POST /v1/user/voip-token`
- VoIP pushes now trigger CallKit UI on locked/silent iPhones

**Documentation Updates**
- Added `FRONTEND_BACKEND_ALIGNMENT_STATUS.md` - Complete protocol analysis
- Added `PROTOCOL_ALIGNMENT_FIXES.md` - Detailed fix documentation
- Updated README with APNs key conversion instructions

See `FRONTEND_BACKEND_ALIGNMENT_STATUS.md` and `PROTOCOL_ALIGNMENT_FIXES.md` for technical details.

### June 2026 - Client-Side Cart & Quote System

**Service Quote REST Endpoints**
- New endpoint: `POST /v1/quotes` - Vendor submits locked price quotes
- New endpoint: `GET /v1/quotes` - Buyer fetches active quotes for cart rebuild
- WebSocket `ServiceQuoteReceived` notification with full service details
- Automatic quote cleanup on cart item removal and successful payment
- Chat message "Price updated to ₦X,XXX.XX" automatically inserted

**Polymorphic Payment Endpoint**
- Updated: `POST /v1/wallets/products/pay` now handles both products AND services
- Added `item_id` and `item_type` fields (backward compatible with `product_id`)
- Fixed-price services: Immediate checkout with catalog price
- Hourly/range services: Requires locked quote from `service_quotes` table
- Nested `group` structure for complimentary items and extras
- Automatic quote deletion after successful service payment

**Client-Side Cart Architecture**
- Cart state now lives entirely on client (local SQLite database)
- Backend only handles: price validation, quote locking, and silent push proxying
- Multi-device cart sync via WebSocket and silent background pushes
- Cart action broadcasting to all vendor devices (ADD, REMOVE, UPDATE_QTY)

**Push Token Management**
- New endpoint: `PUT /v1/user/push-tokens` for APNs/FCM token registration
- iOS now uses TWO tokens: `voip_token` (calls) + `apns_token` (silent pushes)
- Android uses ONE token: `fcm_token` (calls + notifications + silent pushes)
- Added `apns_token` and `fcm_token` columns to `user_devices` table

**Silent Push Cart Sync**
- Vendor sends `RequestCartSync` via WebSocket → backend sends silent push to buyer
- iOS: APNs priority 5 background push with `content-available: 1`
- Android: FCM high-priority with `content_available: true`
- Buyer app wakes in background → emits `ActiveCartResponse` → routed to vendor

See `CART_PAY_ENDPOINT_DOCUMENTATION.md` for detailed polymorphic payment docs.

### May 2026 - Commerce Enhancements

**Service Quote System**
- Added real-time service quote pricing via WebSocket
- Vendors can set custom prices for services in customer carts
- Both parties receive instant notifications when quotes are updated
- Server-side validation ensures checkout uses database-validated prices
- **Database Table:** `service_quotes` stores locked quotes with 24-hour expiration
- **UPSERT Logic:** Submitting a new quote updates existing quote for same cart item
- **Auto-Deletion:** Quotes deleted on cart item removal or successful payment
- **Multi-Device Broadcasting:** Quote notifications sent to all buyer's connected devices

**Vendor Cart View**
- New endpoint: `GET /v1/cart/vendor/{store_id}/{customer_id}`
- Vendors can view customer carts to provide accurate service quotes
- Authorization enforced (vendor must own the store)

**Combined Cart Payment**
- New endpoint: `POST /v1/wallets/cart/pay`
- Single-step checkout and payment for better UX
- Validates transaction PIN before processing
- Works for both products and services

**Approval Removal**
- Removed admin approval requirement for products and services
- Items are immediately available after creation
- Faster vendor onboarding and time-to-market
- Consider implementing post-publication moderation for production

**Store Details Enhancement**
- Added `logo_image_url` field to store details response
- Full Cloudflare CDN URLs returned for store logos
- Improves frontend caching and performance

See `FIXES_SUMMARY.md`, `APPROVAL_REMOVAL_SUMMARY.md`, `VENDOR_CART_VIEW_DOCUMENTATION.md`, and `CART_PAY_ENDPOINT_DOCUMENTATION.md` for detailed documentation.

---

## Troubleshooting

### Common Errors

**1. `POST /v1/quotes` returns 500: "Requested application data is not configured correctly"**

**Cause:** Missing `service_quotes` table in database.

**Solution:**
```bash
# Check if migration has run
psql -h localhost -p 5434 -U kudicall -d kudicall -c "\d service_quotes"

# If table doesn't exist, run migrations
cd kudicall-backend
sqlx migrate run --database-url $DATABASE_URL

# Or restart the application (migrations run automatically on startup)
```

**Fixed in production:** June 3, 2026 (commit `2ce7d70`)

---

**2. `POST /v1/quotes` returns 404: "Not Found"**

**Cause:** Route nesting bug - quotes endpoints registered at `/v1/v1/quotes` instead of `/v1/quotes`.

**Solution:** Update `src/routes/quote_route.rs`:
```rust
// WRONG (causes /v1/v1/quotes)
web::scope("/v1/quotes")

// CORRECT (results in /v1/quotes)
web::scope("/quotes")
```

**Fixed in production:** June 3, 2026 (commit `31a50ab`)

---

**3. iOS VoIP pushes not working**

**Cause:** APNs key format mismatch - Apple provides PKCS#8, Rust library requires SEC1.

**Solution:** Convert the key:
```bash
openssl ec -in config/apns_voip_key.p8 -out config/apns_voip_key_sec1.p8
```

Update `.env`:
```
APNS_VOIP_KEY_PATH=config/apns_voip_key_sec1.p8
```

**Restart the application** - environment variables only load on startup.

---

**4. Quote not broadcasting to buyer via WebSocket**

**Verification checklist:**
- [ ] Buyer is connected to WebSocket (`/v1/ws?token=<jwt>`)
- [ ] `user_conn_map` contains buyer's session (check logs)
- [ ] `ServiceQuoteReceived` message format matches frontend expectations
- [ ] Multi-device support: All buyer sessions receive the broadcast

**Debug logging:**
```rust
log::info!("Broadcasting ServiceQuoteReceived to customer {}: {:?}", customer_id, ws_message);
```

---

**5. Quote deleted unexpectedly**

**Auto-deletion triggers:**
- Cart item removed via WebSocket `CartAction` with action type `REMOVE`
- Successful payment for that service via `/v1/wallets/products/pay`
- Quote expiration (24 hours from creation, tracked in `expires_at` field)

**Check deletion logs:**
```sql
-- Quotes are soft-deleted by status change or hard-deleted
SELECT * FROM service_quotes WHERE customer_id = '<uuid>' ORDER BY updated_at DESC;
```

---

## Deployment

The project is deployed via [Coolify](https://coolify.io) with automatic deploys on push to `main`.

### Docker Compose (local / staging)

```bash
docker-compose up -d        # Start infrastructure
cargo run                   # Start backend
```

### Production checklist

- [ ] Set all required environment variables
- [ ] **iOS VoIP Push Setup:**
  - [ ] Place `apns_voip_key.p8` at `config/apns_voip_key.p8`
  - [ ] Convert P8 key to SEC1 format: `openssl ec -in config/apns_voip_key.p8 -out config/apns_voip_key_sec1.p8`
  - [ ] Set `APNS_VOIP_KEY_PATH=config/apns_voip_key_sec1.p8` in production environment
  - [ ] Verify `APNS_KEY_ID` matches your key ID from Apple Developer Portal
  - [ ] Set `APNS_TEAM_ID` to your Apple Team ID
  - [ ] Set `APNS_BUNDLE_ID` to your iOS app bundle identifier
  - [ ] Set `APNS_ENVIRONMENT=sandbox` for TestFlight or `production` for App Store
  - [ ] **Restart application** after updating `APNS_VOIP_KEY_PATH` (environment variables only load on startup)
- [ ] Set `CLIP_INSTALL_ENABLED=false` unless CLIP embeddings are needed
- [ ] Set `RUST_LOG=info` for production logging
- [ ] Ensure `WALLET_PROVIDER` is set to `monnify` or `paystack`
- [ ] Verify Firebase service account JSON is base64-encoded in `FIREBASE_SERVICE_ACCOUNT_JSON_BASE64`
- [ ] Set `LIVEKIT_URL` or `LIVEKIT_SERVER_URL` to your LiveKit server WebSocket URL

---

## License

Private — All rights reserved. © Kudicall

# Force rebuild for bulk dispatch testing - Sat Jul 11 13:41:08 WAT 2026
