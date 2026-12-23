-- Add unique constraint to prevent duplicate image_id for the same product
ALTER TABLE product_images 
ADD CONSTRAINT product_images_product_id_image_id_unique 
UNIQUE (product_id, image_id);