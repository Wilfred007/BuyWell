# 10. Message delivery and read receipts

- Status: Accepted
- Date: 2026-10-02

## Context

Chat clients show one tick for sent, two grey ticks for delivered and two blue
ticks for read. The server only stored a per-conversation read cursor and sent
`ReadStateAdvanced`, which names no messages. There was no delivery evidence at
all, so a message jumped from sent to read, and a sender who missed a socket
event had nothing to recover from over REST.

## Decision

- `message_receipts(message_id, recipient_id, delivered_at, read_at)` is the
  single source of truth. One row per message and receiving account, direct and
  store conversations only. A `CHECK` keeps `read_at >= delivered_at`. No row
  means "sent, unconfirmed"; existing messages are not backfilled and nothing is
  inferred from presence or push delivery.
- Delivery is confirmed by the recipient's device over the socket
  (`custom` / `message_delivered`). The acknowledging account is the verified
  socket user. The server validates the whole batch (1 to 100 ids, participant,
  not the sender, every id in the conversation) and refuses it entirely with one
  uniform code otherwise. Insertion is `ON CONFLICT DO NOTHING`, so the first
  timestamp wins across retries and devices.
- Reading writes receipts in the same transaction as the cursor move, for the
  incoming messages between the old and new cursor only. A missing delivery is
  established at the read time, which keeps the tick progression honest without
  an artificial delay. Re-reading writes nothing.
- Events (`MessagesDelivered`, `MessagesRead`, plus the `CommandAck` reply) are
  published after commit through the existing best-effort pub/sub. They are not
  an outbox: the receipts are durable and REST (`delivered_at`, `read_at`,
  `last_message.status`) is the recovery path, matching the realtime document's
  existing "refetch after reconnect" rule.

## Consequences

- Clients can recover every receipt after a missed event, a reconnect or a
  restart, and can stop retrying an acknowledgement exactly when `CommandAck`
  or a non-null `delivered_at` arrives.
- Group conversations record nothing; their acknowledgements are accepted as
  no-ops. Group aggregation needs a different model (per-recipient counts) and
  is deliberately left for later.
- A lost `MessagesDelivered` frame is never retried by the server. Clients that
  need exactness must read REST, as documented in `docs/REALTIME.md`.
- The `receipt` join adds one indexed lookup to message history and the chat
  list.
