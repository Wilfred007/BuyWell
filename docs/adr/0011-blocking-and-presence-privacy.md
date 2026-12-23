# 11. Blocking and the presence-sharing setting

- Status: Accepted
- Date: 2026-10-02

## Context

The app needs last seen and online status. Showing it to anyone who asks would
expose activity the user never agreed to share, so presence has to honour two
user controls: a way to block someone, and a switch for sharing activity at all.
Legacy has neither. Its `check_online_status` answers for any user id with no
authorization, which we are deliberately not copying.

## Decision

- `user_blocks(blocker_id, blocked_id, created_at)` stores directional blocks.
  A `CHECK` forbids blocking yourself, and the primary key makes a repeated
  block a no-op that keeps the first `created_at`. An index on `blocked_id`
  lets presence ask who has blocked a given user.
- `user_presence_settings(user_id, share_presence, updated_at)` stores one
  flag. No row means sharing is on. Reading never writes.
- The setting is mutual: turning it off hides the user's own activity from
  everyone and also stops them seeing anyone else's. The API names it
  `show_last_seen_and_online`.
- Blocking is deliberately minimal. For now only presence will read a block;
  sending messages, creating conversations and calls ignore it.
- The block list returns only blocks the caller created, and no endpoint reveals
  whether someone has blocked you.
- A block against an unknown user is a 404 and a self-block is a 422. Blocking
  and unblocking are idempotent.
- `ManageOwnPrivacy` is a new permission held by every role, so it can later be
  withheld from a role without touching other settings.
- Both tables cascade from `users`. They are not financial records.

## Consequences

- Presence (the next slice) can answer "is this viewer allowed to see that
  user" from two small reads: the setting of each side and a block in either
  direction.
- Because blocking does not yet stop messages or calls, a blocked user can still
  contact the blocker. Extending enforcement is a separate change with its own
  product decisions.
- A deleted user's blocks and setting disappear with them, in both columns.
