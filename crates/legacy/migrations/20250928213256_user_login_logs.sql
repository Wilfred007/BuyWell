CREATE TABLE user_login_logs (
    user_id UUID REFERENCES users(id),
    login_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);-- Add migration script here
