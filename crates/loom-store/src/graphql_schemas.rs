use loom_core::domain::graphql_schema::GraphqlSchema;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbError, atomically};

pub(crate) fn of(
    conn: &Connection,
    collection_id: Option<&str>,
    endpoint: &str,
) -> Result<Option<GraphqlSchema>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, collection_id, endpoint, source, fetched_at FROM graphql_schemas \
             WHERE IFNULL(collection_id, '') = ?1 AND endpoint = ?2",
            params![collection_id.unwrap_or_default(), endpoint],
            |r| {
                Ok(GraphqlSchema {
                    id: r.get(0)?,
                    collection_id: r.get(1)?,
                    endpoint: r.get(2)?,
                    source: r.get(3)?,
                    fetched_at: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Stores `schema` as the only one of its endpoint.
pub(crate) fn put(conn: &Connection, schema: &GraphqlSchema) -> Result<(), DbError> {
    atomically(conn, || {
        delete(conn, schema.collection_id.as_deref(), &schema.endpoint)?;
        conn.execute(
            "INSERT INTO graphql_schemas (id, collection_id, endpoint, source, fetched_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                schema.id,
                schema.collection_id,
                schema.endpoint,
                schema.source,
                schema.fetched_at
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn delete(
    conn: &Connection,
    collection_id: Option<&str>,
    endpoint: &str,
) -> Result<(), DbError> {
    conn.execute(
        "DELETE FROM graphql_schemas WHERE IFNULL(collection_id, '') = ?1 AND endpoint = ?2",
        params![collection_id.unwrap_or_default(), endpoint],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use loom_core::domain::collection::Collection;

    use super::*;

    const ENDPOINT: &str = "{{base_url}}/graphql";

    fn database() -> Connection {
        let conn = crate::schema::open_in_memory().unwrap();
        let mut collection = Collection::new("Shop".into());
        collection.id = "shop".into();
        crate::collections::insert(&conn, &collection).unwrap();
        conn
    }

    fn schema(collection_id: Option<&str>, source: &str) -> GraphqlSchema {
        GraphqlSchema::new(collection_id.map(str::to_owned), ENDPOINT, source, 7)
    }

    #[test]
    fn a_new_schema_replaces_the_endpoints_old_one() {
        let conn = database();
        for collection_id in [None, Some("shop")] {
            put(&conn, &schema(collection_id, "type Query { old: Int }")).unwrap();
            let newer = schema(collection_id, "type Query { new: Int }");
            put(&conn, &newer).unwrap();
            assert_eq!(of(&conn, collection_id, ENDPOINT).unwrap(), Some(newer));
        }
        let kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM graphql_schemas", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 2, "one for the collection and one for no collection");
    }

    #[test]
    fn a_schema_goes_with_its_collection_or_when_deleted() {
        let conn = database();
        put(&conn, &schema(None, "a")).unwrap();
        put(&conn, &schema(Some("shop"), "b")).unwrap();
        crate::collections::delete(&conn, "shop").unwrap();
        assert_eq!(of(&conn, Some("shop"), ENDPOINT).unwrap(), None);
        assert!(of(&conn, None, ENDPOINT).unwrap().is_some());
        delete(&conn, None, ENDPOINT).unwrap();
        assert_eq!(of(&conn, None, ENDPOINT).unwrap(), None);
    }
}
