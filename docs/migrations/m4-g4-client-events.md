# M4 G4 client event migration

This contract follows the React Native client at
[KudiCall/kudical_mvp, commit 22b1d44](https://github.com/KudiCall/kudical_mvp/tree/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4).
It describes the events found in that source revision. Other client versions
must be inventoried before their custom events are migrated.

| Existing input | Typed replacement | Retention |
| --- | --- | --- |
| `calculator_shared` | `POST /v1/calls/{id}/calculator` | Ephemeral, best-effort delivery |
| `shared_product` | `POST /v1/messaging/conversations/{id}/shared-products` | Retained catalog snapshot |
| `cart_product` | `POST /v1/messaging/conversations/{id}/cart-products` | Retained catalog/cart snapshot |
| Cart card quantity edit or removal | `POST /v1/messaging/messages/{id}/cart-sync` | Updated snapshot with retained prior revisions |
| Historical `questionnaire_update` | `PUT /v1/calls/{id}/questionnaire` | Canonical complete replacement |

The replacements accept a closed set of fields. They cannot relay arbitrary
custom events, supply sender identity, change a wallet, or impersonate a payment
notice. Monetary display values are decimal strings, including four-place
precision when needed.

## Calculator display

[Calculator.tsx](https://github.com/KudiCall/kudical_mvp/blob/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4/app/%28call%29/Calculator.tsx)
currently sends expression, result and a client-supplied display name through
[websocketManager.ts](https://github.com/KudiCall/kudical_mvp/blob/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4/services/websocketManager.ts).
The screen already receives a channel ID; include it in the new URL.

Send only `{ "expression": "12 + 3", "result": "15" }`. Expression is limited to
512 Unicode characters and result to 128; both must contain non-whitespace text.
The result is untrusted display text. The server does not evaluate it or use it
as a price or payment instruction.

`CalculatorShared` includes `channel_id`, `sender_user_id`, `expression`, and
`result`. Derive the display name from the user's known profile. Only display an incoming
share when its `channel_id` matches the active call. Sender echo
uses the same event, so suppress one's own receipt using `sender_user_id`.
Only actual accepted direct/store legs authorize sending and receiving.
Ringing calls and unresolved bulk/routed winners cannot share. A missed event
has no persisted replay; delivery can race a later hangup.

## Product cards

[productMessageSender.ts](https://github.com/KudiCall/kudical_mvp/blob/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4/helpers/utils/productMessageSender.ts)
currently serializes product names, prices, images and quantities into custom
chat payloads. Retain the original catalog product UUID and send only
`{ "product_id": "<catalog UUID>" }` to the corresponding typed endpoint.
Vendor proposals that have no canonical catalog ID must first create a catalog
listing; a name or arbitrary snapshot cannot identify an existing product.

Shared cards require the sender to belong to the product's store team. Cart
cards require the product to exist in the authenticated sender's own cart and
the other conversation participant to belong to that store. Both use direct
conversations; any existing conversation store link must match the product.
The server captures the catalog name, description, exact NGN unit price and
first canonical image. Cart quantity comes from the canonical cart; a shared
card has quantity one. These are display snapshots, with no order or offer
acceptance implied.

The chronological message response has content type `product_card` with a
`kind` of `shared_product` or `cart_product`, canonical `product_id` and
`store_id`, `product_name`, optional `description`, decimal-string `unit_price`,
`currency`, optional `image_url`, `quantity`, and `status` (`active`/`removed`).
Adapt [utils/chat.ts](https://github.com/KudiCall/kudical_mvp/blob/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4/utils/chat.ts)
and the local chat database to render this typed content directly.

Use the existing cart API to edit or remove the canonical cart item, then send
`{}` to the original message's `cart-sync` endpoint. Only the original sender
may synchronize a visible cart card. Sync derives quantity and price again;
absence from the cart marks it removed while preserving the last snapshot.
Every replacement retains the previous typed snapshot. General text edit and
forward endpoints refuse product cards. The existing soft-delete endpoint
hides content while retaining the audit record.

`MessageSent` and `MessageEdited` identify changed messages; recover the typed
content through the existing conversation history endpoint. Catalog edits do
not rewrite existing shared cards.

## Questionnaire replacement

[useSendCallRequest.ts](https://github.com/KudiCall/kudical_mvp/blob/22b1d44eecdbd50df1ac19ae74dc19151a4a77a4/hooks/useSendCallRequest.ts)
explicitly omits questionnaires for direct user calls. Preserve that rule.
The surveyed client has no literal `questionnaire_update` sender; the typed
endpoint also closes the historical relay's unsafe update behavior.

Store and bulk calls accept a complete validated questionnaire from the caller
while ringing or accepted. Authorization, dispatch kind, current state and
replacement are checked under the same channel row locks. Callees cannot edit;
direct/routed dispatch is unsupported; terminal channels return conflict.
`QuestionnaireUpdated` is a change notice: read the complete call state to
recover the replacement. Ringing delivery is limited to current eligible
recipients, and accepted delivery uses actual accepted store legs rather than
historical or future bulk candidates.
