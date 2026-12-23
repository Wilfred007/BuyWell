# Realtime (`GET /v1/ws`)

The exact JSON shape of every message is in the OpenAPI document
(`docs/openapi/user.json`): `WsOutgoingMessage` for server-to-client events and
`WsClientMessage` for client commands. This page covers what a schema can't:
how to connect, when the connection ends, who receives each event, and what is
and isn't guaranteed.

## Connecting

```
GET /v1/ws?token=<access-token>
Upgrade: websocket
```

- `token` is the same access token every REST route takes as a Bearer header. A
  browser or React Native `WebSocket` can't set headers on the handshake, so it
  goes in the query string. It is the only place a token appears in a URL.
- The server takes the user from the verified token. Any other query parameter,
  including a `user_id`, is ignored, so clients should send only `token`.
- A missing or invalid token fails **before** the upgrade, as a normal HTTP
  `401` with the standard `ApiError` body. There is no WebSocket close code for
  it.

### Token lifetime

- The token is checked once, at the handshake.
- A connection that is already open stays open after its token expires. The
  server doesn't re-check it.
- After a refresh, the new token is only needed for the next connection. There
  is no need to reconnect just because a token was refreshed.
- A revoked session doesn't close an open socket either. Treat REST `401`s as the
  signal that a session is gone, then close and stop reconnecting.

## Frames

Text frames only, JSON, one object per frame. Binary frames are ignored.

### Server to client

Every event is an object whose `type` names the event, for example
`{"type": "CartUpdated", "cart_id": "…"}`. `type` values are the exact
PascalCase names below. All ids are UUID strings. Money is a decimal string in
the currency's minor-unit precision (`"5000.00"`), never a number.

### Client to server

| Command | Shape | Reply |
| --- | --- | --- |
| Heartbeat | `{"type": "heartbeat"}` (`"Heartbeat"` also works) | `HeartbeatAck` |
| StartCall | `{"type": "StartCall", "id_type": "phone_number", "callee_id": "+2348012345678"}` (`start_call` and `startCall` also work) | `OfflineCallStarted` or `CommandError` |
| `message_delivered` | `{"type": "custom", "event_type": "message_delivered", "client_message_id": "mabc1234-x7p9q2rs", "payload": {"conversation_id": "…", "message_ids": ["…"]}}` | `CommandAck` or `CommandError` |
| `check_online_status` | `{"check_online_status": {"user_id": "…"}}`, or `{"type": "custom", "event_type": "check_online_status", "client_message_id": "…", "payload": {"user_id": "…"}}` | `UserOnlineStatus` or `CommandError` |

`StartCall` only supports calling an offline contact by phone number. To call a
registered user, use `POST /v1/calls`; call state changes (accept, decline, end)
are REST too. The caller is always the token's user, whatever the payload says.

`StartCall` has no idempotency key. The server refuses a duplicate or rate-limited
attempt, but every refusal comes back as the same `call.offline_rejected`, so a
client can't tell a duplicate from a failure. Don't retry it blindly.

### Delivery acknowledgements (`message_delivered`)

A recipient's device sends this after it has **stored** incoming messages
locally, whether they arrived as `MessageSent` events or through message
history. Receiving a message does not mark it read.

- The acknowledging account is the socket's verified user. The frame carries no
  user id and no timestamp; the server stamps the delivery time.
- `message_ids` holds 1 to 100 ids. Duplicates inside one frame are ignored.
  Anything else, including an empty list or 101 ids, is `request.validation`.
- Every id must belong to `conversation_id`, and none may have been sent by the
  acknowledging account. If any id fails, the **whole batch** is refused with
  `receipt.rejected` and nothing is recorded. The code is the same for a
  stranger, a wrong conversation, an unknown id and your own message, so ids
  cannot be probed.
- Only direct and store conversations record receipts. For a group the command
  is accepted and answered with `CommandAck`, but nothing is recorded.
- `client_message_id` is an opaque transport id of at most 128 characters. It is
  echoed in the reply and is not a message id.
- **Idempotent.** Acknowledging the same message again, from any device and under
  any `client_message_id`, is accepted, keeps the first delivery time and does not
  notify the sender a second time.

A successful acknowledgement is answered on the same socket:

```json
{ "type": "CommandAck", "data": { "event_type": "message_delivered", "client_message_id": "mabc1234-x7p9q2rs", "conversation_id": "…", "message_ids": ["…"] } }
```

`CommandAck` is the proof the receipts are stored; stop retrying exactly those
ids. A socket write alone proves nothing. If the socket drops before the ack
arrives, retry after reconnecting, or read `delivered_at` from
`GET /v1/messaging/conversations/{id}/messages`: a non-null value means it
committed.

### Presence (`check_online_status`)

Ask whether another user is online and when they were last seen. The viewer is
always the socket's verified user. The frame carries no viewer id.

```json
{ "check_online_status": { "user_id": "…" } }
{ "type": "UserOnlineStatus", "data": { "user_id": "…", "is_online": false, "last_seen_at": "2026-10-02T08:55:30.000Z", "visibility": "visible" } }
{ "type": "UserOnlineStatus", "data": { "user_id": "…", "is_online": null, "last_seen_at": null, "visibility": "hidden" } }
```

- A permitted lookup is always answered, including when the user is offline, so
  there is no need to wait for a later change. Ask again after every reconnect.
- You may look up a user you share a direct or store conversation with, or
  yourself. Any other id gets `presence.not_permitted`, with no hint whether
  that user exists. A store id is not a user: look up the person in the chat,
  not the store, and store opening hours are never reported as presence.
- `is_online` is `true` while at least one of the user's devices is connected. One
  device disconnecting does not take the user offline while another is live.
  Online takes priority over any `last_seen_at` the client still holds.
- `last_seen_at` is the server's last observed activity for the user (UTC,
  milliseconds), or `null` when there is none. It is stored to within about 30
  seconds of the real last activity, and exact once a user's last connection
  closes.
- After a lookup the server also pushes a `UserOnlineStatus` whenever that user
  comes online (their first device connects) or goes offline (their last device
  closes). A push also follows a privacy change: when that user turns "Last seen
  and online" off or on, or you and they block or unblock each other, you get a
  fresh snapshot straight away. Because the setting is mutual, turning it off
  yourself also pushes `hidden` for everyone you were watching. Each push is
  built for you at that moment, so if you have since lost access you get
  `hidden`, never the real state. Interest expires after a day
  without a new lookup and is dropped when your last connection closes, so look
  the user up again after every reconnect.
- `visibility` is `hidden` when the user has turned off "Last seen and online",
  when you have, or when either of you has blocked the other. Then `is_online`
  and `last_seen_at` are both `null`. This is not the same as offline: a client
  must not show a hidden user as offline, and should clear anything it cached
  for them. The reason is never given.

### CommandError

```json
{ "type": "CommandError", "code": "request.malformed", "message": "The WebSocket message could not be parsed." }
```

`code` is stable and safe to switch on. `message` is safe to show. A
`CommandError` never closes the socket. When the refused command carried a valid
`client_message_id` and was a `custom` command, the error echoes it as
`client_message_id` and the command name as `event_type`, so the reply can be
matched. Otherwise replies arrive in the order commands were sent.

| `code` | Meaning |
| --- | --- |
| `request.malformed` | The frame isn't valid JSON, or has an unknown `type`, or a field has the wrong shape. |
| `request.unsupported` | `StartCall` with an `id_type` other than `phone_number`, or a `custom` command with an unknown `event_type`. |
| `request.validation` | `StartCall` without a `callee_id`, a `check_online_status` with a missing or invalid `user_id`, or a `message_delivered` with a bad payload, an empty or oversized `message_ids`, or an over-long `client_message_id`. |
| `receipt.rejected` | A `message_delivered` batch was refused: not a participant, a message outside the conversation, or one you sent. Nothing was recorded. |
| `presence.not_permitted` | A `check_online_status` for a user you share no direct or store conversation with. |
| `call.offline_rejected` | The offline call couldn't be started (duplicate, rate limit, no line available, or provider failure). |
| `internal_error` | The call or presence service isn't available on this server, or a lookup failed. |

## Connection lifecycle

- The server pings every 30 seconds. If it has heard nothing (no pong, ping, or
  heartbeat) for more than 60 seconds at a check, it closes with code `1000`.
  A normal client answers pings by itself, so it never times out. The JSON
  heartbeat is for clients that can't see protocol pings, and for liveness
  probes: the server answers it with `HeartbeatAck`, so a client can wait for
  that reply instead of treating a quiet connection as dead.
- A valid `check_online_status` also counts as activity. A malformed or
  unsupported frame does not extend the deadline.
- Presence follows the same rule. A user is online while any of their
  connections has shown activity in the last 75 seconds, so a connection that
  vanishes without a close (app suspended, crash, lost network) goes offline on
  its own.
- On server shutdown or redeploy, every socket is closed with code `1001` (going
  away).
- Otherwise the server doesn't recycle connections.
- A user may have several connections (phone, tablet). Each event goes to all of
  them.
- Clients should reconnect with backoff after any close, then refetch whatever
  they render (see below).

## Delivery guarantees

- **At most once, best effort.** An event goes to the sockets connected at that
  moment. A user who is offline, or briefly disconnected, doesn't get it later.
- **No event id, no replay, no resume.** After a reconnect, refetch state over
  REST. Never rely on events alone for correctness.
- **Ordering is only loosely held.** Each user has one Redis pub/sub channel that
  every server publishes to and every server listens on. Don't assume two events
  from different requests, or different servers, arrive in the order they
  happened. Refetching after an event, instead of applying it as a delta, avoids
  the question.
- **Most events are invalidations.** They carry ids, not the changed content
  (`CartUpdated`, `MessageSent`, `MessageEdited`, and so on). Refetch the
  resource. Where a payload does carry data (`BalanceUpdated`,
  `LocationUpdateReceived`, `IncomingCall`), it is the data at publish time.
- **Deduplicate on your side** if an event could be applied twice. There is no
  server-side id to do it with; use the ids inside the payload.

## Events

"Sent to" is who the server addresses the event to. Names are the `type` value.

### Wallet

| Event | Sent to | When |
| --- | --- | --- |
| `BalanceUpdated` | the user whose balance changed (both sides of a transfer) | funding (including the Monnify webhook), withdrawal, transfer |
| `TransactionNotification` | same as above | same moment, with a display-safe description |

### Orders and quotes

| Event | Sent to | When |
| --- | --- | --- |
| `EscrowCreated` | the seller of each order | an order is placed and its escrow is funded |
| `EscrowReleased` | the seller on delivery confirmation, the buyer on cancellation | escrow is released or refunded |
| `OrderStatusUpdated` | the buyer and the store owner | an order is completed or cancelled |
| `QuoteReceived` | the customer the quote is addressed to | a vendor submits or updates a service quote |

`OrderStatusUpdated.new_status` is the order's stored status text. There is no
separate order-change invalidation event with an event id and a status timestamp;
`OrderStatusUpdated` is what exists today.

### Cart

| Event | Sent to | When |
| --- | --- | --- |
| `CartUpdated` | the cart's owner | a cart line is added, changed, removed, or the cart is cleared |
| `VendorCartUpdated` | the authorized vendor team of the affected store, not the customer | a customer's cart for that store changed, or a quote was dismissed |

### Chat

| Event | Sent to | When |
| --- | --- | --- |
| `MessageSent` | every participant of the conversation, including the sender's other devices | a message, attachment, reply, forward, or money request is added |
| `MessageEdited` | every participant | a message is edited |
| `MessageDeleted` | every participant | a message becomes a tombstone |
| `ReadStateAdvanced` | every participant | someone's read cursor moves |
| `MessagesDelivered` | the sender of the messages, on all their devices | a recipient device acknowledged them (`message_delivered`) and the receipt was stored |
| `MessagesRead` | the sender of the messages, on all their devices | the recipient's read cursor passed them (`PUT /v1/messaging/conversations/{id}/read`) |
| `TypingChanged` | every participant except the one typing | typing starts or stops |
| `ReactionAdded`, `ReactionRemoved` | every participant | a reaction is added or removed |
| `InstantProductOffered`, `InstantServiceOffered` | every participant except the sender | a team member sends a one-off offer into the chat |
| `ChatRequestReceived` | every member of each candidate store's team | a customer's chat request is broadcast to that store |
| `ChatRequestAccepted` | the customer who made the request | a vendor accepts it; the conversation now exists |

### Receipts: `MessagesDelivered` and `MessagesRead`

These two events use a `data` envelope, unlike most events:

```json
{ "type": "MessagesDelivered", "data": { "conversation_id": "…", "message_ids": ["…"], "timestamp": "2026-10-02T09:00:02.000Z" } }
{ "type": "MessagesRead", "data": { "conversation_id": "…", "message_ids": ["…"], "read_by": "…", "timestamp": "2026-10-02T09:00:10.000Z" } }
```

- `message_ids` is never empty. `timestamp` is the stored delivery or read time
  of every listed message (UTC, milliseconds), not the time the event was sent.
- They are sent only after the receipts are stored, so a REST read right after
  the event already shows the same timestamps.
- A message is delivered at most once: a repeated acknowledgement sends no second
  `MessagesDelivered`. A `MessagesRead` is split into frames of at most 100 ids.
- Read implies delivered. If the recipient reads before the delivery
  acknowledgement arrives, the delivery time is set to the read time, and a late
  acknowledgement changes nothing. A client must never downgrade read to
  delivered.
- Only direct and store chats. Groups send neither event.
- Like every event these are best effort. After a reconnect, or if a frame may
  have been missed, read `delivered_at` and `read_at` on the messages, and
  `last_message.status` on the conversation, over REST.

### Location sharing

| Event | Sent to | When |
| --- | --- | --- |
| `LocationSharingStarted` | the recipient | a sharing session starts |
| `LocationUpdateReceived` | the recipient | the sharer posts a new coordinate |
| `LocationSharingEnded` | the recipient | the session ends |

### Calls

| Event | Sent to | When |
| --- | --- | --- |
| `IncomingCall` | the callee | a direct call rings. Also sent to each ringing callee of a bulk dispatch |
| `CallAccepted` | the caller | a callee accepts |
| `CallDeclined` | the caller | every recipient on the channel declined |
| `CallEnded` | the other participants, or the caller | a call ends. Also sent to callees who lost a race to another callee |
| `OfflineCallStarted` | the connection that sent `StartCall` | the PSTN dial-out began; carries the room token |
| `OfflineCallAnswered` | the caller | the phone contact answered |
| `CalculatorShared` | both participants of the accepted call, the sender included | a participant shares a calculation. Display it, don't store it |
| `QuestionnaireUpdated` | the recipients still eligible to answer the call | the caller replaced the pre-call questionnaire. Refetch it |

### Routed calls (keyword or category dispatch)

| Event | Sent to | When |
| --- | --- | --- |
| `DispatchStarted` | the customer | a routing preview is activated and the first candidate rings |
| `CandidateUpdated` | the customer | a candidate's status changes (ringing, reviewing, and so on) |
| `IncomingRoutedCall` | the store owner and team of the candidate store, not the customer | a candidate store is rung, with the confirmed questionnaire |
| `DispatchAccepted` | the customer | a candidate accepted |
| `DispatchFailed` | the customer | no candidate accepted |

The dispatch events (`DispatchStarted`, `CandidateUpdated`, `DispatchAccepted`,
`DispatchFailed`) carry the routing session `revision` they represent.

### Command replies

| Event | Sent to | When |
| --- | --- | --- |
| `CommandError` | the connection that sent the command | a command was refused |
| `CommandAck` | the connection that sent a `custom` command | the command committed (today: `message_delivered`) |
| `HeartbeatAck` | the connection that sent a `heartbeat` | every heartbeat |
| `UserOnlineStatus` | the connection that sent `check_online_status`; later, every device of a viewer who looked the user up | a permitted lookup, even when the user is offline; then whenever that user comes online or goes offline |
| `OfflineCallStarted` | the connection that sent `StartCall` | see Calls above |

## Not on this socket

- Product and service catalog changes. There is no event for them.
- Notifications. Those come through push and `GET /v1/notifications`.
- Registered-user call control. Use the REST `/v1/calls` routes.
