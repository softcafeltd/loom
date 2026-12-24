use std::collections::BTreeSet;

use loom_core::review::Review;
use rusqlite::{Connection, params};

use crate::error::DbError;

pub(crate) fn all(conn: &Connection) -> Result<Vec<Review>, DbError> {
    let mut statement = conn.prepare(
        "SELECT owner_id, has_new_scripts, new_hosts FROM collection_reviews ORDER BY owner_id",
    )?;
    let rows = statement.query_map([], |r| {
        Ok(Review {
            owner_id: r.get(0)?,
            has_new_scripts: r.get(1)?,
            new_hosts: r
                .get::<_, String>(2)?
                .lines()
                .map(str::to_owned)
                .collect::<BTreeSet<_>>(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn put(conn: &Connection, review: &Review) -> Result<(), DbError> {
    let hosts: Vec<&str> = review.new_hosts.iter().map(String::as_str).collect();
    conn.execute(
        "INSERT INTO collection_reviews (owner_id, has_new_scripts, new_hosts) VALUES (?1, ?2, ?3) \
         ON CONFLICT (owner_id) DO UPDATE SET \
         has_new_scripts = excluded.has_new_scripts, new_hosts = excluded.new_hosts",
        params![review.owner_id, review.has_new_scripts, hosts.join("\n")],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, owner_id: &str) -> Result<(), DbError> {
    conn.execute(
        "DELETE FROM collection_reviews WHERE owner_id = ?1",
        [owner_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use loom_core::domain::collection::Collection;

    use super::*;

    #[test]
    fn a_review_is_kept_until_it_is_done_or_its_collection_goes() {
        let conn = crate::schema::open_in_memory().unwrap();
        let shop = Collection::new("Shop".into());
        crate::collections::upsert(&conn, &shop).unwrap();
        let review = Review {
            owner_id: shop.id.clone(),
            has_new_scripts: true,
            new_hosts: BTreeSet::from(["a.test".to_owned(), "b.test".to_owned()]),
        };
        put(&conn, &review).unwrap();
        crate::collections::upsert(&conn, &shop).unwrap();
        assert_eq!(all(&conn).unwrap(), std::slice::from_ref(&review));

        delete(&conn, &shop.id).unwrap();
        assert!(all(&conn).unwrap().is_empty());

        put(&conn, &review).unwrap();
        crate::collections::delete(&conn, &shop.id).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }
}
