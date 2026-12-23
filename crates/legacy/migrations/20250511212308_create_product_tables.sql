-- Create product category table
CREATE TABLE IF NOT EXISTS product_categories (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Insert predefined categories
INSERT INTO product_categories (name) VALUES 
('Trending'),
('Restaurants & Food'),
('Vehicles'),
('Property'),
('Phones & Tablets'),
('Electronics'),
('Home Appliances'),
('Health & Beauty'),
('Fashion'),
('Sports, Art & Outdoors'),
('Jobs'),
('Services'),
('Babies & Kids'),
('Pets'),
('Agriculture'),
('Commercial Equipment'),
('Repair and Construction'),
('Crafts & Handwork'),
('Installation & Repair'),
('Other Skilled Trades'),
('Home & Personal Services');

-- Create category keywords table
CREATE TABLE IF NOT EXISTS category_keywords (
    id SERIAL PRIMARY KEY,
    category_id INTEGER NOT NULL REFERENCES product_categories(id) ON DELETE CASCADE,
    keyword VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Insert predefined keywords
INSERT INTO category_keywords (category_id, keyword) VALUES
(1, 'popular'), (1, 'hot'), (1, 'top picks'), (1, 'new arrivals'), (1, 'best sellers'), (1, 'featured'), (1, 'bestselling'),
(2, 'restaurants'), (2, 'takeaway'), (2, 'food'), (2, 'delivery'), (2, 'meals'), (2, 'fast food'), (2, 'local dishes'), (2, 'catering'), (2, 'snacks'), (2, 'drinks'),
(3, 'cars'), (3, 'bikes'), (3, 'trucks'), (3, 'automobiles'), (3, 'motorcycles'), (3, 'vehicle parts'), (3, 'used cars'), (3, 'auto accessories'),
(4, 'houses'), (4, 'apartments'), (4, 'land'), (4, 'rent'), (4, 'lease'), (4, 'buy'), (4, 'commercial property'), (4, 'real estate'),
(5, 'smartphones'), (5, 'iPhones'), (5, 'Android'), (5, 'tablets'), (5, 'mobile phones'), (5, 'phone accessories'), (5, 'power banks'),
(6, 'laptops'), (6, 'TVs'), (6, 'cameras'), (6, 'audio'), (6, 'gadgets'), (6, 'home theatre'), (6, 'headphones'), (6, 'computer accessories'),
(7, 'fridges'), (7, 'microwaves'), (7, 'washing machines'), (7, 'cookers'), (7, 'fans'), (7, 'air conditioners'), (7, 'kitchen appliances'),
(8, 'makeup'), (8, 'cosmetics'), (8, 'skincare'), (8, 'fragrances'), (8, 'wellness'), (8, 'personal care'), (8, 'beauty tools'),
(9, 'clothing'), (9, 'shoes'), (9, 'bags'), (9, 'accessories'), (9, 'menswear'), (9, 'womenswear'), (9, 'caps'), (9, 'watches'),
(10, 'sportswear'), (10, 'equipment'), (10, 'outdoor gear'), (10, 'paintings'), (10, 'gym'), (10, 'art'), (10, 'sculpture'), (10, 'fitness'),
(11, 'vacancies'), (11, 'freelance'), (11, 'contract'), (11, 'remote'), (11, 'hiring'), (11, 'job postings'), (11, 'employment'),
(12, 'plumbing'), (12, 'electrical'), (12, 'repairs'), (12, 'cleaning'), (12, 'IT services'), (12, 'haircut'), (12, 'salon'), (12, 'freelancers'),
(13, 'baby clothes'), (13, 'strollers'), (13, 'diapers'), (13, 'baby food'), (13, 'toys'), (13, 'cribs'), (13, 'educational'), (13, 'feeding'),
(14, 'dogs'), (14, 'cats'), (14, 'fish'), (14, 'pet food'), (14, 'grooming'), (14, 'vets'), (14, 'puppies'), (14, 'pet accessories'),
(15, 'farm tools'), (15, 'seeds'), (15, 'fertilizer'), (15, 'livestock'), (15, 'poultry'), (15, 'tractors'), (15, 'agribusiness'),
(16, 'industrial'), (16, 'heavy duty'), (16, 'machines'), (16, 'farming tools'), (16, 'office equipment'), (16, 'generators'),
(17, 'building'), (17, 'tools'), (17, 'tiling'), (17, 'plumbing'), (17, 'POP'), (17, 'welding'), (17, 'carpentry'), (17, 'cement'), (17, 'roofing'),
(18, 'furniture'), (18, 'leatherwork'), (18, 'blacksmith'), (18, 'pottery'), (18, 'handmade'), (18, 'beads'), (18, 'sculpting'), (18, 'woodwork'),
(19, 'AC repair'), (19, 'solar'), (19, 'TV install'), (19, 'phone repair'), (19, 'electronics'), (19, 'Starlink'), (19, 'antenna'), (19, 'satellite'),
(20, 'butchers'), (20, 'bakers'), (20, 'laundry'), (20, 'dry cleaners'), (20, 'printing'), (20, 'signwriters'), (20, 'tailoring'), (20, 'generator repair'),
(21, 'tailors'), (21, 'hairdressers'), (21, 'barbers'), (21, 'shoemakers'), (21, 'makeup artists'), (21, 'fashion'), (21, 'home services');

-- Create products table
CREATE TABLE IF NOT EXISTS products (
    id SERIAL PRIMARY KEY,
    store_id INTEGER NOT NULL,
    product_name VARCHAR(255) NOT NULL,
    price DECIMAL(10, 2) NOT NULL,
    image_id VARCHAR(255),
    category_id INTEGER NOT NULL REFERENCES product_categories(id),
    status VARCHAR(20) NOT NULL CHECK (status IN ('Available', 'Out of stock')),
    description TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Index for faster category lookup
CREATE INDEX IF NOT EXISTS products_category_idx ON products(category_id);

-- Index for store products lookup
CREATE INDEX IF NOT EXISTS products_store_idx ON products(store_id);