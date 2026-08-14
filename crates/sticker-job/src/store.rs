use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use sticker_core::{ItemState, StickerId};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JobError {
    #[error("job database operation failed")]
    Database(#[from] rusqlite::Error),
    #[error("migration item changed concurrently")]
    ConcurrentStateChange,
    #[error("migration item was not found")]
    NotFound,
    #[error("migration item data is invalid")]
    InvalidData,
    #[error("migration item transition is invalid")]
    InvalidTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItem {
    pub id: StickerId,
    pub source_sha256: String,
    pub staged_path: String,
    pub state: ItemState,
    pub import_attempts: u32,
    pub before_snapshot_path: Option<String>,
    pub before_snapshot_json: Option<Vec<u8>>,
    pub before_snapshot_sha256: Option<String>,
    pub before_snapshot_len: Option<usize>,
    pub verify_outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub source_sha256: String,
    pub staged_path: String,
}

pub struct JobStore {
    connection: Connection,
}

const MIGRATION_ITEM_SCHEMA: &str = "CREATE TABLE migration_item (
           id TEXT PRIMARY KEY,
           source_sha256 TEXT NOT NULL CHECK(length(source_sha256) > 0),
           staged_path TEXT NOT NULL CHECK(length(staged_path) > 0),
           state TEXT NOT NULL CHECK(state IN ('Queued','Importing','Verifying','Verified','Unverified','Failed')),
           import_attempts INTEGER NOT NULL DEFAULT 0 CHECK(import_attempts >= 0),
           before_snapshot_path TEXT,
           before_snapshot_json BLOB,
           before_snapshot_sha256 TEXT,
           before_snapshot_len INTEGER CHECK(before_snapshot_len >= 0),
           verify_outcome TEXT,
           updated_at_unix_ms INTEGER NOT NULL,
           CHECK((state = 'Queued' AND import_attempts = 0
                                  AND before_snapshot_path IS NULL
                                  AND before_snapshot_json IS NULL
                                  AND before_snapshot_sha256 IS NULL
                                  AND before_snapshot_len IS NULL
                                  AND verify_outcome IS NULL)
              OR (state IN ('Importing','Verifying') AND import_attempts > 0
                                  AND before_snapshot_path IS NOT NULL
                                  AND before_snapshot_json IS NOT NULL
                                  AND length(before_snapshot_json) = before_snapshot_len
                                  AND length(before_snapshot_sha256) = 64
                                  AND verify_outcome IS NULL)
              OR (state IN ('Verified','Unverified','Failed') AND import_attempts > 0
                                  AND before_snapshot_path IS NOT NULL
                                  AND before_snapshot_json IS NOT NULL
                                  AND length(before_snapshot_json) = before_snapshot_len
                                  AND length(before_snapshot_sha256) = 64
                                  AND verify_outcome IS NOT NULL))
         )";
const IDEMPOTENCY_INDEX_SCHEMA: &str = "CREATE UNIQUE INDEX migration_item_idempotency
         ON migration_item(source_sha256, staged_path)";
const JOB_META_SCHEMA: &str = "CREATE TABLE job_meta (
           id INTEGER PRIMARY KEY CHECK(id = 1),
           schema_version INTEGER NOT NULL,
           initialized INTEGER NOT NULL CHECK(initialized = 1),
           expected_count INTEGER NOT NULL CHECK(expected_count > 0)
         )";

impl JobStore {
    pub fn initialize(path: &Path, items: &[NewItem]) -> Result<Self, JobError> {
        Self::initialize_with_after_publish(path, items, || {})
    }

    fn initialize_with_after_publish(
        path: &Path,
        items: &[NewItem],
        after_publish: impl FnOnce(),
    ) -> Result<Self, JobError> {
        if items.is_empty() {
            return Err(JobError::InvalidData);
        }
        let requested_parent = path.parent().ok_or(JobError::InvalidData)?;
        let file_name = path.file_name().ok_or(JobError::InvalidData)?;
        fs::create_dir_all(requested_parent).map_err(|_| JobError::InvalidData)?;
        let parent = requested_parent
            .canonicalize()
            .map_err(|_| JobError::InvalidData)?;
        let path = parent.join(file_name);
        if fs::symlink_metadata(&path).is_ok() {
            return Err(JobError::InvalidData);
        }
        let temporary = parent.join(format!(".job-{}.sqlite3.tmp", StickerId::new()));
        let result = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let temporary_file = options
                .open(&temporary)
                .map_err(|_| JobError::InvalidData)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                temporary_file
                    .set_permissions(fs::Permissions::from_mode(0o600))
                    .map_err(|_| JobError::InvalidData)?;
            }
            drop(temporary_file);
            let connection = Connection::open(&temporary)?;
            connection.busy_timeout(Duration::from_secs(5))?;
            connection.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=FULL;")?;
            let transaction = connection.unchecked_transaction()?;
            create_schema(&transaction)?;
            for item in items {
                if item.source_sha256.trim().is_empty() || item.staged_path.trim().is_empty() {
                    return Err(JobError::InvalidData);
                }
                transaction.execute(
                    "INSERT INTO migration_item
                     (id, source_sha256, staged_path, state, updated_at_unix_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        StickerId::new().to_string(),
                        item.source_sha256,
                        item.staged_path,
                        ItemState::Queued.as_str(),
                        now_ms()?
                    ],
                )?;
            }
            transaction.execute(
                "INSERT INTO job_meta (id, schema_version, initialized, expected_count)
                 VALUES (1, 2, 1, ?1)",
                [i64::try_from(items.len()).map_err(|_| JobError::InvalidData)?],
            )?;
            transaction.commit()?;
            connection.execute_batch("PRAGMA wal_checkpoint(FULL);")?;
            drop(connection);
            fs::File::open(&temporary)
                .and_then(|file| file.sync_all())
                .map_err(|_| JobError::InvalidData)?;
            publish_database_no_replace(&temporary, &path)?;
            after_publish();
            fs::File::open(parent)
                .and_then(|file| file.sync_all())
                .map_err(|_| JobError::InvalidData)?;
            validate_private_database(&path)?;
            Self::open_existing(&path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    pub fn open_existing(path: &Path) -> Result<Self, JobError> {
        let path = normalize_existing_path(path)?;
        let identity = validate_private_database(&path)?;
        let connection = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        if identity != validate_private_database(&path)? {
            return Err(JobError::InvalidData);
        }
        connection.busy_timeout(Duration::from_secs(5))?;
        validate_schema(&connection)?;
        Ok(Self { connection })
    }

    pub fn open_read_only(path: &Path) -> Result<Self, JobError> {
        let path = normalize_existing_path(path)?;
        let identity = validate_private_database(&path)?;
        let connection = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        if identity != validate_private_database(&path)? {
            return Err(JobError::InvalidData);
        }
        validate_schema(&connection)?;
        Ok(Self { connection })
    }

    pub(crate) fn mark_import_finished(&self, id: StickerId) -> Result<(), JobError> {
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, updated_at_unix_ms = ?2
             WHERE id = ?3 AND state = ?4",
            params![
                ItemState::Verifying.as_str(),
                now_ms()?,
                id.to_string(),
                ItemState::Importing.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn mark_import_started(
        &self,
        id: StickerId,
        before_snapshot_path: &str,
        before_snapshot_json: &[u8],
    ) -> Result<(), JobError> {
        if before_snapshot_path.trim().is_empty() || before_snapshot_json.is_empty() {
            return Err(JobError::InvalidData);
        }
        let before_snapshot_len =
            i64::try_from(before_snapshot_json.len()).map_err(|_| JobError::InvalidData)?;
        let before_snapshot_sha256 = sha256(before_snapshot_json);
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item
             SET state = ?1, before_snapshot_path = ?2, before_snapshot_json = ?3,
                 before_snapshot_sha256 = ?4, before_snapshot_len = ?5,
                 import_attempts = import_attempts + 1, updated_at_unix_ms = ?6
             WHERE id = ?7 AND state = ?8",
            params![
                ItemState::Importing.as_str(),
                before_snapshot_path,
                before_snapshot_json,
                before_snapshot_sha256,
                before_snapshot_len,
                now_ms()?,
                id.to_string(),
                ItemState::Queued.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn recover_item(&self, id: StickerId) -> Result<StoredItem, JobError> {
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, updated_at_unix_ms = ?2
             WHERE id = ?3 AND state = ?4 AND before_snapshot_path IS NOT NULL",
            params![
                ItemState::Verifying.as_str(),
                now_ms()?,
                id.to_string(),
                ItemState::Importing.as_str()
            ],
        )?;
        require_one(changed)?;
        let item = query_item(&transaction, id)?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn get_item(&self, id: StickerId) -> Result<StoredItem, JobError> {
        query_item(&self.connection, id)
    }

    pub fn pending_items(&self) -> Result<Vec<StoredItem>, JobError> {
        let mut statement = self.connection.prepare(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, before_snapshot_json,
                    before_snapshot_sha256, before_snapshot_len, verify_outcome
             FROM migration_item
             WHERE state IN (?1, ?2, ?3)
             ORDER BY rowid",
        )?;
        let rows = statement.query_map(
            params![
                ItemState::Queued.as_str(),
                ItemState::Importing.as_str(),
                ItemState::Verifying.as_str()
            ],
            row_to_item,
        )?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn all_items(&self) -> Result<Vec<StoredItem>, JobError> {
        let mut statement = self.connection.prepare(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, before_snapshot_json,
                    before_snapshot_sha256, before_snapshot_len, verify_outcome
             FROM migration_item ORDER BY rowid",
        )?;
        let rows = statement.query_map([], row_to_item)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub(crate) fn finish_verification(
        &self,
        id: StickerId,
        target: ItemState,
        outcome: &str,
    ) -> Result<(), JobError> {
        ItemState::Verifying
            .next(target)
            .map_err(|_| JobError::InvalidTransition)?;
        let transaction = self.connection.unchecked_transaction()?;
        let changed = transaction.execute(
            "UPDATE migration_item SET state = ?1, verify_outcome = ?2,
             updated_at_unix_ms = ?3 WHERE id = ?4 AND state = ?5",
            params![
                target.as_str(),
                outcome,
                now_ms()?,
                id.to_string(),
                ItemState::Verifying.as_str()
            ],
        )?;
        require_one(changed)?;
        transaction.commit()?;
        Ok(())
    }
}

fn publish_database_no_replace(source: &Path, destination: &Path) -> Result<(), JobError> {
    #[cfg(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    ))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)
            .map_err(|_| JobError::InvalidData)
    }
    #[cfg(not(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    )))]
    {
        let _ = (source, destination);
        Err(JobError::InvalidData)
    }
}

fn validate_private_database(path: &Path) -> Result<same_file::Handle, JobError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| JobError::InvalidData)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(JobError::InvalidData);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.nlink() != 1 || metadata.permissions().mode() & 0o777 != 0o600 {
            return Err(JobError::InvalidData);
        }
    }
    same_file::Handle::from_path(path).map_err(|_| JobError::InvalidData)
}

fn normalize_existing_path(path: &Path) -> Result<std::path::PathBuf, JobError> {
    let parent = path.parent().ok_or(JobError::InvalidData)?;
    let file_name = path.file_name().ok_or(JobError::InvalidData)?;
    Ok(parent
        .canonicalize()
        .map_err(|_| JobError::InvalidData)?
        .join(file_name))
}

fn validate_schema(connection: &Connection) -> Result<(), JobError> {
    let transaction = connection.unchecked_transaction()?;
    let integrity: String = transaction.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(JobError::InvalidData);
    }
    let mut statement = transaction.prepare(
        "SELECT type, name, tbl_name, sql
         FROM sqlite_schema
         WHERE name NOT LIKE 'sqlite_%'
         ORDER BY type, name",
    )?;
    let actual_schema = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let expected_schema = vec![
        (
            "index".to_owned(),
            "migration_item_idempotency".to_owned(),
            "migration_item".to_owned(),
            IDEMPOTENCY_INDEX_SCHEMA.to_owned(),
        ),
        (
            "table".to_owned(),
            "job_meta".to_owned(),
            "job_meta".to_owned(),
            JOB_META_SCHEMA.to_owned(),
        ),
        (
            "table".to_owned(),
            "migration_item".to_owned(),
            "migration_item".to_owned(),
            MIGRATION_ITEM_SCHEMA.to_owned(),
        ),
    ];
    if actual_schema != expected_schema {
        return Err(JobError::InvalidData);
    }
    let (version, initialized, expected): (i64, i64, i64) = transaction.query_row(
        "SELECT schema_version, initialized, expected_count FROM job_meta WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let meta_rows: i64 =
        transaction.query_row("SELECT COUNT(*) FROM job_meta", [], |row| row.get(0))?;
    let actual: i64 =
        transaction.query_row("SELECT COUNT(*) FROM migration_item", [], |row| row.get(0))?;
    if meta_rows == 1 && version == 2 && initialized == 1 && expected > 0 && expected == actual {
        transaction.commit()?;
        Ok(())
    } else {
        Err(JobError::InvalidData)
    }
}

fn create_schema(connection: &Connection) -> Result<(), JobError> {
    connection.execute(MIGRATION_ITEM_SCHEMA, [])?;
    connection.execute(IDEMPOTENCY_INDEX_SCHEMA, [])?;
    connection.execute(JOB_META_SCHEMA, [])?;
    Ok(())
}

fn require_one(changed: usize) -> Result<(), JobError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(JobError::ConcurrentStateChange)
    }
}

fn now_ms() -> Result<i64, JobError> {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| JobError::InvalidData)?
        .as_millis();
    i64::try_from(value).map_err(|_| JobError::InvalidData)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::MetadataExt,
        panic::{AssertUnwindSafe, catch_unwind},
    };

    #[test]
    fn crash_immediately_after_no_replace_publish_leaves_a_resumable_single_link_database() {
        let temp = tempfile::tempdir().unwrap();
        let db = temp.path().join("crash-after-publish.sqlite3");
        let crash = catch_unwind(AssertUnwindSafe(|| {
            JobStore::initialize_with_after_publish(
                &db,
                &[NewItem {
                    source_sha256: "source".into(),
                    staged_path: "/staged.png".into(),
                }],
                || panic!("simulated crash after publication"),
            )
            .unwrap();
        }));
        assert!(crash.is_err());
        assert_eq!(fs::symlink_metadata(&db).unwrap().nlink(), 1);
        assert_eq!(
            JobStore::open_existing(&db)
                .unwrap()
                .all_items()
                .unwrap()
                .len(),
            1
        );
    }
}

type RawItem = (
    String,
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<Vec<u8>>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawItem> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

impl TryFrom<RawItem> for StoredItem {
    type Error = JobError;
    fn try_from(raw: RawItem) -> Result<Self, Self::Error> {
        let item = Self {
            id: StickerId::parse(&raw.0).map_err(|_| JobError::InvalidData)?,
            source_sha256: raw.1,
            staged_path: raw.2,
            state: ItemState::parse(&raw.3).map_err(|_| JobError::InvalidData)?,
            import_attempts: u32::try_from(raw.4).map_err(|_| JobError::InvalidData)?,
            before_snapshot_path: raw.5,
            before_snapshot_json: raw.6,
            before_snapshot_sha256: raw.7,
            before_snapshot_len: raw
                .8
                .map(usize::try_from)
                .transpose()
                .map_err(|_| JobError::InvalidData)?,
            verify_outcome: raw.9,
        };
        let evidence_valid = match (
            item.before_snapshot_json.as_deref(),
            item.before_snapshot_sha256.as_deref(),
            item.before_snapshot_len,
        ) {
            (None, None, None) => true,
            (Some(json), Some(digest), Some(length)) => {
                !json.is_empty() && json.len() == length && sha256(json) == digest
            }
            _ => false,
        };
        let valid = match item.state {
            ItemState::Queued => {
                evidence_valid
                    && item.import_attempts == 0
                    && item.before_snapshot_path.is_none()
                    && item.before_snapshot_json.is_none()
                    && item.verify_outcome.is_none()
            }
            ItemState::Importing | ItemState::Verifying => {
                evidence_valid
                    && item.import_attempts > 0
                    && item.before_snapshot_path.is_some()
                    && item.before_snapshot_json.is_some()
                    && item.verify_outcome.is_none()
            }
            ItemState::Verified | ItemState::Unverified | ItemState::Failed => {
                evidence_valid
                    && item.import_attempts > 0
                    && item.before_snapshot_path.is_some()
                    && item.before_snapshot_json.is_some()
                    && item.verify_outcome.is_some()
            }
            // Discovery/selection/normalization and Skipped belong to preflight;
            // schema version 2 freezes only executable migration work.
            _ => false,
        };
        valid.then_some(item).ok_or(JobError::InvalidData)
    }
}

fn query_item(connection: &Connection, id: StickerId) -> Result<StoredItem, JobError> {
    let raw = connection
        .query_row(
            "SELECT id, source_sha256, staged_path, state, import_attempts,
                    before_snapshot_path, before_snapshot_json,
                    before_snapshot_sha256, before_snapshot_len, verify_outcome
             FROM migration_item WHERE id = ?1",
            [id.to_string()],
            row_to_item,
        )
        .optional()?
        .ok_or(JobError::NotFound)?;
    raw.try_into()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
