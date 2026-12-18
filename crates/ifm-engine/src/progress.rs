//! Read-only transaction progress snapshot helpers.

use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::util::AppError;

/// Lightweight read-only progress snapshot for a transaction (no filesystem checks).
pub fn tx_progress(conn: &Connection, tx_id: &str) -> Result<Value, AppError> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT plan_id, state FROM transactions WHERE id=?1",
            params![tx_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((plan_id, state)) = row else {
        return Err(AppError::not_found(format!(
            "transaction not found: {tx_id}"
        )));
    };
    let mut stmt = conn.prepare(
        "SELECT seq, state, op_type, src_path, dst_path FROM transaction_operations WHERE tx_id=?1 ORDER BY seq",
    )?;
    let operations: Vec<Value> = stmt
        .query_map(params![tx_id], |r| {
            Ok(json!({
                "seq": r.get::<_, i64>(0)?,
                "state": r.get::<_, String>(1)?,
                "op_type": r.get::<_, String>(2)?,
                "src_path": r.get::<_, String>(3)?,
                "dst_path": r.get::<_, String>(4)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "tx_id": tx_id,
        "plan_id": plan_id,
        "state": state,
        "operations": operations
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_progress_reads_journal_without_filesystem_stats() {
        let conn = ifm_store::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute(
            "INSERT INTO transactions(id, plan_id, plan_hash, state, started_at, operator) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                "tx_test",
                "plan_test",
                "plan-hash",
                "COMMITTED",
                "2026-12-18T00:00:00Z",
                "test"
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transaction_operations(tx_id, seq, op_type, src_path, dst_path, size_bytes, state, attempts) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                "tx_test",
                1,
                "MOVE_SAME_VOLUME",
                r"C:\in\a.txt",
                r"C:\out\a.txt",
                3,
                "VERIFIED",
                1
            ],
        )
        .unwrap();

        let progress = tx_progress(&conn, "tx_test").unwrap();
        assert_eq!(progress["tx_id"], "tx_test");
        assert_eq!(progress["plan_id"], "plan_test");
        assert_eq!(progress["state"], "COMMITTED");
        let ops = progress["operations"].as_array().unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0]["seq"], 1);
        assert_eq!(ops[0]["state"], "VERIFIED");
        assert_eq!(ops[0]["op_type"], "MOVE_SAME_VOLUME");
        assert_eq!(ops[0]["src_path"], r"C:\in\a.txt");
        assert_eq!(ops[0]["dst_path"], r"C:\out\a.txt");
        assert!(ops[0].get("src_exists").is_none());
        assert!(ops[0].get("dst_exists").is_none());
        assert!(tx_progress(&conn, "tx_missing").is_err());
    }
}
