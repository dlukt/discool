use crate::{AppError, db::DbPool, models::user};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GuildMemberProfile {
    pub user_id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub avatar_color: Option<String>,
    pub avatar_updated_at: Option<String>,
    pub joined_at: String,
}

impl GuildMemberProfile {
    pub fn avatar_url(&self) -> Option<String> {
        user::avatar_url(&self.user_id, self.avatar_updated_at.as_deref())
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserProfile {
    pub user_id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub avatar_color: Option<String>,
    pub avatar_updated_at: Option<String>,
}

impl UserProfile {
    pub fn avatar_url(&self) -> Option<String> {
        user::avatar_url(&self.user_id, self.avatar_updated_at.as_deref())
    }
}

impl From<GuildMemberProfile> for UserProfile {
    fn from(member: GuildMemberProfile) -> Self {
        Self {
            user_id: member.user_id,
            username: member.username,
            display_name: member.display_name,
            avatar_color: member.avatar_color,
            avatar_updated_at: member.avatar_updated_at,
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserGuildMembership {
    pub guild_id: String,
    pub joined_at: String,
    pub joined_via_invite_code: Option<String>,
}

pub async fn insert_guild_member(
    pool: &DbPool,
    guild_id: &str,
    user_id: &str,
    joined_at: &str,
    joined_via_invite_code: Option<&str>,
) -> Result<bool, AppError> {
    let rows = match pool {
        DbPool::Postgres(pool) => sqlx::query(
            "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT DO NOTHING",
        )
        .bind(guild_id)
        .bind(user_id)
        .bind(joined_at)
        .bind(joined_via_invite_code)
        .execute(pool)
        .await
        .map(|result| result.rows_affected()),
        DbPool::Sqlite(pool) => sqlx::query(
            "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO NOTHING",
        )
        .bind(guild_id)
        .bind(user_id)
        .bind(joined_at)
        .bind(joined_via_invite_code)
        .execute(pool)
        .await
        .map(|result| result.rows_affected()),
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(rows == 1)
}

pub async fn remove_guild_member(
    pool: &DbPool,
    guild_id: &str,
    user_id: &str,
) -> Result<u64, AppError> {
    let rows = match pool {
        DbPool::Postgres(pool) => sqlx::query(
            "DELETE FROM guild_members
                 WHERE guild_id = $1 AND user_id = $2",
        )
        .bind(guild_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map(|result| result.rows_affected()),
        DbPool::Sqlite(pool) => sqlx::query(
            "DELETE FROM guild_members
                 WHERE guild_id = ?1 AND user_id = ?2",
        )
        .bind(guild_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map(|result| result.rows_affected()),
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(rows)
}

pub async fn list_guild_user_ids(pool: &DbPool, guild_id: &str) -> Result<Vec<String>, AppError> {
    // Older guilds may not have a membership row for their owner.
    let query = "SELECT user_id FROM guild_members WHERE guild_id = $1
                 UNION SELECT owner_id FROM guilds WHERE id = $1";
    match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_scalar(query)
                .bind(guild_id)
                .fetch_all(pool)
                .await
        }
        DbPool::Sqlite(pool) => {
            sqlx::query_scalar(query)
                .bind(guild_id)
                .fetch_all(pool)
                .await
        }
    }
    .map_err(|err| AppError::Internal(err.to_string()))
}

pub async fn list_guild_member_profiles(
    pool: &DbPool,
    guild_id: &str,
) -> Result<Vec<GuildMemberProfile>, AppError> {
    let members = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_as(
                "SELECT gm.user_id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at,
                        gm.joined_at AS joined_at
                 FROM guild_members gm
                 JOIN users u
                   ON u.id = gm.user_id
                 WHERE gm.guild_id = $1
                 ORDER BY gm.joined_at ASC",
            )
            .bind(guild_id)
            .fetch_all(pool)
            .await
        }
        DbPool::Sqlite(pool) => {
            sqlx::query_as(
                "SELECT gm.user_id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at,
                        gm.joined_at AS joined_at
                 FROM guild_members gm
                 JOIN users u
                   ON u.id = gm.user_id
                 WHERE gm.guild_id = ?1
                 ORDER BY gm.joined_at ASC",
            )
            .bind(guild_id)
            .fetch_all(pool)
            .await
        }
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(members)
}

pub async fn list_guild_memberships_for_user(
    pool: &DbPool,
    user_id: &str,
) -> Result<Vec<UserGuildMembership>, AppError> {
    let memberships = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_as(
                "SELECT guild_id, joined_at, joined_via_invite_code
                 FROM guild_members
                 WHERE user_id = $1
                 ORDER BY joined_at ASC, guild_id ASC",
            )
            .bind(user_id)
            .fetch_all(pool)
            .await
        }
        DbPool::Sqlite(pool) => {
            sqlx::query_as(
                "SELECT guild_id, joined_at, joined_via_invite_code
                 FROM guild_members
                 WHERE user_id = ?1
                 ORDER BY joined_at ASC, guild_id ASC",
            )
            .bind(user_id)
            .fetch_all(pool)
            .await
        }
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(memberships)
}

pub async fn find_guild_member_profile(
    pool: &DbPool,
    guild_id: &str,
    user_id: &str,
) -> Result<Option<GuildMemberProfile>, AppError> {
    let member = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_as(
                "SELECT gm.user_id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at,
                        gm.joined_at AS joined_at
                 FROM guild_members gm
                 JOIN users u
                   ON u.id = gm.user_id
                 WHERE gm.guild_id = $1
                   AND gm.user_id = $2
                 LIMIT 1",
            )
            .bind(guild_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await
        }
        DbPool::Sqlite(pool) => {
            sqlx::query_as(
                "SELECT gm.user_id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at,
                        gm.joined_at AS joined_at
                 FROM guild_members gm
                 JOIN users u
                   ON u.id = gm.user_id
                 WHERE gm.guild_id = ?1
                   AND gm.user_id = ?2
                 LIMIT 1",
            )
            .bind(guild_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await
        }
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(member)
}

pub async fn find_user_profile_by_id(
    pool: &DbPool,
    user_id: &str,
) -> Result<Option<UserProfile>, AppError> {
    let profile = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_as(
                "SELECT u.id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at
                 FROM users u
                 WHERE u.id = $1
                 LIMIT 1",
            )
            .bind(user_id)
            .fetch_optional(pool)
            .await
        }
        DbPool::Sqlite(pool) => {
            sqlx::query_as(
                "SELECT u.id AS user_id,
                        u.username AS username,
                        u.display_name AS display_name,
                        u.avatar_color AS avatar_color,
                        u.avatar_updated_at AS avatar_updated_at
                 FROM users u
                 WHERE u.id = ?1
                 LIMIT 1",
            )
            .bind(user_id)
            .fetch_optional(pool)
            .await
        }
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(profile)
}

/// Whether both users belong to at least one common guild.
///
/// Owners have no `guild_members` row, so ownership is matched separately.
pub async fn users_share_guild(
    pool: &DbPool,
    left_user_id: &str,
    right_user_id: &str,
) -> Result<bool, AppError> {
    let shares_guild = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(
                    SELECT 1
                    FROM (
                        SELECT guild_id FROM guild_members WHERE user_id = $1
                        UNION ALL
                        SELECT id AS guild_id FROM guilds WHERE owner_id = $1
                    ) left_guild
                    JOIN (
                        SELECT guild_id FROM guild_members WHERE user_id = $2
                        UNION ALL
                        SELECT id AS guild_id FROM guilds WHERE owner_id = $2
                    ) right_guild
                      ON right_guild.guild_id = left_guild.guild_id
                )",
            )
            .bind(left_user_id)
            .bind(right_user_id)
            .fetch_one(pool)
            .await
        }
        DbPool::Sqlite(pool) => sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(
                    SELECT 1
                    FROM (
                        SELECT guild_id FROM guild_members WHERE user_id = ?1
                        UNION ALL
                        SELECT id AS guild_id FROM guilds WHERE owner_id = ?1
                    ) left_guild
                    JOIN (
                        SELECT guild_id FROM guild_members WHERE user_id = ?2
                        UNION ALL
                        SELECT id AS guild_id FROM guilds WHERE owner_id = ?2
                    ) right_guild
                      ON right_guild.guild_id = left_guild.guild_id
                )",
        )
        .bind(left_user_id)
        .bind(right_user_id)
        .fetch_one(pool)
        .await
        .map(|value| value != 0),
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(shares_guild)
}

pub async fn is_guild_member(
    pool: &DbPool,
    guild_id: &str,
    user_id: &str,
) -> Result<bool, AppError> {
    let is_member = match pool {
        DbPool::Postgres(pool) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(
                    SELECT 1
                    FROM guild_members
                    WHERE guild_id = $1 AND user_id = $2
                )",
            )
            .bind(guild_id)
            .bind(user_id)
            .fetch_one(pool)
            .await
        }
        DbPool::Sqlite(pool) => sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(
                    SELECT 1
                    FROM guild_members
                    WHERE guild_id = ?1 AND user_id = ?2
                )",
        )
        .bind(guild_id)
        .bind(user_id)
        .fetch_one(pool)
        .await
        .map(|value| value != 0),
    }
    .map_err(|err| AppError::Internal(err.to_string()))?;

    Ok(is_member)
}
