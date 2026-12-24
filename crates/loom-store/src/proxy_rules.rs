use loom_core::capture::ProxyRule;
use rusqlite::{Connection, params};

use crate::error::DbError;
use crate::vault::{Place, Sealer};

/// The rules in their order. One that can't be read is left out, and stays
/// stored until the rules are next changed.
fn place(id: &str) -> Place<'_> {
    Place::new("proxy_rules", id, "rule_json")
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<ProxyRule>, DbError> {
    let mut stmt =
        conn.prepare("SELECT id, enabled, rule_json FROM proxy_rules ORDER BY position")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, bool>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let sealer = Sealer::for_connection(conn);
    let mut rules = Vec::new();
    for row in rows {
        let (id, enabled, json) = row?;
        let json = match sealer.open_text(place(&id), &json) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("loom: proxy rule {id} can't be opened: {error}");
                continue;
            }
        };
        match serde_json::from_str::<ProxyRule>(&json) {
            Ok(rule) => rules.push(ProxyRule { enabled, ..rule }),
            Err(error) => eprintln!("loom: proxy rule {id} can't be read: {error}"),
        }
    }
    Ok(rules)
}

pub(crate) fn replace(conn: &Connection, rules: &[ProxyRule]) -> Result<(), DbError> {
    let sealer = Sealer::for_connection(conn);
    conn.execute("DELETE FROM proxy_rules", [])?;
    let mut insert = conn.prepare(
        "INSERT INTO proxy_rules (id, position, enabled, rule_json) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (position, rule) in (0_i64..).zip(rules) {
        let json = sealer.json(place(&rule.id), rule)?;
        insert.execute(params![rule.id, position, rule.enabled, json])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use loom_core::capture::{CallMatch, MessageSide, RuleAction};

    use super::*;

    fn rule(id: &str, enabled: bool) -> ProxyRule {
        ProxyRule {
            id: id.into(),
            enabled,
            calls: CallMatch {
                hosts: "a.test".into(),
                ..CallMatch::default()
            },
            action: RuleAction::SetHeader {
                side: MessageSide::Request,
                name: "Authorization".into(),
                value: "Bearer t".into(),
            },
        }
    }

    #[test]
    fn rules_keep_their_order_and_state() {
        let conn = crate::schema::open_in_memory().unwrap();
        let rules = [rule("z", true), rule("a", false)];
        replace(&conn, &rules).unwrap();
        assert_eq!(all(&conn).unwrap(), rules);
        conn.execute(
            "UPDATE proxy_rules SET rule_json = '{\"kind\":\"later\"}' WHERE id = 'z'",
            [],
        )
        .unwrap();
        assert_eq!(all(&conn).unwrap(), rules[1..]);
        replace(&conn, &[]).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }
}
