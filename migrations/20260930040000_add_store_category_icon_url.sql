SET lock_timeout = '5s';

-- The icon carried over from the old platform, which stored a plain image URL
-- rather than a media object. Kept as text so the imported categories can show
-- their picture without inventing an owner for a media row. A category's
-- displayed icon is its media object's URL when it has one, else this.
-- Purely additive: the currently deployed binary neither reads nor writes it.
ALTER TABLE store_categories ADD COLUMN icon_url TEXT;
