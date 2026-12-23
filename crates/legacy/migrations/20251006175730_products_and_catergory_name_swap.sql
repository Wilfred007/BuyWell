-- Active: 1746383514657@@localhost@5434@kudicall
ALTER TABLE store_categories RENAME TO product_categories_new;
ALTER TABLE product_categories RENAME TO store_categories_new;