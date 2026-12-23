-- Add migration script here
CREATE TABLE store_locations (
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    store_id uuid NOT NULL,
    name varchar(255) NOT NULL, -- e.g., "Downtown Branch"
    address text NOT NULL,
    latitude double precision,
    longitude double precision,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    PRIMARY KEY (id),
    CONSTRAINT store_locations_store_id_fkey FOREIGN KEY (store_id) 
        REFERENCES stores(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS store_locations_store_id_idx ON public.store_locations USING btree (store_id);

COMMENT ON TABLE store_locations IS 'Stores multiple locations for each store.';