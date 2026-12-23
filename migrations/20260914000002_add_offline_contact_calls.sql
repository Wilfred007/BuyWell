SET lock_timeout = '5s';
CREATE TABLE offline_contact_calls (
 id UUID PRIMARY KEY, caller_id UUID NOT NULL REFERENCES users(id), target_phone TEXT NOT NULL,
 room_name TEXT NOT NULL UNIQUE, status TEXT NOT NULL CHECK (status IN ('ringing','accepted','ended')),
 accepted_at TIMESTAMPTZ, ended_at TIMESTAMPTZ, end_reason TEXT, created_at TIMESTAMPTZ NOT NULL,
 CONSTRAINT offline_contact_call_end_shape CHECK ((status='ended' AND ended_at IS NOT NULL) OR (status<>'ended' AND ended_at IS NULL))
);
CREATE INDEX offline_contact_calls_caller_created_idx ON offline_contact_calls (caller_id, created_at DESC);
