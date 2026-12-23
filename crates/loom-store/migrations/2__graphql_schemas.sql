CREATE TABLE graphql_schemas (
    id            TEXT PRIMARY KEY,
    collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE,
    endpoint      TEXT NOT NULL,
    source        TEXT NOT NULL,
    fetched_at    INTEGER NOT NULL
);
CREATE UNIQUE INDEX graphql_schemas_by_endpoint
    ON graphql_schemas (IFNULL(collection_id, ''), endpoint);
