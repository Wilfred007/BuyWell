-- Create group_contributions table
CREATE TABLE IF NOT EXISTS group_contributions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    creator_id UUID NOT NULL REFERENCES users(id),
    recipient_id UUID NOT NULL REFERENCES users(id),
    admin_id UUID NOT NULL REFERENCES users(id),
    
    name VARCHAR(255) NOT NULL,
    description TEXT,
    status VARCHAR(20) NOT NULL DEFAULT 'ongoing',
    
    target_amount NUMERIC(19, 4),
    balance NUMERIC(19, 4) NOT NULL DEFAULT 0,
    min_amount_per_donation NUMERIC(19, 4),
    max_amount_per_person NUMERIC(19, 4),
    
    release_approval_needed BOOLEAN NOT NULL DEFAULT true,
    shareable_by_link BOOLEAN NOT NULL DEFAULT true,
    
    end_date TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    CONSTRAINT check_positive_balance CHECK (balance >= 0)
);

-- Create contribution_donations table
CREATE TABLE IF NOT EXISTS contribution_donations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    contribution_id UUID NOT NULL REFERENCES group_contributions(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id),
    amount NUMERIC(19, 4) NOT NULL,
    is_anonymous BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_group_contributions_group_id ON group_contributions(group_id);
CREATE INDEX IF NOT EXISTS idx_group_contributions_status ON group_contributions(status);
CREATE INDEX IF NOT EXISTS idx_contribution_donations_contribution_id ON contribution_donations(contribution_id);
CREATE INDEX IF NOT EXISTS idx_contribution_donations_user_id ON contribution_donations(user_id);
