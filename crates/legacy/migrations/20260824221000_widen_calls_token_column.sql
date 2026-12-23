-- calls.token was VARCHAR(255), sized for a short opaque token. The offline-
-- contact-calling path (added in PR #308) stores a full LiveKit client JWT
-- there instead — header + payload (with the whole VideoGrants object
-- embedded) + signature routinely exceeds 255 characters. Confirmed live
-- 2026-08-24: every offline call failed the calls INSERT with "value too
-- long for type character varying(255)", right after the LiveKit room was
-- successfully created. TEXT has no length cap and no other column here
-- needs one either.
ALTER TABLE calls
    ALTER COLUMN token TYPE TEXT;
