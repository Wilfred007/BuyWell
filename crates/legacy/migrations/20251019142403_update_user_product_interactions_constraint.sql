-- Update user_product_interactions table constraint to allow 'like' and 'unlike' interaction types

-- Drop the existing check constraint
ALTER TABLE user_product_interactions DROP CONSTRAINT IF EXISTS user_product_interactions_interaction_type_check;

-- Add the updated check constraint with 'like' and 'unlike' included
ALTER TABLE user_product_interactions 
ADD CONSTRAINT user_product_interactions_interaction_type_check 
CHECK (interaction_type IN ('view', 'cart_add', 'purchase', 'search', 'like', 'unlike'));