//! `blocks` makes messages drive its join so that a page reads blocks in time
//! order. Joining back to a block by its key must not keep that order: SQLite
//! would then read every message again for each row it joins.
use super::*;
use crate::fixture::writer::{WriterArchive, message_in};
use polylogue_model::{Block, Role, Session, SessionId, SessionKind};
use serde_json::Value;

fn fixture() -> WriterArchive {
    let mut fixture = WriterArchive::new();
    for session in ["claude-code:one", "claude-code:two"] {
        let messages = ["alpha one", "beta two", "alpha three"]
            .into_iter()
            .enumerate()
            .map(|(n, text)| {
                message_in(
                    session,
                    &format!("{session}/{n}"),
                    Role::User,
                    2000 + n as i64,
                    vec![Block::Text {
                        text: format!("{text} {session}"),
                    }],
                )
            })
            .collect();
        fixture.write_session(
            Session::new(SessionId::parse(session).unwrap(), SessionKind::Main),
            messages,
        );
    }
    fixture
}

/// The rows of `text` and the statement that read them.
fn read(fixture: &WriterArchive, text: &str) -> (Vec<Value>, String) {
    let program = compile(text, &opts(&[])).unwrap_or_else(|error| panic!("{text}: {error}"));
    let reads = fixture.reads().unwrap();
    let reader = reads.reader().unwrap();
    let mut rows = reader
        .query_rows(&program)
        .unwrap_or_else(|error| panic!("{text}: {error}"));
    for row in &mut rows {
        crate::query::execute::present(&program, row).unwrap();
    }
    (rows, format!("{program:?}"))
}

#[test]
fn joins_back_to_blocks_by_key_do_not_force_the_message_order() {
    let fixture = fixture();
    let (matching, _) = read(&fixture, r#"blocks where "alpha""#);
    assert_eq!(matching.len(), 4);
    for text in [
        r#"blocks where "alpha" | count"#,
        r#"blocks where "alpha" | where kind:text | count"#,
        r#"blocks where "alpha" | group by session | count"#,
        r#"blocks where "alpha" | agg count(), max(at)"#,
    ] {
        let (rows, program) = read(&fixture, text);
        let total: u64 = rows.iter().map(|row| row["count"].as_u64().unwrap()).sum();
        assert_eq!(total, 4, "{text}: {rows:?}");
        // Only the selection itself is ordered by message; the join back is not.
        assert_eq!(
            program.matches("CROSS JOIN block").count(),
            program.matches("ON b.message_pk = m.pk").count(),
            "{text}: {program}"
        );
        // The step holding the selected rows is evaluated once.
        assert!(
            program.contains("_step1 AS MATERIALIZED ("),
            "{text}: {program}"
        );
    }
    // Reaching blocks from selected sessions must be free to start at the session.
    let (rows, program) = read(&fixture, r#"sessions | blocks where "alpha" | count"#);
    assert_eq!(rows[0]["count"], 4, "{rows:?}");
    assert!(program.contains("JOIN block b2"), "{program}");
    assert!(!program.contains("CROSS JOIN block b2"), "{program}");
    let (rows, _) = read(
        &fixture,
        r#"blocks where "alpha" | first 10 | where kind:text"#,
    );
    assert_eq!(rows.len(), 4);
}
