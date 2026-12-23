-- Migration: Optimize team_member_status queries
-- Created: 2026-02-16
-- Purpose: Add index on user_id for faster lookups and improve query performance

-- Add index on user_id for queries that filter by user_id alone
CREATE INDEX IF NOT EXISTS idx_team_member_status_user 
    ON team_member_status(user_id);

-- Analyze the table to update statistics
ANALYZE team_member_status;
