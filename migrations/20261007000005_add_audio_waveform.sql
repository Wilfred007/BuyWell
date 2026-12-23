SET lock_timeout = '5s';

-- Bar heights for voice notes. Nullable with no default, so existing rows and
-- the deployed code are unaffected. SMALLINT holds 0..=255 (no unsigned byte
-- array type in Postgres); the domain type is the primary guard and this CHECK
-- is the backstop.
ALTER TABLE message_attachments
    ADD COLUMN waveform SMALLINT[],
    ADD CONSTRAINT message_attachments_waveform_check CHECK (
        waveform IS NULL OR (
            array_ndims(waveform) = 1
            AND cardinality(waveform) BETWEEN 1 AND 128
            AND 0 <= ALL (waveform)
            AND 255 >= ALL (waveform)
        )
    ) NOT VALID;
ALTER TABLE message_attachments VALIDATE CONSTRAINT message_attachments_waveform_check;
