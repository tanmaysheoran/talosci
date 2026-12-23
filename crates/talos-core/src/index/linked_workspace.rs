use super::*;

const TABLES: [&str; 6] = [
    "staging",
    "working_stat",
    "conflicts",
    "workspace_commit",
    "operations",
    "operation_steps",
];

impl SqliteIndex {
    pub(crate) fn use_worktree(&mut self, id: i64) {
        self.worktree_id = id;
    }

    pub(crate) fn workspace_id(&self) -> i64 {
        self.worktree_id
    }

    pub(crate) fn local_sql(&self, sql: &str) -> String {
        if self.worktree_id == 0 {
            return sql.replace(['{', '}'], "");
        }
        let mut output = sql.to_owned();
        for table in TABLES {
            output = output.replace(
                &format!("{{{table}}}"),
                &format!("{table}_wt{}", self.worktree_id),
            );
        }
        output
    }

    pub(crate) fn worktree_rows(&self) -> Result<Vec<(i64, String)>> {
        let mut statement = self
            .conn
            .prepare("SELECT id, root FROM linked_worktrees ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn register_worktree(&self, root: &str) -> Result<i64> {
        self.conn
            .execute("INSERT INTO linked_worktrees(root) VALUES(?)", [root])?;
        let id = self.conn.last_insert_rowid();
        for table in TABLES {
            let statement: String = self.conn.query_row(
                "SELECT sql FROM sqlite_schema WHERE name=?",
                [table],
                |row| row.get(0),
            )?;
            self.conn
                .execute_batch(&statement.replacen(table, &format!("{table}_wt{id}"), 1))?;
        }
        Ok(id)
    }

    pub(crate) fn unregister_worktree(&self) -> Result<()> {
        debug_assert!(self.worktree_id > 0);
        self.conn.execute(
            "DELETE FROM mesh_operations WHERE workspace_id=?",
            [self.worktree_id],
        )?;
        self.conn.execute(
            "DELETE FROM linked_worktrees WHERE id=?",
            [self.worktree_id],
        )?;
        for table in TABLES {
            self.conn
                .execute_batch(&format!("DROP TABLE {table}_wt{}", self.worktree_id))?;
        }
        Ok(())
    }

    pub(crate) fn head_reflog_reference(&self) -> String {
        match self.worktree_id {
            0 => "HEAD".into(),
            id => format!("worktree/{id}/HEAD"),
        }
    }
}
