-- Store clone hierarchy. A clone is a fresh store row pointing directly to a
-- root store owned by the same user. Orders and ledger transactions continue
-- to reference one exact store id and are not part of this relationship.
SET lock_timeout = '5s';

ALTER TABLE stores
    ADD COLUMN master_store_id UUID;

ALTER TABLE stores
    ADD CONSTRAINT stores_master_store_fk
        FOREIGN KEY (master_store_id)
        REFERENCES stores(id)
        ON DELETE RESTRICT
        NOT VALID,
    ADD CONSTRAINT stores_not_own_master
        CHECK (master_store_id IS NULL OR master_store_id <> id)
        NOT VALID;

ALTER TABLE stores VALIDATE CONSTRAINT stores_master_store_fk;
ALTER TABLE stores VALIDATE CONSTRAINT stores_not_own_master;

CREATE FUNCTION enforce_store_clone_root()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    parent_master_store_id UUID;
    parent_owner_user_id UUID;
BEGIN
    IF NEW.master_store_id IS NULL THEN
        RETURN NEW;
    END IF;

    SELECT master_store_id, owner_user_id
    INTO parent_master_store_id, parent_owner_user_id
    FROM stores
    WHERE id = NEW.master_store_id;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'master store does not exist' USING ERRCODE = '23503';
    END IF;

    IF parent_master_store_id IS NOT NULL THEN
        RAISE EXCEPTION 'a clone cannot be used as a master' USING ERRCODE = '23514';
    END IF;

    IF parent_owner_user_id <> NEW.owner_user_id THEN
        RAISE EXCEPTION 'a clone and master must have the same owner' USING ERRCODE = '23514';
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER stores_clone_root_guard
BEFORE INSERT OR UPDATE OF master_store_id, owner_user_id ON stores
FOR EACH ROW
EXECUTE FUNCTION enforce_store_clone_root();
