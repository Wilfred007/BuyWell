use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone, sqlx::FromRow)]
pub struct GroupBrief {
    pub id: i32,
    pub name: String,
}
