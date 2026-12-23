# 8. Canonical service-listing price and shared catalog taxonomy

- Status: Accepted
- Date: 2026-09-04

## Context

Legacy services use integer identifiers, three optional decimal price columns,
free-text pricing modes, and a foreign key to `user_categories`. Those
categories are documented as private to their creator, yet the legacy service
category endpoint returns every row publicly. Carrying that schema forward
would preserve both ambiguous checkout pricing and a privacy boundary error.

D13 needs one authoritative current price for future checkout repricing and a
minimal category list/filter contract. D14 and D15 will later add taxonomy
enrichment and personal category mappings respectively.

## Decision

- A service has one strictly-positive `Price`, persisted as
  `NUMERIC(20,4)`. Future quotes, packages, ranges, and discounts are separate
  pricing concepts and may not replace or bypass this authoritative listing
  price at checkout.
- Service and category identifiers are UUID newtypes, consistent with the new
  commerce stack.
- `catalog_categories` is the one shared platform-managed taxonomy for both
  products and services. D13 exposes reads only; D14 may extend this table and
  attach products/stores to it, but must not create a service-only competing
  taxonomy.
- Legacy `user_categories` are not copied into this public table. D15 owns
  reconciliation of private user categories and their explicit mappings.
- The migration seeds a small stable taxonomy, including `Other`, so service
  creation is usable before D14 enrichment without exposing private legacy
  rows.
- Service images are ordered references to confirmed media-context objects.
  Detaching an image never deletes the reusable media row or calls its provider.

## Consequences

- Future checkout code can re-fetch one current exact price and never trust a
  client DTO. D13 does not modify checkout or order flows.
- Legacy range/package pricing is intentionally not preserved in this slice;
  quote semantics belong to D09 and require an explicit pricing policy.
- The five-image limit is enforced in both the domain and database by bounded
  attachment positions.
- D14–D16 must treat `catalog_categories`, `Service`, and `Price` as their
  canonical inputs rather than building parallel models.
