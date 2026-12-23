-- One of a service's alternate pricing tiers (e.g. "Basic wash", "Full
-- detail"). New stack does not carry legacy's `pricing_type`/`package_status`
-- forward as separate fields — a package is simply active or not, matching
-- Product.is_active's soft-deactivation convention. See ServicePackage's
-- domain doc (crates/domain/src/commerce/entity/service_package.rs).
SET lock_timeout = '5s';

CREATE TABLE service_packages (
    id              UUID PRIMARY KEY,
    service_id      UUID NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    description     TEXT,
    price_amount    NUMERIC(20,4) NOT NULL CHECK (price_amount > 0),
    is_active       BOOLEAN NOT NULL DEFAULT true,
    image_media_id  UUID REFERENCES media(id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_service_packages_service_id ON service_packages (service_id);
