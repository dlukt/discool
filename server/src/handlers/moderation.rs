use axum::{
    Json,
    extract::rejection::JsonRejection,
    extract::rejection::QueryRejection,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    AppError, AppState,
    middleware::auth::AuthenticatedUser,
    services::moderation_service::{
        self, ActOnReportInput, CreateBanInput, CreateKickInput, CreateMessageDeleteInput,
        CreateMessageReportInput, CreateMuteInput, CreateUserReportInput, CreateVoiceKickInput,
        DismissReportInput, ListModerationLogInput, ListReportQueueInput,
        ListUserMessageHistoryInput, ReviewReportInput,
    },
    ws::{gateway, protocol::ServerOp, registry},
};

#[derive(Debug, Deserialize)]
pub struct CreateMuteRequest {
    pub target_user_id: Option<String>,
    pub reason: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<i64>,
    #[serde(default)]
    pub is_permanent: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct CreateKickRequest {
    pub target_user_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateVoiceKickRequest {
    pub target_user_id: Option<String>,
    pub reason: Option<String>,
    pub channel_slug: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateBanRequest {
    pub target_user_id: Option<String>,
    pub reason: Option<String>,
    pub delete_message_window: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateMessageDeleteRequest {
    pub channel_slug: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateReportRequest {
    pub reason: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListModerationLogQuery {
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub order: Option<String>,
    #[serde(default)]
    pub action_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListUserMessageHistoryQuery {
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub channel_slug: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListReportQueueQuery {
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DismissReportRequest {
    #[serde(default)]
    pub dismissal_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ActOnReportRequest {
    pub action_type: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<i64>,
    #[serde(default)]
    pub delete_message_window: Option<String>,
}

pub async fn create_mute(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    payload: Result<Json<CreateMuteRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_create_mute_input(req)?;
    let created =
        moderation_service::create_mute(&state.pool, &user.user_id, &guild_slug, input).await?;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_kick(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    payload: Result<Json<CreateKickRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_create_kick_input(req)?;
    let created =
        moderation_service::create_kick(&state.pool, &user.user_id, &guild_slug, input).await?;
    handle_guild_member_removal(
        &state,
        &created.guild_id,
        &created.guild_slug,
        &created.actor_user_id,
        &created.target_user_id,
        "kick",
    )
    .await;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_voice_kick(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    payload: Result<Json<CreateVoiceKickRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_create_voice_kick_input(req)?;
    let created =
        moderation_service::create_voice_kick(&state.pool, &user.user_id, &guild_slug, input)
            .await?;
    gateway::disconnect_user_from_voice_channel(
        &state.pool,
        state.voice_runtime.as_ref(),
        &created.guild_id,
        &created.channel_id,
        &created.target_user_id,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_ban(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    payload: Result<Json<CreateBanRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_create_ban_input(req)?;
    let created = moderation_service::create_ban(
        &state.pool,
        &state.config.attachments,
        &user.user_id,
        &guild_slug,
        input,
    )
    .await?;
    handle_guild_member_removal(
        &state,
        &created.guild_id,
        &created.guild_slug,
        &created.actor_user_id,
        &created.target_user_id,
        "ban",
    )
    .await;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_message_delete(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, message_id)): Path<(String, String)>,
    payload: Result<Json<CreateMessageDeleteRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_create_message_delete_input(req, message_id)?;
    let created =
        moderation_service::create_message_delete(&state.pool, &user.user_id, &guild_slug, input)
            .await?;
    registry::broadcast_to_channel(
        &created.guild_slug,
        &created.channel_slug,
        ServerOp::MessageDelete,
        &json!({
            "id": created.message_id.clone(),
            "guild_slug": created.guild_slug.clone(),
            "channel_slug": created.channel_slug.clone(),
        }),
    );
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_message_report(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, message_id)): Path<(String, String)>,
    payload: Result<Json<CreateReportRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let (reason, category) = to_create_report_payload(req)?;
    let created = moderation_service::create_message_report(
        &state.pool,
        &user.user_id,
        &guild_slug,
        CreateMessageReportInput {
            message_id,
            reason,
            category,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn create_user_report(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, target_user_id)): Path<(String, String)>,
    payload: Result<Json<CreateReportRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let (reason, category) = to_create_report_payload(req)?;
    let created = moderation_service::create_user_report(
        &state.pool,
        &user.user_id,
        &guild_slug,
        CreateUserReportInput {
            target_user_id,
            reason,
            category,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "data": created }))).into_response())
}

pub async fn list_report_queue(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    query: Result<Query<ListReportQueueQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) =
        query.map_err(|_| AppError::ValidationError("Invalid query parameters".to_string()))?;
    let page = moderation_service::list_report_queue(
        &state.pool,
        &user.user_id,
        &guild_slug,
        to_list_report_queue_input(query),
    )
    .await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "data": page.entries, "cursor": page.cursor })),
    )
        .into_response())
}

pub async fn review_report(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, report_id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let reviewed = moderation_service::review_report(
        &state.pool,
        &user.user_id,
        &guild_slug,
        ReviewReportInput { report_id },
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "data": reviewed }))).into_response())
}

pub async fn dismiss_report(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, report_id)): Path<(String, String)>,
    payload: Result<Json<DismissReportRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let dismissed = moderation_service::dismiss_report(
        &state.pool,
        &user.user_id,
        &guild_slug,
        to_dismiss_report_input(report_id, req)?,
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "data": dismissed }))).into_response())
}

pub async fn act_on_report(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, report_id)): Path<(String, String)>,
    payload: Result<Json<ActOnReportRequest>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(req) =
        payload.map_err(|_| AppError::ValidationError("Invalid request body".to_string()))?;
    let input = to_act_on_report_input(report_id, req)?;
    let state_ref = &state;
    let actor_user_id = &user.user_id;
    let acted = moderation_service::act_on_report(
        &state.pool,
        &state.config.attachments,
        &user.user_id,
        &guild_slug,
        input,
        |guild_id, guild_slug, target_user_id, action_type| async move {
            handle_guild_member_removal(
                state_ref,
                &guild_id,
                &guild_slug,
                actor_user_id,
                &target_user_id,
                action_type,
            )
            .await;
        },
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "data": acted }))).into_response())
}

pub async fn list_bans(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
) -> Result<Response, AppError> {
    let bans = moderation_service::list_bans(&state.pool, &user.user_id, &guild_slug).await?;
    Ok((StatusCode::OK, Json(json!({ "data": bans }))).into_response())
}

pub async fn list_moderation_log(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
    query: Result<Query<ListModerationLogQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) =
        query.map_err(|_| AppError::ValidationError("Invalid query parameters".to_string()))?;
    let page = moderation_service::list_moderation_log(
        &state.pool,
        &user.user_id,
        &guild_slug,
        ListModerationLogInput {
            limit: query.limit,
            cursor: query.cursor,
            order: query.order,
            action_type: query.action_type,
        },
    )
    .await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "data": page.entries, "cursor": page.cursor })),
    )
        .into_response())
}

pub async fn list_user_message_history(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, target_user_id)): Path<(String, String)>,
    query: Result<Query<ListUserMessageHistoryQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) =
        query.map_err(|_| AppError::ValidationError("Invalid query parameters".to_string()))?;
    let input = to_list_user_message_history_input(target_user_id, query)?;
    let page = moderation_service::list_user_message_history(
        &state.pool,
        &user.user_id,
        &guild_slug,
        input,
    )
    .await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "data": page.entries, "cursor": page.cursor })),
    )
        .into_response())
}

pub async fn delete_ban(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path((guild_slug, ban_id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let removed =
        moderation_service::unban(&state.pool, &user.user_id, &guild_slug, &ban_id).await?;
    emit_guild_member_update(
        &guild_slug,
        &removed.unbanned_by_user_id,
        &removed.target_user_id,
        "unban",
        false,
    );
    Ok((StatusCode::OK, Json(json!({ "data": removed }))).into_response())
}

pub async fn get_my_mute_status(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Path(guild_slug): Path<String>,
) -> Result<Response, AppError> {
    let status =
        moderation_service::get_my_mute_status(&state.pool, &user.user_id, &guild_slug).await?;
    Ok((StatusCode::OK, Json(json!({ "data": status }))).into_response())
}

fn to_create_mute_input(req: CreateMuteRequest) -> Result<CreateMuteInput, AppError> {
    let target_user_id = req.target_user_id.as_deref().unwrap_or("").trim();
    if target_user_id.is_empty() {
        return Err(AppError::ValidationError(
            "target_user_id is required".to_string(),
        ));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }

    let is_permanent = req.is_permanent.unwrap_or(false);
    let duration_seconds = if is_permanent {
        None
    } else {
        Some(req.duration_seconds.ok_or_else(|| {
            AppError::ValidationError(
                "duration_seconds is required unless is_permanent is true".to_string(),
            )
        })?)
    };

    Ok(CreateMuteInput {
        target_user_id: target_user_id.to_string(),
        reason: reason.to_string(),
        duration_seconds,
    })
}

fn to_create_kick_input(req: CreateKickRequest) -> Result<CreateKickInput, AppError> {
    let target_user_id = req.target_user_id.as_deref().unwrap_or("").trim();
    if target_user_id.is_empty() {
        return Err(AppError::ValidationError(
            "target_user_id is required".to_string(),
        ));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }

    Ok(CreateKickInput {
        target_user_id: target_user_id.to_string(),
        reason: reason.to_string(),
    })
}

fn to_create_voice_kick_input(
    req: CreateVoiceKickRequest,
) -> Result<CreateVoiceKickInput, AppError> {
    let target_user_id = req.target_user_id.as_deref().unwrap_or("").trim();
    if target_user_id.is_empty() {
        return Err(AppError::ValidationError(
            "target_user_id is required".to_string(),
        ));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }
    let channel_slug = req.channel_slug.as_deref().unwrap_or("").trim();
    if channel_slug.is_empty() {
        return Err(AppError::ValidationError(
            "channel_slug is required".to_string(),
        ));
    }

    Ok(CreateVoiceKickInput {
        target_user_id: target_user_id.to_string(),
        reason: reason.to_string(),
        channel_slug: channel_slug.to_string(),
    })
}

fn to_create_ban_input(req: CreateBanRequest) -> Result<CreateBanInput, AppError> {
    let target_user_id = req.target_user_id.as_deref().unwrap_or("").trim();
    if target_user_id.is_empty() {
        return Err(AppError::ValidationError(
            "target_user_id is required".to_string(),
        ));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }
    let delete_message_window = req.delete_message_window.as_deref().unwrap_or("").trim();
    if delete_message_window.is_empty() {
        return Err(AppError::ValidationError(
            "delete_message_window is required".to_string(),
        ));
    }

    Ok(CreateBanInput {
        target_user_id: target_user_id.to_string(),
        reason: reason.to_string(),
        delete_message_window: delete_message_window.to_string(),
    })
}

fn to_create_message_delete_input(
    req: CreateMessageDeleteRequest,
    message_id: String,
) -> Result<CreateMessageDeleteInput, AppError> {
    let normalized_message_id = message_id.trim();
    if normalized_message_id.is_empty() {
        return Err(AppError::ValidationError(
            "message_id is required".to_string(),
        ));
    }
    let channel_slug = req.channel_slug.as_deref().unwrap_or("").trim();
    if channel_slug.is_empty() {
        return Err(AppError::ValidationError(
            "channel_slug is required".to_string(),
        ));
    }
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }

    Ok(CreateMessageDeleteInput {
        message_id: normalized_message_id.to_string(),
        channel_slug: channel_slug.to_string(),
        reason: reason.to_string(),
    })
}

fn to_create_report_payload(
    req: CreateReportRequest,
) -> Result<(String, Option<String>), AppError> {
    let reason = req.reason.as_deref().unwrap_or("").trim();
    if reason.is_empty() {
        return Err(AppError::ValidationError("reason is required".to_string()));
    }
    let category = req
        .category
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    Ok((reason.to_string(), category))
}

fn to_list_report_queue_input(query: ListReportQueueQuery) -> ListReportQueueInput {
    ListReportQueueInput {
        limit: query.limit,
        cursor: query.cursor,
        status: query.status,
    }
}

fn to_dismiss_report_input(
    report_id: String,
    req: DismissReportRequest,
) -> Result<DismissReportInput, AppError> {
    let normalized_report_id = report_id.trim();
    if normalized_report_id.is_empty() {
        return Err(AppError::ValidationError(
            "report_id is required".to_string(),
        ));
    }
    let dismissal_reason = req
        .dismissal_reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    Ok(DismissReportInput {
        report_id: normalized_report_id.to_string(),
        dismissal_reason,
    })
}

fn to_act_on_report_input(
    report_id: String,
    req: ActOnReportRequest,
) -> Result<ActOnReportInput, AppError> {
    let normalized_report_id = report_id.trim();
    if normalized_report_id.is_empty() {
        return Err(AppError::ValidationError(
            "report_id is required".to_string(),
        ));
    }
    let action_type = req.action_type.as_deref().unwrap_or("").trim();
    if action_type.is_empty() {
        return Err(AppError::ValidationError(
            "action_type is required".to_string(),
        ));
    }
    let reason = req
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    let delete_message_window = req
        .delete_message_window
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    Ok(ActOnReportInput {
        report_id: normalized_report_id.to_string(),
        action_type: action_type.to_string(),
        reason,
        duration_seconds: req.duration_seconds,
        delete_message_window,
    })
}

fn to_list_user_message_history_input(
    target_user_id: String,
    query: ListUserMessageHistoryQuery,
) -> Result<ListUserMessageHistoryInput, AppError> {
    let normalized_target_user_id = target_user_id.trim();
    if normalized_target_user_id.is_empty() {
        return Err(AppError::ValidationError(
            "target_user_id is required".to_string(),
        ));
    }
    Ok(ListUserMessageHistoryInput {
        target_user_id: normalized_target_user_id.to_string(),
        limit: query.limit,
        cursor: query.cursor,
        channel_slug: query.channel_slug,
        from: query.from,
        to: query.to,
    })
}

async fn handle_guild_member_removal(
    state: &AppState,
    guild_id: &str,
    guild_slug: &str,
    actor_user_id: &str,
    target_user_id: &str,
    action_type: &str,
) {
    gateway::disconnect_user_from_voice_guild(
        &state.pool,
        state.voice_runtime.as_ref(),
        guild_id,
        target_user_id,
    )
    .await;
    emit_guild_member_update(guild_slug, actor_user_id, target_user_id, action_type, true);
}

fn emit_guild_member_update(
    guild_slug: &str,
    actor_user_id: &str,
    target_user_id: &str,
    action_type: &str,
    unsubscribe_target: bool,
) {
    let event = if action_type == "unban" {
        "ban_updated"
    } else {
        "member_removed"
    };
    let target_users = vec![actor_user_id.to_string(), target_user_id.to_string()];
    for connection in registry::user_connection_targets(&target_users) {
        if unsubscribe_target && connection.user_id == target_user_id {
            registry::unsubscribe(&connection.connection_id, guild_slug, None);
        }
        registry::send_event(
            &connection.connection_id,
            ServerOp::GuildUpdate,
            &json!({
                "guild_slug": guild_slug,
                "event": event,
                "action_type": action_type,
                "target_user_id": target_user_id,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use axum::{body::to_bytes, extract::State};
    use dashmap::DashMap;
    use serde_json::Value;

    use super::*;

    async fn test_state() -> AppState {
        let mut cfg = crate::config::Config::default();
        cfg.database = Some(crate::config::DatabaseConfig {
            url: "sqlite::memory:".to_string(),
            max_connections: 1,
        });

        let pool = crate::db::init_pool(cfg.database.as_ref().unwrap())
            .await
            .unwrap();
        crate::db::run_migrations(&pool).await.unwrap();

        AppState {
            config: Arc::new(cfg),
            pool,
            start_time: Instant::now(),
            challenges: Arc::new(DashMap::new()),
            p2p_metadata: Arc::new(std::sync::RwLock::new(crate::p2p::P2pMetadata::default())),
            voice_runtime: Arc::new(crate::webrtc::voice_channel::VoiceRuntime::new(
                crate::config::VoiceConfig::default(),
            )),
        }
    }

    async fn seed_guild_fixture(state: &AppState) {
        let created_at = "2026-03-01T00:00:00Z";
        match &state.pool {
            crate::db::DbPool::Postgres(pool) => {
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7)")
                    .bind("owner-user-id")
                    .bind("did:key:owner")
                    .bind("pk-owner")
                    .bind("owner")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7)")
                    .bind("mod-user-id")
                    .bind("did:key:mod")
                    .bind("pk-mod")
                    .bind("mod")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7)")
                    .bind("target-user-id")
                    .bind("did:key:target")
                    .bind("pk-target")
                    .bind("target")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guilds (id, slug, name, description, owner_id, default_channel_slug, created_at, updated_at) VALUES ($1, $2, $3, NULL, $4, $5, $6, $7)")
                    .bind("guild-id")
                    .bind("test-guild")
                    .bind("Test Guild")
                    .bind("owner-user-id")
                    .bind("general")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES ($1, $2, $3, NULL)")
                    .bind("guild-id")
                    .bind("mod-user-id")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES ($1, $2, $3, NULL)")
                    .bind("guild-id")
                    .bind("target-user-id")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO roles (id, guild_id, name, color, position, permissions_bitflag, is_default, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
                    .bind("role-everyone")
                    .bind("guild-id")
                    .bind("@everyone")
                    .bind("#99aab5")
                    .bind(2_147_483_647_i64)
                    .bind(crate::permissions::default_everyone_permissions_i64())
                    .bind(1_i64)
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO roles (id, guild_id, name, color, position, permissions_bitflag, is_default, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
                    .bind("role-mod")
                    .bind("guild-id")
                    .bind("Moderator")
                    .bind("#3366ff")
                    .bind(10_i64)
                    .bind(
                        (crate::permissions::MUTE_MEMBERS
                            | crate::permissions::KICK_MEMBERS
                            | crate::permissions::BAN_MEMBERS
                            | crate::permissions::VIEW_MOD_LOG
                            | crate::permissions::MANAGE_MESSAGES)
                            as i64,
                    )
                    .bind(0_i64)
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES ($1, $2, $3, $4)")
                    .bind("guild-id")
                    .bind("mod-user-id")
                    .bind("role-mod")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
            }
            crate::db::DbPool::Sqlite(pool) => {
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")
                    .bind("owner-user-id")
                    .bind("did:key:owner")
                    .bind("pk-owner")
                    .bind("owner")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")
                    .bind("mod-user-id")
                    .bind("did:key:mod")
                    .bind("pk-mod")
                    .bind("mod")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO users (id, did_key, public_key_multibase, username, avatar_color, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")
                    .bind("target-user-id")
                    .bind("did:key:target")
                    .bind("pk-target")
                    .bind("target")
                    .bind("#99aab5")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guilds (id, slug, name, description, owner_id, default_channel_slug, created_at, updated_at) VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7)")
                    .bind("guild-id")
                    .bind("test-guild")
                    .bind("Test Guild")
                    .bind("owner-user-id")
                    .bind("general")
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)")
                    .bind("guild-id")
                    .bind("mod-user-id")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)")
                    .bind("guild-id")
                    .bind("target-user-id")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO roles (id, guild_id, name, color, position, permissions_bitflag, is_default, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")
                    .bind("role-everyone")
                    .bind("guild-id")
                    .bind("@everyone")
                    .bind("#99aab5")
                    .bind(2_147_483_647_i64)
                    .bind(crate::permissions::default_everyone_permissions_i64())
                    .bind(1_i64)
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO roles (id, guild_id, name, color, position, permissions_bitflag, is_default, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")
                    .bind("role-mod")
                    .bind("guild-id")
                    .bind("Moderator")
                    .bind("#3366ff")
                    .bind(10_i64)
                    .bind(
                        (crate::permissions::MUTE_MEMBERS
                            | crate::permissions::KICK_MEMBERS
                            | crate::permissions::BAN_MEMBERS
                            | crate::permissions::VIEW_MOD_LOG
                            | crate::permissions::MANAGE_MESSAGES)
                            as i64,
                    )
                    .bind(0_i64)
                    .bind(created_at)
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES (?1, ?2, ?3, ?4)")
                    .bind("guild-id")
                    .bind("mod-user-id")
                    .bind("role-mod")
                    .bind(created_at)
                    .execute(pool)
                    .await
                    .unwrap();
            }
        }
    }

    async fn seed_voice_channel(state: &AppState) {
        let created_at = "2026-03-01T00:00:00Z";
        match &state.pool {
            crate::db::DbPool::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind("voice-channel-id")
                .bind("guild-id")
                .bind("voice-room")
                .bind("Voice Room")
                .bind("voice")
                .bind(1_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
            }
            crate::db::DbPool::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .bind("voice-channel-id")
                .bind("guild-id")
                .bind("voice-room")
                .bind("Voice Room")
                .bind("voice")
                .bind(1_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
            }
        }
    }

    async fn seed_text_channel_message(state: &AppState, message_id: &str, author_user_id: &str) {
        let created_at = "2026-03-01T00:00:00Z";
        match &state.pool {
            crate::db::DbPool::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind("text-channel-id")
                .bind("guild-id")
                .bind("general")
                .bind("general")
                .bind("text")
                .bind(0_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
                sqlx::query(
                    "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(message_id)
                .bind("guild-id")
                .bind("text-channel-id")
                .bind(author_user_id)
                .bind("message")
                .bind(0_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
            }
            crate::db::DbPool::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .bind("text-channel-id")
                .bind("guild-id")
                .bind("general")
                .bind("general")
                .bind("text")
                .bind(0_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
                sqlx::query(
                    "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .bind(message_id)
                .bind("guild-id")
                .bind("text-channel-id")
                .bind(author_user_id)
                .bind("message")
                .bind(0_i64)
                .bind(created_at)
                .bind(created_at)
                .execute(pool)
                .await
                .unwrap();
            }
        }
    }

    fn mod_user() -> AuthenticatedUser {
        AuthenticatedUser {
            user_id: "mod-user-id".to_string(),
            session_id: "session-id".to_string(),
            username: "mod".to_string(),
            did_key: "did:key:mod".to_string(),
        }
    }

    #[test]
    fn to_create_mute_input_validates_required_fields() {
        let missing_target = to_create_mute_input(CreateMuteRequest {
            target_user_id: None,
            reason: Some("reason".to_string()),
            duration_seconds: Some(3600),
            is_permanent: Some(false),
        });
        assert!(matches!(missing_target, Err(AppError::ValidationError(_))));

        let missing_reason = to_create_mute_input(CreateMuteRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("   ".to_string()),
            duration_seconds: Some(3600),
            is_permanent: Some(false),
        });
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));

        let missing_duration = to_create_mute_input(CreateMuteRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("reason".to_string()),
            duration_seconds: None,
            is_permanent: Some(false),
        });
        assert!(matches!(
            missing_duration,
            Err(AppError::ValidationError(_))
        ));
    }

    #[test]
    fn to_create_kick_input_validates_required_fields() {
        let missing_target = to_create_kick_input(CreateKickRequest {
            target_user_id: None,
            reason: Some("reason".to_string()),
        });
        assert!(matches!(missing_target, Err(AppError::ValidationError(_))));

        let missing_reason = to_create_kick_input(CreateKickRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("   ".to_string()),
        });
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn to_create_voice_kick_input_validates_required_fields() {
        let missing_target = to_create_voice_kick_input(CreateVoiceKickRequest {
            target_user_id: None,
            reason: Some("reason".to_string()),
            channel_slug: Some("voice-room".to_string()),
        });
        assert!(matches!(missing_target, Err(AppError::ValidationError(_))));

        let missing_reason = to_create_voice_kick_input(CreateVoiceKickRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("   ".to_string()),
            channel_slug: Some("voice-room".to_string()),
        });
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));

        let missing_channel = to_create_voice_kick_input(CreateVoiceKickRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("reason".to_string()),
            channel_slug: Some("   ".to_string()),
        });
        assert!(matches!(missing_channel, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn to_create_ban_input_validates_required_fields() {
        let missing_target = to_create_ban_input(CreateBanRequest {
            target_user_id: None,
            reason: Some("reason".to_string()),
            delete_message_window: Some("none".to_string()),
        });
        assert!(matches!(missing_target, Err(AppError::ValidationError(_))));

        let missing_reason = to_create_ban_input(CreateBanRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("   ".to_string()),
            delete_message_window: Some("none".to_string()),
        });
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));

        let missing_window = to_create_ban_input(CreateBanRequest {
            target_user_id: Some("target".to_string()),
            reason: Some("reason".to_string()),
            delete_message_window: Some("  ".to_string()),
        });
        assert!(matches!(missing_window, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn to_create_message_delete_input_validates_required_fields() {
        let missing_message = to_create_message_delete_input(
            CreateMessageDeleteRequest {
                channel_slug: Some("general".to_string()),
                reason: Some("reason".to_string()),
            },
            "   ".to_string(),
        );
        assert!(matches!(missing_message, Err(AppError::ValidationError(_))));

        let missing_channel = to_create_message_delete_input(
            CreateMessageDeleteRequest {
                channel_slug: Some("   ".to_string()),
                reason: Some("reason".to_string()),
            },
            "message-id".to_string(),
        );
        assert!(matches!(missing_channel, Err(AppError::ValidationError(_))));

        let missing_reason = to_create_message_delete_input(
            CreateMessageDeleteRequest {
                channel_slug: Some("general".to_string()),
                reason: Some("   ".to_string()),
            },
            "message-id".to_string(),
        );
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn to_create_report_payload_validates_required_fields() {
        let missing_reason = to_create_report_payload(CreateReportRequest {
            reason: Some("   ".to_string()),
            category: Some("spam".to_string()),
        });
        assert!(matches!(missing_reason, Err(AppError::ValidationError(_))));

        let payload = to_create_report_payload(CreateReportRequest {
            reason: Some(" policy violation ".to_string()),
            category: Some("  harassment ".to_string()),
        })
        .unwrap();
        assert_eq!(payload.0, "policy violation");
        assert_eq!(payload.1, Some("harassment".to_string()));
    }

    #[test]
    fn to_list_user_message_history_input_validates_target_user_id() {
        let missing_target = to_list_user_message_history_input(
            "   ".to_string(),
            ListUserMessageHistoryQuery {
                limit: Some("10".to_string()),
                cursor: None,
                channel_slug: None,
                from: None,
                to: None,
            },
        );
        assert!(matches!(missing_target, Err(AppError::ValidationError(_))));
    }

    #[tokio::test]
    async fn create_mute_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        let response = create_mute(
            State(state),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Json(CreateMuteRequest {
                target_user_id: Some("target-user-id".to_string()),
                reason: Some("cooldown".to_string()),
                duration_seconds: Some(3600),
                is_permanent: Some(false),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["target_user_id"],
            Value::String("target-user-id".to_string())
        );
        assert_eq!(
            payload["data"]["duration_seconds"],
            Value::Number(3600.into())
        );
    }

    #[tokio::test]
    async fn create_kick_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        let response = create_kick(
            State(state.clone()),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Json(CreateKickRequest {
                target_user_id: Some("target-user-id".to_string()),
                reason: Some("serious breach".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["target_user_id"],
            Value::String("target-user-id".to_string())
        );
        assert_eq!(
            payload["data"]["reason"],
            Value::String("serious breach".to_string())
        );
    }

    #[tokio::test]
    async fn create_voice_kick_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        seed_voice_channel(&state).await;
        let response = create_voice_kick(
            State(state),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Json(CreateVoiceKickRequest {
                target_user_id: Some("target-user-id".to_string()),
                reason: Some("voice disruption".to_string()),
                channel_slug: Some("voice-room".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["target_user_id"],
            Value::String("target-user-id".to_string())
        );
        assert_eq!(
            payload["data"]["channel_slug"],
            Value::String("voice-room".to_string())
        );
    }

    #[tokio::test]
    async fn create_ban_and_manage_ban_list_with_data_envelopes() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        let create_response = create_ban(
            State(state.clone()),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Json(CreateBanRequest {
                target_user_id: Some("target-user-id".to_string()),
                reason: Some("serious breach".to_string()),
                delete_message_window: Some("24h".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(create_response.status(), StatusCode::CREATED);

        let create_body = to_bytes(create_response.into_body(), usize::MAX)
            .await
            .unwrap();
        let created: Value = serde_json::from_slice(&create_body).unwrap();
        assert!(created.get("data").is_some());
        assert_eq!(
            created["data"]["target_user_id"],
            Value::String("target-user-id".to_string())
        );
        assert_eq!(
            created["data"]["delete_message_window"],
            Value::String("24h".to_string())
        );
        let ban_id = created["data"]["ban_id"].as_str().unwrap().to_string();

        let list_response = list_bans(
            State(state.clone()),
            mod_user(),
            Path("test-guild".to_string()),
        )
        .await
        .unwrap();
        assert_eq!(list_response.status(), StatusCode::OK);
        let list_body = to_bytes(list_response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Value = serde_json::from_slice(&list_body).unwrap();
        assert_eq!(listed["data"].as_array().unwrap().len(), 1);
        assert_eq!(listed["data"][0]["id"], Value::String(ban_id.clone()));

        let delete_response = delete_ban(
            State(state),
            mod_user(),
            Path(("test-guild".to_string(), ban_id.clone())),
        )
        .await
        .unwrap();
        assert_eq!(delete_response.status(), StatusCode::OK);
        let delete_body = to_bytes(delete_response.into_body(), usize::MAX)
            .await
            .unwrap();
        let removed: Value = serde_json::from_slice(&delete_body).unwrap();
        assert_eq!(removed["data"]["id"], Value::String(ban_id));
    }

    #[tokio::test]
    async fn create_message_delete_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        seed_text_channel_message(&state, "message-delete-1", "target-user-id").await;
        let response = create_message_delete(
            State(state),
            mod_user(),
            Path(("test-guild".to_string(), "message-delete-1".to_string())),
            Ok(Json(CreateMessageDeleteRequest {
                channel_slug: Some("general".to_string()),
                reason: Some("policy violation".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["message_id"],
            Value::String("message-delete-1".to_string())
        );
        assert_eq!(
            payload["data"]["channel_slug"],
            Value::String("general".to_string())
        );
        assert_eq!(
            payload["data"]["reason"],
            Value::String("policy violation".to_string())
        );
    }

    #[tokio::test]
    async fn create_message_report_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        seed_text_channel_message(&state, "message-report-1", "target-user-id").await;
        let response = create_message_report(
            State(state),
            mod_user(),
            Path(("test-guild".to_string(), "message-report-1".to_string())),
            Ok(Json(CreateReportRequest {
                reason: Some("harmful content".to_string()),
                category: Some("harassment".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["target_type"],
            Value::String("message".to_string())
        );
        assert_eq!(
            payload["data"]["target_message_id"],
            Value::String("message-report-1".to_string())
        );
        assert_eq!(
            payload["data"]["status"],
            Value::String("pending".to_string())
        );
    }

    #[tokio::test]
    async fn create_user_report_returns_data_envelope() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        let response = create_user_report(
            State(state),
            mod_user(),
            Path(("test-guild".to_string(), "target-user-id".to_string())),
            Ok(Json(CreateReportRequest {
                reason: Some("suspicious behavior".to_string()),
                category: Some("other".to_string()),
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"]["target_type"],
            Value::String("user".to_string())
        );
        assert_eq!(
            payload["data"]["target_user_id"],
            Value::String("target-user-id".to_string())
        );
        assert_eq!(
            payload["data"]["status"],
            Value::String("pending".to_string())
        );
    }

    #[tokio::test]
    async fn list_moderation_log_returns_data_envelope_with_cursor() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        match &state.pool {
            crate::db::DbPool::Postgres(pool) => {
                sqlx::query(
                    "UPDATE roles
                     SET permissions_bitflag = $1
                     WHERE id = $2",
                )
                .bind(
                    (crate::permissions::MUTE_MEMBERS
                        | crate::permissions::KICK_MEMBERS
                        | crate::permissions::BAN_MEMBERS
                        | crate::permissions::VIEW_MOD_LOG) as i64,
                )
                .bind("role-mod")
                .execute(pool)
                .await
                .unwrap();
            }
            crate::db::DbPool::Sqlite(pool) => {
                sqlx::query(
                    "UPDATE roles
                     SET permissions_bitflag = ?1
                     WHERE id = ?2",
                )
                .bind(
                    (crate::permissions::MUTE_MEMBERS
                        | crate::permissions::KICK_MEMBERS
                        | crate::permissions::BAN_MEMBERS
                        | crate::permissions::VIEW_MOD_LOG) as i64,
                )
                .bind("role-mod")
                .execute(pool)
                .await
                .unwrap();
            }
        }
        crate::permissions::invalidate_guild_permission_cache("guild-id");
        crate::models::moderation::insert_moderation_action(
            &state.pool,
            "moderation-log-entry-1",
            crate::models::moderation::MODERATION_ACTION_TYPE_KICK,
            "guild-id",
            "mod-user-id",
            "target-user-id",
            "serious breach",
            None,
            None,
            false,
            "2026-03-01T00:00:00Z",
            "2026-03-01T00:00:00Z",
        )
        .await
        .unwrap();

        let response = list_moderation_log(
            State(state),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Query(ListModerationLogQuery {
                limit: Some("10".to_string()),
                cursor: None,
                order: Some("desc".to_string()),
                action_type: None,
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(
            payload["data"][0]["action_type"],
            Value::String("kick".to_string())
        );
        assert!(payload.get("cursor").is_some());
    }

    #[tokio::test]
    async fn list_user_message_history_returns_data_envelope_with_cursor() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        seed_text_channel_message(&state, "history-message-1", "target-user-id").await;

        match &state.pool {
            crate::db::DbPool::Postgres(pool) => {
                sqlx::query(
                    "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind("history-message-2")
                .bind("guild-id")
                .bind("text-channel-id")
                .bind("target-user-id")
                .bind("message-2")
                .bind(0_i64)
                .bind("2026-03-01T00:00:01Z")
                .bind("2026-03-01T00:00:01Z")
                .execute(pool)
                .await
                .unwrap();
            }
            crate::db::DbPool::Sqlite(pool) => {
                sqlx::query(
                    "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .bind("history-message-2")
                .bind("guild-id")
                .bind("text-channel-id")
                .bind("target-user-id")
                .bind("message-2")
                .bind(0_i64)
                .bind("2026-03-01T00:00:01Z")
                .bind("2026-03-01T00:00:01Z")
                .execute(pool)
                .await
                .unwrap();
            }
        }

        let response = list_user_message_history(
            State(state),
            mod_user(),
            Path(("test-guild".to_string(), "target-user-id".to_string())),
            Ok(Query(ListUserMessageHistoryQuery {
                limit: Some("1".to_string()),
                cursor: None,
                channel_slug: None,
                from: None,
                to: None,
            })),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload.get("data").is_some());
        assert_eq!(payload["data"].as_array().unwrap().len(), 1);
        assert_eq!(
            payload["data"][0]["channel_slug"],
            Value::String("general".to_string())
        );
        assert_eq!(
            payload["data"][0]["id"],
            Value::String("history-message-2".to_string())
        );
        assert!(payload.get("cursor").is_some());
    }

    #[tokio::test]
    async fn list_moderation_log_rejects_invalid_query_parameters() {
        let state = test_state().await;
        seed_guild_fixture(&state).await;
        let err = list_moderation_log(
            State(state),
            mod_user(),
            Path("test-guild".to_string()),
            Ok(Query(ListModerationLogQuery {
                limit: Some("10".to_string()),
                cursor: None,
                order: Some("invalid".to_string()),
                action_type: None,
            })),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::ValidationError(_)));
    }
}
