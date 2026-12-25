-- BYTEA stores binary data on PostgreSQL. SQLite preserves bound BLOB values.
CREATE TABLE embed_thumbnail_cache (
    source_url TEXT PRIMARY KEY,
    mime_type TEXT,
    image_bytes BYTEA,
    retry_after BIGINT NOT NULL,
    CHECK ((mime_type IS NULL) = (image_bytes IS NULL))
);
