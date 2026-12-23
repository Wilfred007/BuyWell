-- Create regions table
CREATE TABLE IF NOT EXISTS regions (
    id SERIAL PRIMARY KEY,
    name VARCHAR(100) NOT NULL UNIQUE,
    code VARCHAR(20) NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create states table
CREATE TABLE IF NOT EXISTS states (
    id SERIAL PRIMARY KEY,
    region_id INTEGER NOT NULL REFERENCES regions(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    iso2 VARCHAR(10) NOT NULL UNIQUE,
    country_code VARCHAR(10) NOT NULL DEFAULT 'NG',
    latitude DECIMAL(10, 8),
    longitude DECIMAL(11, 8),
    external_id INTEGER,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(region_id, iso2)
);

-- Create lgas table (Local Government Areas)
CREATE TABLE IF NOT EXISTS lgas (
    id SERIAL PRIMARY KEY,
    state_id INTEGER NOT NULL REFERENCES states(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    slug VARCHAR(100),
    code VARCHAR(20),
    state_name VARCHAR(100),
    external_id INTEGER,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(state_id, name)
);

-- Create cities table
CREATE TABLE IF NOT EXISTS cities (
    id SERIAL PRIMARY KEY,
    lga_id INTEGER REFERENCES lgas(id) ON DELETE SET NULL,
    state_id INTEGER NOT NULL REFERENCES states(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    latitude DECIMAL(10, 8),
    longitude DECIMAL(11, 8),
    external_id INTEGER,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(state_id, name)
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_states_region_id ON states(region_id);
CREATE INDEX IF NOT EXISTS idx_states_iso2 ON states(iso2);
CREATE INDEX IF NOT EXISTS idx_states_external_id ON states(external_id);
CREATE INDEX IF NOT EXISTS idx_lgas_state_id ON lgas(state_id);
CREATE INDEX IF NOT EXISTS idx_lgas_external_id ON lgas(external_id);
CREATE INDEX IF NOT EXISTS idx_cities_lga_id ON cities(lga_id);
CREATE INDEX IF NOT EXISTS idx_cities_state_id ON cities(state_id);
CREATE INDEX IF NOT EXISTS idx_cities_external_id ON cities(external_id);

-- Create trigger function to update updated_at timestamp
CREATE OR REPLACE FUNCTION trigger_set_timestamp_regions()
RETURNS TRIGGER AS $$
BEGIN
  NEW.updated_at = NOW();
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Create triggers for updated_at
CREATE TRIGGER set_timestamp_regions
BEFORE UPDATE ON regions
FOR EACH ROW
EXECUTE PROCEDURE trigger_set_timestamp_regions();

CREATE TRIGGER set_timestamp_states
BEFORE UPDATE ON states
FOR EACH ROW
EXECUTE PROCEDURE trigger_set_timestamp_regions();

CREATE TRIGGER set_timestamp_lgas
BEFORE UPDATE ON lgas
FOR EACH ROW
EXECUTE PROCEDURE trigger_set_timestamp_regions();

CREATE TRIGGER set_timestamp_cities
BEFORE UPDATE ON cities
FOR EACH ROW
EXECUTE PROCEDURE trigger_set_timestamp_regions();
