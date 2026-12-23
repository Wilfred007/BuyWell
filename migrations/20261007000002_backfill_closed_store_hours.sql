SET lock_timeout = '5s';

-- A store must carry exactly seven store_hours rows, one per weekday, with both
-- times NULL on a closed day; loading any other count fails and the store
-- endpoints return 500. The legacy import only carried days that had an enabled
-- slot, so imported stores were left with 0 to 6 rows. Add the missing weekdays
-- as closed. Existing rows, and therefore every open window, are untouched, and
-- stores that already have all seven days are unaffected.
INSERT INTO store_hours (store_id, day_of_week, open_time, close_time)
SELECT s.id, d.n, NULL, NULL
FROM stores s
CROSS JOIN generate_series(0, 6) AS d(n)
ON CONFLICT (store_id, day_of_week) DO NOTHING;
