SET lock_timeout = '5s';

-- Allow the new 'image' message kind. Old code never writes it, so this is
-- backwards compatible with the deployed release.
ALTER TABLE messages DROP CONSTRAINT messages_kind_check;
ALTER TABLE messages ADD CONSTRAINT messages_kind_check CHECK
 (message_kind IN ('text','audio','file','image','money_request','money_sent','shared_product','cart_product')) NOT VALID;
ALTER TABLE messages VALIDATE CONSTRAINT messages_kind_check;

-- Caption and pixel size for image messages. All nullable with no default, so
-- existing rows and the deployed code are unaffected.
ALTER TABLE message_attachments
    ADD COLUMN caption VARCHAR(1024),
    ADD COLUMN width INTEGER,
    ADD COLUMN height INTEGER,
    ADD CONSTRAINT message_attachments_dimensions_check CHECK (
        (width IS NULL) = (height IS NULL)
        AND (width IS NULL OR width BETWEEN 1 AND 16384)
        AND (height IS NULL OR height BETWEEN 1 AND 16384)
    ) NOT VALID;
ALTER TABLE message_attachments VALIDATE CONSTRAINT message_attachments_dimensions_check;
