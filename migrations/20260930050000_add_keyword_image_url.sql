SET lock_timeout = '5s';

-- The picture the old platform kept beside a keyword's `icon` (which is an
-- image id or an emoji): a full image URL. Kept as text so a keyword can show
-- its picture without a media row and an owning user. Purely additive: the
-- currently deployed binary neither reads nor writes it.
ALTER TABLE keywords ADD COLUMN image_url TEXT;
