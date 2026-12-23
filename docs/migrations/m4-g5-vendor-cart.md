# M4 G5 vendor cart migration

This contract was inventoried against KudiCall/kudical_mvp dev
`22b1d44eecdbd50df1ac19ae74dc19151a4a77a4`. The client uses SQLite in
`services/database/cartDatabase.ts` and `hooks/useCart.ts`; the call cart and
review screens read that local selection. The older `hooks/cart` HTTP hooks use
legacy routes. No `cart_action`, `request_cart_sync` or `active_cart_response`
sender was found in the inventoried TypeScript files. Other client revisions
need their own inventory.

## Canonical product selection

Persist each product change through the authenticated `/v1/cart/items` routes.
Keep canonical product UUIDs. Local prices, store identifiers and device snapshots
cannot authorize vendor access or set server prices. Refetch `/v1/cart` after a
mutation. `DELETE /v1/cart` clears the authenticated buyer's product selections;
it leaves service quotes unchanged.

## Vendor visibility and synchronization

Use `GET /v1/stores/{store_id}/customers/{customer_id}/cart`. The response has
`store_id`, `customer_user_id`, `products` and `quotes`. Products contain only
that store's active catalog selections, current exact NGN price strings and
canonical quantities. It does not return the buyer's global cart identifier or
another store's selections. Responses carry `Cache-Control: no-store`.

The actor must have seller permission and a current owner/manager team membership
on an active store. Staff, self-targets and unrelated customers are rejected.
A verified relationship is one of:

- A store-scoped direct conversation with exactly two current participants: the
  customer and a current member of that store's team.
- A direct conversation with those participants and a visible, customer-authored
  G4 `cart_product` card for that store. A vendor-authored card does not grant
  visibility. Removed cart cards still permit an empty sync; deleting the message
  or removing a participant revokes this relationship.
- An accepted, live store call whose callee is still a store team member.
- A connected routed-call session whose accepted winning attempt belongs to the
  store, whose accepting user is still a team member, and whose call remains live.

An ordinary direct chat, product selection, or vendor-authored quote alone does
not establish this relationship. Bulk dispatch control rows do not persist the
accepting store user and cannot authorize access by themselves; accepted
store-fanout legs can. Authorization and projection use the same database snapshot.
An empty product selection stays readable while its relationship remains valid.

`VendorCartUpdated` contains only `store_id` and `customer_user_id`. It invalidates
the matching view; refetch the route above. Add, quantity change, removal, clear,
successful checkout, quote submission/replacement and quote dismissal publish
these events after persistence. The current authorized owner/manager audience is
resolved on each publication. The buyer keeps the existing `CartUpdated` event
for product edits. Delivery is best effort: refresh on reconnect and before making
a decision. Events are not ordered snapshots and carry no authoritative prices.
A membership change can occur after audience resolution; payloads contain no
cart detail and every subsequent read rechecks access.

This GET replaces device wake-up sync and client-authored cart response relay.
It sends no push to an arbitrary customer and does not accept a snapshot upload.

## Services and quotes

The canonical product cart has no service selection identity or service checkout.
Service quotes are independent negotiated offers keyed by service and customer.
The vendor projection returns only unexpired quotes on the requested store's
active services, with exact decimal price strings. It does not combine them with
product quantities or totals or imply customer acceptance.

Use the G3 submission and customer read routes for quoting. Use
`DELETE /v1/service-quotes/{quote_id}` to dismiss the authenticated customer's
quote. Unknown and another customer's quotes return the same rejection. Dismissal
expires the row while retaining its identity, price and creation time; repeated
dismissal is idempotent. A later vendor resubmission can renew the existing quote
under the G3 contract. Product removal and product-cart clearing do not dismiss
quotes. Quote dismissal does not charge money or cancel an order.

A quote is durable before its chat notice is posted. Vendors are invalidated at
that persistence boundary, including when the subsequent chat notice fails.
The client must refetch after a submission failure before retrying; the quote may
already be saved. Quote events and display prices do not authorize checkout.

## Delivery

G3 and G4 prerequisites are integrated into the local G5 branch. Deployment,
client migration and the M8 cutover remain separate work. Legacy source is
unchanged. G7 still requires proof that legacy WebSocket ingress is retired.
