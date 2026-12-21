//! WAL-mode SQLite metadata index stored at `.talos/index.sqlite`.

use std::path::Path;

use rusqlite::{Connection, DatabaseName};

use crate::error::Result;

mod branches;
mod conflicts;
mod derivations;
mod layouts;
mod locks;
mod reflog;
mod refs;
mod retention;
mod schema;
mod snapshots;
mod staging;
mod tags;
mod working_stat;

#[cfg(test)]
mod tests;

pub use branches::BranchUpstream;
pub use derivations::DerivationEdgeRow;
pub use layouts::LayoutIndexRow;
pub use reflog::ReflogEntry;
pub use refs::RefRow;
pub use retention::GcPinKind;
pub use staging::StagingRow;
pub use tags::{TagAnnotation, TagInfo};
pub use working_stat::WorkingStatRow;

pub struct SqliteIndex {
    conn: Connection,
}

impl SqliteIndex {
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            conn: schema::open(path)?,
        })
    }

    pub fn backup_for_workspace(&self, path: &Path) -> Result<()> {
        self.conn.backup(DatabaseName::Main, path, None)?;
        let workspace = Self::open(path)?;
        workspace.conn.execute_batch(
            "BEGIN;
             DELETE FROM staging;
             DELETE FROM working_stat;
             DELETE FROM conflicts;
             DELETE FROM locks;
             DELETE FROM pending_audit_events;
             DELETE FROM reflog;
             DELETE FROM gc_retention;
             DELETE FROM gc_pins;
             DELETE FROM stashes;
             DELETE FROM operations;
             DELETE FROM operation_steps;
             DELETE FROM workspace_commit;
             COMMIT;",
        )?;
        Ok(())
    }
}
