// Team chat assignment notification helpers
use crate::db::DbPool;
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};
use log::{error, info};
use serde_json;
use sqlx;
use uuid::Uuid;

/// Broadcast chat assignment notification to the assigned team member
pub async fn broadcast_chat_assigned(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    conversation_id: Uuid,
    assigned_to: Uuid,
    assigned_by: Option<Uuid>,
    assignment_type: &str,
    store_id: Uuid,
) {
    // Fetch assignee name
    let assignee_name = match sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Team Member') FROM users WHERE id = $1"
    )
    .bind(assigned_to)
    .fetch_one(db_pool)
    .await
    {
        Ok(name) => name,
        Err(e) => {
            error!("Failed to fetch assignee name: {}", e);
            "Team Member".to_string()
        }
    };

    // Fetch customer name and last message preview
    let conversation_data = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT 
            (SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Customer') FROM users WHERE id = c.participant1_id) as customer_name,
            (SELECT encrypted_message FROM messages WHERE conversation_id = c.id ORDER BY created_at DESC LIMIT 1) as last_message
         FROM conversations c
         WHERE c.id = $1"
    )
    .bind(conversation_id)
    .fetch_optional(db_pool)
    .await;

    let (customer_name, last_message_preview) = match conversation_data {
        Ok(Some((name, msg))) => (name, msg),
        _ => (None, None),
    };

    let message = WsOutgoingMessage::ChatAssigned {
        conversation_id: conversation_id.to_string(),
        assigned_to: assigned_to.to_string(),
        assigned_to_name: assignee_name,
        assigned_by: assigned_by.map(|id| id.to_string()),
        assignment_type: assignment_type.to_string(),
        store_id: store_id.to_string(),
        customer_name,
        last_message_preview,
    };

    // Send to assigned team member
    if let Some(sessions) = user_map.get(&assigned_to.to_string()) {
        if let Ok(json) = serde_json::to_string(&message) {
            info!("Sending ChatAssigned notification to user {} ({} session(s))", assigned_to, sessions.len());
            for addr in sessions.iter() {
                addr.do_send(SendText(json.clone()));
            }
        }
    }
}

/// Broadcast chat transfer notification to both old and new assignees
pub async fn broadcast_chat_transferred(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    conversation_id: Uuid,
    from_user_id: Uuid,
    to_user_id: Uuid,
    reason: Option<String>,
) {
    // Fetch user names
    let from_name = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Team Member') FROM users WHERE id = $1"
    )
    .bind(from_user_id)
    .fetch_one(db_pool)
    .await
    .unwrap_or_else(|_| "Team Member".to_string());

    let to_name = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Team Member') FROM users WHERE id = $1"
    )
    .bind(to_user_id)
    .fetch_one(db_pool)
    .await
    .unwrap_or_else(|_| "Team Member".to_string());

    let message = WsOutgoingMessage::ChatTransferred {
        conversation_id: conversation_id.to_string(),
        from_user_id: from_user_id.to_string(),
        from_user_name: from_name,
        to_user_id: to_user_id.to_string(),
        to_user_name: to_name,
        reason,
    };

    if let Ok(json) = serde_json::to_string(&message) {
        // Send to both users
        if let Some(sessions) = user_map.get(&from_user_id.to_string()) {
            info!(
                "Sending ChatTransferred notification to previous assignee {} ({} session(s))",
                from_user_id,
                sessions.len()
            );
            for addr in sessions.iter() {
                addr.do_send(SendText(json.clone()));
            }
        }
        if let Some(sessions) = user_map.get(&to_user_id.to_string()) {
            info!(
                "Sending ChatTransferred notification to new assignee {} ({} session(s))",
                to_user_id,
                sessions.len()
            );
            for addr in sessions.iter() {
                addr.do_send(SendText(json.clone()));
            }
        }
    }
}

/// Broadcast chat resolved notification to all team members with access
pub async fn broadcast_chat_resolved(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    conversation_id: Uuid,
    resolved_by: Uuid,
    store_id: Uuid,
) {
    let resolved_by_name = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Team Member') FROM users WHERE id = $1"
    )
    .bind(resolved_by)
    .fetch_one(db_pool)
    .await
    .unwrap_or_else(|_| "Team Member".to_string());

    let message = WsOutgoingMessage::ChatResolved {
        conversation_id: conversation_id.to_string(),
        resolved_by: resolved_by.to_string(),
        resolved_by_name,
    };

    if let Ok(json) = serde_json::to_string(&message) {
        // Broadcast to all online team members in this store
        let team_members = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM store_team_members WHERE store_id = $1",
        )
        .bind(store_id)
        .fetch_all(db_pool)
        .await
        .unwrap_or_default();

        for member_id in team_members {
            if let Some(sessions) = user_map.get(&member_id.to_string()) {
                for addr in sessions.iter() {
                    addr.do_send(SendText(json.clone()));
                }
            }
        }
    }
}

/// Broadcast unassigned chat notification to available team members
pub async fn broadcast_chat_unassigned(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    conversation_id: Uuid,
    store_id: Uuid,
    previous_assignee: Option<Uuid>,
) {
    let message = WsOutgoingMessage::ChatUnassigned {
        conversation_id: conversation_id.to_string(),
        store_id: store_id.to_string(),
        previous_assignee: previous_assignee.map(|id| id.to_string()),
    };

    if let Ok(json) = serde_json::to_string(&message) {
        // Broadcast to all online team members who can view chats
        let team_members = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM store_team_members 
             WHERE store_id = $1 
             AND permissions->'chat'->>'can_view' = 'true'",
        )
        .bind(store_id)
        .fetch_all(db_pool)
        .await
        .unwrap_or_default();

        for member_id in team_members {
            if let Some(sessions) = user_map.get(&member_id.to_string()) {
                for addr in sessions.iter() {
                    addr.do_send(SendText(json.clone()));
                }
            }
        }
    }
}

/// Broadcast internal note notification to team members
pub async fn broadcast_internal_note_added(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    conversation_id: Uuid,
    note_id: Uuid,
    author_id: Uuid,
    note_content: &str,
    store_id: Uuid,
) {
    let author_name = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Team Member') FROM users WHERE id = $1"
    )
    .bind(author_id)
    .fetch_one(db_pool)
    .await
    .unwrap_or_else(|_| "Team Member".to_string());

    // Truncate note content for preview
    let note_preview = if note_content.len() > 100 {
        format!("{}...", &note_content[..100])
    } else {
        note_content.to_string()
    };

    let message = WsOutgoingMessage::InternalNoteAdded {
        conversation_id: conversation_id.to_string(),
        note_id: note_id.to_string(),
        author_id: author_id.to_string(),
        author_name,
        note_preview,
    };

    if let Ok(json) = serde_json::to_string(&message) {
        // Broadcast to all team members with view permission
        let team_members = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM store_team_members 
             WHERE store_id = $1 
             AND permissions->'chat'->>'can_view' = 'true'",
        )
        .bind(store_id)
        .fetch_all(db_pool)
        .await
        .unwrap_or_default();

        for member_id in team_members {
            // Don't send to the author
            if member_id != author_id {
                if let Some(sessions) = user_map.get(&member_id.to_string()) {
                    for addr in sessions.iter() {
                        addr.do_send(SendText(json.clone()));
                    }
                }
            }
        }
    }
}
