-- Create permission templates table
CREATE TABLE permission_templates (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name VARCHAR(100) NOT NULL,
    role VARCHAR(50) NOT NULL CHECK (role IN ('SuperAdmin', 'StoreAdmin', 'CloneManager', 'ProductManager', 'Staff', 'Viewer')),
    permissions JSONB NOT NULL,
    description TEXT,
    is_system_template BOOLEAN DEFAULT false,
    created_by UUID REFERENCES users(id),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes
CREATE INDEX IF NOT EXISTS idx_permission_templates_role ON permission_templates(role);
CREATE INDEX IF NOT EXISTS idx_permission_templates_system ON permission_templates(is_system_template);
CREATE INDEX IF NOT EXISTS idx_permission_templates_created_by ON permission_templates(created_by);

-- Create trigger for updated_at
CREATE TRIGGER trigger_permission_templates_updated_at
    BEFORE UPDATE ON permission_templates
    FOR EACH ROW
    EXECUTE FUNCTION update_stores_updated_at();

-- Insert default system templates
INSERT INTO permission_templates (name, role, permissions, description, is_system_template) VALUES
('Super Admin Default', 'SuperAdmin', '{
  "stores": {
    "can_create": true,
    "can_read": true,
    "can_update": true,
    "can_delete": true,
    "can_clone": true,
    "can_manage_all_clones": true
  },
  "team": {
    "can_invite": true,
    "can_remove": true,
    "can_update_roles": true,
    "can_view_all_members": true
  },
  "products": {
    "can_create": true,
    "can_read": true,
    "can_update": true,
    "can_delete": true,
    "can_manage_all_stores": true
  },
  "audit": {
    "can_view_own_actions": true,
    "can_view_store_logs": true,
    "can_view_product_logs": true,
    "can_view_team_logs": true,
    "can_view_system_logs": true,
    "can_export_logs": true,
    "can_view_sensitive_data": true,
    "scope": "all"
  }
}', 'Default permissions for Super Admin role', true),

('Store Admin Default', 'StoreAdmin', '{
  "stores": {
    "can_create": false,
    "can_read": true,
    "can_update": true,
    "can_delete": false,
    "can_clone": true,
    "can_manage_own_clones": true
  },
  "team": {
    "can_invite": true,
    "can_remove": true,
    "can_update_roles": true,
    "can_view_store_members": true
  },
  "products": {
    "can_create": true,
    "can_read": true,
    "can_update": true,
    "can_delete": true,
    "can_manage_store_products": true
  },
  "audit": {
    "can_view_own_actions": true,
    "can_view_store_logs": true,
    "can_view_product_logs": true,
    "can_view_team_logs": true,
    "can_export_logs": false,
    "can_view_sensitive_data": false,
    "scope": "store"
  }
}', 'Default permissions for Store Admin role', true),

('Clone Manager Default', 'CloneManager', '{
  "stores": {
    "can_create": false,
    "can_read": true,
    "can_update": true,
    "can_delete": false,
    "can_clone": false,
    "can_manage_assigned_clone": true
  },
  "team": {
    "can_invite": true,
    "can_remove": false,
    "can_update_roles": false,
    "can_view_clone_members": true
  },
  "products": {
    "can_create": true,
    "can_read": true,
    "can_update": true,
    "can_delete": true,
    "can_manage_clone_products": true
  },
  "audit": {
    "can_view_own_actions": true,
    "can_view_store_logs": true,
    "can_view_product_logs": true,
    "can_view_team_logs": false,
    "can_export_logs": false,
    "can_view_sensitive_data": false,
    "scope": "clone"
  }
}', 'Default permissions for Clone Manager role', true);