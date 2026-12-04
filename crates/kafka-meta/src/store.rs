//! The metadata database: one redb file, opened over the file seam.

mod acls;
mod broker_configs;
mod credentials;
mod group_configs;
mod import;
mod lives;
mod offsets;
mod producer_ids;
mod quotas;
mod registry;
mod schemas;
mod shares;
mod together;
mod tokens;
mod topics;
mod txns;
mod zk_offsets;

pub use schemas::Records;
pub use shares::ShareStateWrite;
pub use topics::random_topic_id;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use doze_store::Store;
use kafka_storage::fs::Fs;
use redb::{TableDefinition, WriteTransaction};

use crate::MetaError;
use registry::Shared;

/// Topic name to its record.
pub(super) const TOPICS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("topics");
/// A group's committed offsets: see `offsets.rs` for the key.
pub(super) const OFFSETS: TableDefinition<'static, &[u8], &[u8]> = TableDefinition::new("offsets");
/// What is known of a group's members, for the offsets retention.
pub(super) const GROUP_LIVES: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("group_lives");
/// Named counters.
pub(super) const TXNS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("txns");
/// The broker's dynamic configs: `scope/name` to the value as text.
pub(super) const BROKER_CONFIGS: TableDefinition<'static, &str, &str> =
    TableDefinition::new("broker_configs");

/// The ACLs: the seven fields (the key) to the record. A database made before ACLs existed has no such table, and
/// the reads below take that as none.
pub(super) const ACLS: TableDefinition<'static, &[u8], &[u8]> = TableDefinition::new("acls");

/// The SCRAM credentials: mechanism and user (the key) to the record. Absent from a database made before they could be
/// kept, which the reads take as none and the first write makes.
pub(super) const CREDENTIALS: TableDefinition<'static, &[u8], &[u8]> =
    TableDefinition::new("credentials");

/// The schema registry's records, opaque here (`store/schemas.rs`). Absent from a database made before the registry kept anything, which
/// the reads take as none and the first write makes.
/// The client quotas: the entity (the key) to the values set for it. Absent from a database made before quotas could be kept,
/// which the reads take as none and the first write makes.
pub(super) const QUOTAS: TableDefinition<'static, &[u8], &[u8]> = TableDefinition::new("quotas");

pub(super) const SCHEMAS: TableDefinition<'static, &[u8], &[u8]> = TableDefinition::new("schemas");

/// The share groups' partition states (`store/shares.rs` for the key). Absent from a database made before share groups,
/// which the reads take as none and the first write makes.
pub(super) const SHARE_STATES: TableDefinition<'static, &[u8], &[u8]> =
    TableDefinition::new("share_states");

/// The configs set on groups (`store/group_configs.rs`). Absent from a database made before group configs.
pub(super) const GROUP_CONFIGS: TableDefinition<'static, &[u8], &[u8]> =
    TableDefinition::new("group_configs");

/// The delegation tokens: id to the record. Absent from a database made before tokens, which the reads take as none.
pub(super) const TOKENS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("tokens");

pub(super) const COUNTERS: TableDefinition<'static, &str, u64> = TableDefinition::new("counters");

const FILE: &str = "meta.redb";
/// redb's page cache. Everything the broker asks often is held in memory by the registry, so this only has to
/// carry a write's own pages.
const CACHE_BYTES: usize = 1 << 20;

/// Who could read the database file when it was opened. It holds the SCRAM salts and keys, from which a password can
/// be guessed offline, so it is made for its owner alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileMode {
    /// Owner only: as it was made, or already.
    Private,
    /// Group or others could read it (an earlier build made it so): narrowed to owner only now.
    Narrowed,
    /// Group or others can read it and it could not be narrowed (it is not ours, say).
    Wide,
}

/// The broker's metadata. Reads are served from memory; a write is durable (flushed) before it returns, and
/// a crash at any point leaves it done or not done, never half. Writes are one at a time, except that offset commits and
/// share-partition states that arrive together share one transaction and one flush (`store/together.rs`).
#[derive(Debug)]
pub struct MetaStore {
    db: Store,
    /// Who could read the file at open.
    file_mode: FileMode,
    /// What the topics are, in memory, changed only by a write that has committed.
    shared: Shared,
    /// Held for the whole of a topic change, from the checks to the registry update, so that two changes
    /// cannot both pass their checks.
    write: Mutex<()>,
    ids: Mutex<producer_ids::Block>,
    /// The writes waiting to share the next flush.
    together: together::Together,
}

impl MetaStore {
    /// Opens the database in `dir`, making it if the directory has none.
    ///
    /// The database is made under another name and moved into place once it is whole and flushed, so a
    /// crash while it is being made leaves no file that redb would have to make sense of.
    ///
    /// # Errors
    /// A file system or database failure, or a topic record this version cannot read.
    pub fn open<F: Fs>(fs: &F, dir: &Path) -> Result<Self, MetaError> {
        let db = Store::open(fs, dir, FILE, CACHE_BYTES, |txn| {
            txn.open_table(TOPICS)?;
            txn.open_table(COUNTERS)?;
            txn.open_table(OFFSETS)?;
            txn.open_table(GROUP_LIVES)?;
            txn.open_table(TXNS)?;
            txn.open_table(BROKER_CONFIGS)?;
            txn.open_table(ACLS)?;
            txn.open_table(CREDENTIALS)?;
            txn.open_table(QUOTAS)?;
            Ok(())
        })?;
        // A database an earlier build made open to others is closed to them now; one that cannot be is reported.
        let file_mode = match fs.restrict_to_owner(&dir.join(FILE)) {
            Ok(false) => FileMode::Private,
            Ok(true) => FileMode::Narrowed,
            Err(_) => FileMode::Wide,
        };
        let shared = Shared::load(&db)?;
        Ok(Self {
            db,
            file_mode,
            shared,
            write: Mutex::new(()),
            ids: Mutex::new(producer_ids::Block::default()),
            together: together::Together::default(),
        })
    }

    /// Who could read the database file when it was opened.
    #[must_use]
    pub fn file_mode(&self) -> FileMode {
        self.file_mode
    }

    /// Closes the database, flushing it once more. (Dropping the store closes it too, but cannot say if that
    /// failed; the commits themselves were flushed when they were made, so a failure here costs only a
    /// longer start next time.)
    ///
    /// # Errors
    /// A failed flush.
    pub fn close(self) -> Result<(), MetaError> {
        Ok(self.db.close()?)
    }

    pub(super) fn begin(&self) -> Result<WriteTransaction, MetaError> {
        // Flushed at commit, whatever the library's default says.
        Ok(self.db.begin()?)
    }
}

/// A lock held for a short step; one that a panicking thread poisoned is still taken (the data under it is
/// only ever changed after the step that could panic).
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
