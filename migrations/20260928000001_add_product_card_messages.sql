SET lock_timeout = '5s';
ALTER TABLE messages DROP CONSTRAINT messages_kind_check;
ALTER TABLE messages ADD CONSTRAINT messages_kind_check CHECK
 (message_kind IN ('text','audio','file','money_request','money_sent','shared_product','cart_product')) NOT VALID;
ALTER TABLE messages VALIDATE CONSTRAINT messages_kind_check;

-- Catalog identities are retained values: deleting a listing cannot erase chat history.
CREATE TABLE product_card_messages (
 message_id UUID PRIMARY KEY REFERENCES messages(id) ON DELETE RESTRICT,
 product_id UUID NOT NULL,
 store_id UUID NOT NULL,
 kind TEXT NOT NULL CHECK (kind IN ('shared_product','cart_product')),
 product_name TEXT NOT NULL,
 description TEXT,
 unit_price NUMERIC(20,4) NOT NULL CHECK (unit_price >= 0),
 currency CHAR(3) NOT NULL CHECK (currency = 'NGN'),
 image_url TEXT,
 quantity INTEGER NOT NULL CHECK (quantity > 0),
 status TEXT NOT NULL CHECK (status IN ('active','removed')),
 CONSTRAINT shared_card_active CHECK (kind = 'cart_product' OR (status = 'active' AND quantity = 1))
);
CREATE TABLE product_card_revisions (
 id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 message_id UUID NOT NULL REFERENCES product_card_messages(message_id) ON DELETE RESTRICT,
 product_id UUID NOT NULL,
 store_id UUID NOT NULL,
 kind TEXT NOT NULL CHECK (kind IN ('shared_product','cart_product')),
 product_name TEXT NOT NULL,
 description TEXT,
 unit_price NUMERIC(20,4) NOT NULL CHECK (unit_price >= 0),
 currency CHAR(3) NOT NULL CHECK (currency = 'NGN'),
 image_url TEXT,
 quantity INTEGER NOT NULL CHECK (quantity > 0),
 status TEXT NOT NULL CHECK (status IN ('active','removed')),
 replaced_at TIMESTAMPTZ NOT NULL
);
CREATE FUNCTION guard_product_card_relation() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE target UUID; envelope_kind TEXT; card_kind TEXT;
BEGIN
 IF TG_TABLE_NAME = 'messages' THEN target := COALESCE(NEW.id, OLD.id);
 ELSE target := COALESCE(NEW.message_id, OLD.message_id); END IF;
 SELECT message_kind INTO envelope_kind FROM messages WHERE id = target;
 SELECT kind INTO card_kind FROM product_card_messages WHERE message_id = target;
 IF (envelope_kind IN ('shared_product','cart_product') AND card_kind IS DISTINCT FROM envelope_kind)
    OR (card_kind IS NOT NULL AND card_kind IS DISTINCT FROM envelope_kind) THEN
   RAISE EXCEPTION 'product card envelope relation mismatch' USING ERRCODE = '23514';
 END IF;
 RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER product_card_envelope_guard AFTER INSERT OR UPDATE OR DELETE ON messages
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_product_card_relation();
CREATE CONSTRAINT TRIGGER product_card_relation_guard AFTER INSERT OR UPDATE OR DELETE ON product_card_messages
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_product_card_relation();
CREATE FUNCTION retain_product_card_revision() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE changed_at TIMESTAMPTZ;
BEGIN
 IF OLD.kind <> 'cart_product' OR (NEW.message_id,NEW.product_id,NEW.store_id,NEW.kind)
   IS DISTINCT FROM (OLD.message_id,OLD.product_id,OLD.store_id,OLD.kind) THEN
   RAISE EXCEPTION 'product card identity and shared snapshots are immutable' USING ERRCODE = '23514';
 END IF;
 SELECT edited_at INTO changed_at FROM messages WHERE id = OLD.message_id;
 INSERT INTO product_card_revisions
 (message_id,product_id,store_id,kind,product_name,description,unit_price,currency,image_url,quantity,status,replaced_at)
 VALUES (OLD.message_id,OLD.product_id,OLD.store_id,OLD.kind,OLD.product_name,OLD.description,OLD.unit_price,OLD.currency,OLD.image_url,OLD.quantity,OLD.status,COALESCE(changed_at,now()));
 RETURN NEW;
END $$;
CREATE TRIGGER product_card_retain_revision BEFORE UPDATE ON product_card_messages
 FOR EACH ROW EXECUTE FUNCTION retain_product_card_revision();
CREATE FUNCTION prevent_product_card_history_removal() RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'product card history is retained' USING ERRCODE = '23514'; END $$;
CREATE TRIGGER product_card_no_delete BEFORE DELETE ON product_card_messages
 FOR EACH ROW EXECUTE FUNCTION prevent_product_card_history_removal();
CREATE TRIGGER product_card_revision_immutable BEFORE UPDATE OR DELETE ON product_card_revisions
 FOR EACH ROW EXECUTE FUNCTION prevent_product_card_history_removal();
