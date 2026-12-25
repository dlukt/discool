use discool_server::{config::DatabaseConfig, db};

#[tokio::test]
async fn pool_connects_to_sqlite_in_memory() {
    let cfg = DatabaseConfig {
        url: "sqlite::memory:".to_string(),
        max_connections: 5,
    };

    let pool = db::init_pool(&cfg).await.unwrap();
    match &pool {
        db::DbPool::Postgres(pool) => {
            sqlx::query("SELECT 1").execute(pool).await.unwrap();
        }
        db::DbPool::Sqlite(pool) => {
            sqlx::query("SELECT 1").execute(pool).await.unwrap();
        }
    }
}

#[tokio::test]
async fn migrations_run_on_sqlite_in_memory() {
    let cfg = DatabaseConfig {
        url: "sqlite::memory:".to_string(),
        max_connections: 5,
    };

    let pool = db::init_pool(&cfg).await.unwrap();
    db::run_migrations(&pool).await.unwrap();

    let value: String = match &pool {
        db::DbPool::Postgres(pool) => sqlx::query_scalar(
            "SELECT value FROM schema_metadata WHERE key = 'initialized_at' LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        db::DbPool::Sqlite(pool) => sqlx::query_scalar(
            "SELECT value FROM schema_metadata WHERE key = 'initialized_at' LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .unwrap(),
    };
    assert!(!value.is_empty());
}

#[tokio::test]
async fn message_content_migration_unescapes_exactly_one_layer() {
    const UNESCAPE_MIGRATION_VERSION: i64 = 34;

    let cfg = DatabaseConfig {
        url: "sqlite::memory:".to_string(),
        max_connections: 1,
    };
    let pool = db::init_pool(&cfg).await.unwrap();
    db::run_migrations(&pool).await.unwrap();
    let db::DbPool::Sqlite(sqlite) = &pool else {
        panic!("expected a SQLite pool");
    };

    sqlx::raw_sql(
        "INSERT INTO users (id, did_key, public_key_multibase, username, created_at, updated_at)
         VALUES ('u1', 'did:key:1', 'z1', 'alice', 't0', 't0'),
                ('u2', 'did:key:2', 'z2', 'bob', 't0', 't0');
         INSERT INTO guilds (id, slug, name, owner_id, created_at, updated_at)
         VALUES ('g1', 'guild', 'Guild', 'u1', 't0', 't0');
         INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
         VALUES ('c1', 'g1', 'general', 'general', 'text', 0, 't0', 't0');
         INSERT INTO dm_channels (id, slug, user_low_id, user_high_id, created_at, updated_at)
         VALUES ('d1', 'dm', 'u1', 'u2', 't0', 't0');",
    )
    .execute(sqlite)
    .await
    .unwrap();

    // (stored by the old server, what the author typed)
    let cases = [
        (
            "&lt;b&gt;it&#39;s&lt;/b&gt; &quot;a&quot; &amp; b",
            "<b>it's</b> \"a\" & b",
        ),
        (
            "typed &amp;lt; &amp;amp; &amp;#39;",
            "typed &lt; &amp; &#39;",
        ),
        ("edited twice &amp;amp;lt;", "edited twice &amp;lt;"),
        ("plain text; 100%", "plain text; 100%"),
        ("", ""),
    ];
    for (index, (stored, _)) in cases.iter().enumerate() {
        sqlx::query(
            "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, created_at, updated_at)
             VALUES (?1, 'g1', 'c1', 'u1', ?2, 't0', 't0')",
        )
        .bind(format!("m{index}"))
        .bind(*stored)
        .execute(sqlite)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO dm_messages (id, dm_channel_id, author_user_id, content, created_at, updated_at)
             VALUES (?1, 'd1', 'u1', ?2, 't0', 't0')",
        )
        .bind(format!("m{index}"))
        .bind(*stored)
        .execute(sqlite)
        .await
        .unwrap();
    }

    // Forget the migration so that it runs again, now against existing rows.
    let forgotten = sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?1")
        .bind(UNESCAPE_MIGRATION_VERSION)
        .execute(sqlite)
        .await
        .unwrap();
    assert_eq!(forgotten.rows_affected(), 1);
    db::run_migrations(&pool).await.unwrap();

    for query in [
        "SELECT content, updated_at FROM messages ORDER BY id",
        "SELECT content, updated_at FROM dm_messages ORDER BY id",
    ] {
        let rows = sqlx::query_as::<_, (String, String)>(query)
            .fetch_all(sqlite)
            .await
            .unwrap();
        // An unchanged `updated_at` keeps migrated rows from showing as edited.
        let expected = cases.map(|(_, typed)| (typed.to_string(), "t0".to_string()));
        assert_eq!(rows, expected, "{query}");
    }
}
