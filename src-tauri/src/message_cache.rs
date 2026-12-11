use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;
use uuid::Uuid;
use wilma_core::PrintableMessage;

const SCHEMA_VERSION: i64 = 6;
const MAX_MESSAGE_LIST_BYTES: usize = 2 * 1024 * 1024;
const MAX_CACHED_MESSAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum MessageCacheError {
    #[error("Message cache storage failed: {0}")]
    Io(#[from] io::Error),
    #[error("Message cache database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("The Wilma message list is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The Wilma response did not contain a Messages array.")]
    UnexpectedSchema,
    #[error("The Wilma message-list response exceeded the 2 MiB limit.")]
    ResponseTooLarge,
    #[error("Message cache schema version {0} is newer than this app supports.")]
    UnsupportedSchemaVersion(i64),
    #[error("SQLite returned an invalid row count.")]
    InvalidRowCount,
    #[error("The cached new-message badge count is invalid.")]
    InvalidBadgeCount,
    #[error("The printable message exceeded the local cache size limit.")]
    CachedMessageTooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedMessage {
    id: String,
    sender: Option<String>,
    subject: Option<String>,
    timestamp: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ParsedMessageList {
    messages: Vec<CachedMessage>,
    received: usize,
    skipped: usize,
    invalid_optional_fields: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestSummary {
    pub received: usize,
    pub stored: usize,
    pub skipped: usize,
    pub invalid_optional_fields: usize,
    pub total_cached: u64,
    pub new_messages: usize,
    pub new_since_view: u64,
    pub baseline: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedMessageSearchResult {
    pub id: String,
    pub subject: String,
    pub sender: String,
    pub timestamp: Option<String>,
    pub excerpt: String,
}

pub fn upsert_message_list(
    cache_dir: &Path,
    account_id: Uuid,
    body: &str,
) -> Result<IngestSummary, MessageCacheError> {
    if body.len() > MAX_MESSAGE_LIST_BYTES {
        return Err(MessageCacheError::ResponseTooLarge);
    }

    let parsed = parse_message_list(body)?;
    let mut connection = open_account_database(cache_dir, account_id)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let baseline: bool = transaction.query_row(
        "SELECT value = '0' FROM cache_state WHERE key = 'messages_initialized'",
        [],
        |row| row.get(0),
    )?;
    let mut new_messages = 0;
    for message in &parsed.messages {
        if !baseline
            && !transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1)",
                [&message.id],
                |row| row.get::<_, bool>(0),
            )?
        {
            new_messages += 1;
        }
        transaction.execute(
            "INSERT INTO messages (id, sender, subject, timestamp, is_read)
             VALUES (?1, ?2, ?3, ?4, NULL)
             ON CONFLICT(id) DO UPDATE SET
               sender = excluded.sender,
               subject = excluded.subject,
               timestamp = excluded.timestamp",
            params![
                message.id,
                message.sender,
                message.subject,
                message.timestamp
            ],
        )?;
        update_message_search_index(&transaction, &message.id)?;
    }
    transaction.execute(
        "UPDATE cache_state SET value = '1' WHERE key = 'messages_initialized'",
        [],
    )?;
    let new_since_view = read_badge_count(&transaction)?;
    let new_since_view = new_since_view
        .checked_add(u64::try_from(new_messages).map_err(|_| MessageCacheError::InvalidRowCount)?)
        .ok_or(MessageCacheError::InvalidBadgeCount)?;
    transaction.execute(
        "UPDATE cache_state SET value = ?1 WHERE key = 'messages_new_since_view'",
        [new_since_view.to_string()],
    )?;
    let total_cached = transaction.query_row("SELECT COUNT(*) FROM messages", [], |row| {
        row.get::<_, i64>(0)
    })?;
    transaction.commit()?;
    let total_cached =
        u64::try_from(total_cached).map_err(|_| MessageCacheError::InvalidRowCount)?;

    Ok(IngestSummary {
        received: parsed.received,
        stored: parsed.messages.len(),
        skipped: parsed.skipped,
        invalid_optional_fields: parsed.invalid_optional_fields,
        total_cached,
        new_messages,
        new_since_view,
        baseline,
    })
}

pub fn read_new_since_view_count(
    cache_dir: &Path,
    account_id: Uuid,
) -> Result<u64, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() {
        return Ok(0);
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let count = read_badge_count(&transaction)?;
    transaction.commit()?;
    Ok(count)
}

pub fn clear_new_since_view_count(
    cache_dir: &Path,
    account_id: Uuid,
) -> Result<u64, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() {
        return Ok(0);
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let count = read_badge_count(&transaction)?;
    transaction.execute(
        "UPDATE cache_state SET value = '0' WHERE key = 'messages_new_since_view'",
        [],
    )?;
    transaction.commit()?;
    Ok(count)
}

pub fn read_cached_message(
    cache_dir: &Path,
    account_id: Uuid,
    message_id: u64,
) -> Result<Option<PrintableMessage>, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() {
        return Ok(None);
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let content = connection
        .query_row(
            "SELECT content FROM message_bodies WHERE message_id = ?1",
            [message_id.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    content
        .map(|value| serde_json::from_str(&value).map_err(MessageCacheError::from))
        .transpose()
}

pub fn store_message(
    cache_dir: &Path,
    account_id: Uuid,
    message_id: u64,
    message: &PrintableMessage,
) -> Result<(), MessageCacheError> {
    let content = serde_json::to_string(message)?;
    if content.len() > MAX_CACHED_MESSAGE_BYTES {
        return Err(MessageCacheError::CachedMessageTooLarge);
    }

    let mut connection = open_account_database(cache_dir, account_id)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute(
        "INSERT INTO messages (id) VALUES (?1) ON CONFLICT(id) DO NOTHING",
        [message_id.to_string()],
    )?;
    transaction.execute(
        "INSERT INTO message_bodies (message_id, content) VALUES (?1, ?2)
         ON CONFLICT(message_id) DO UPDATE SET content = excluded.content",
        params![message_id.to_string(), content],
    )?;
    update_message_search_index(&transaction, &message_id.to_string())?;
    transaction.commit()?;
    Ok(())
}

pub fn search_cached_messages(
    cache_dir: &Path,
    account_id: Uuid,
    query: &str,
) -> Result<Vec<CachedMessageSearchResult>, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() {
        return Ok(Vec::new());
    }

    let query = fts_query(query);
    if query.is_empty() {
        return Ok(Vec::new());
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let mut statement = connection.prepare(
        "SELECT messages.id, COALESCE(messages.subject, ''), COALESCE(messages.sender, ''),
                messages.timestamp, snippet(message_search, -1, '', '', ' … ', 24)
         FROM message_search
         JOIN messages ON messages.rowid = message_search.rowid
         WHERE message_search MATCH ?1
         ORDER BY messages.timestamp DESC
         LIMIT 100",
    )?;
    let rows = statement.query_map([query], |row| {
        Ok(CachedMessageSearchResult {
            id: row.get(0)?,
            subject: row.get(1)?,
            sender: row.get(2)?,
            timestamp: row.get(3)?,
            excerpt: row.get(4)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

pub fn read_cached_message_previews(
    cache_dir: &Path,
    account_id: Uuid,
    message_ids: &[u64],
) -> Result<std::collections::HashMap<u64, String>, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() || message_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let mut statement =
        connection.prepare("SELECT content FROM message_bodies WHERE message_id = ?1")?;
    let mut previews = std::collections::HashMap::new();
    for message_id in message_ids {
        let content = statement
            .query_row([message_id.to_string()], |row| row.get::<_, String>(0))
            .optional()?;
        if let Some(content) = content {
            let content: PrintableMessage = serde_json::from_str(&content)?;
            let preview = content
                .markdown
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let preview: String = preview.chars().take(140).collect();
            if !preview.is_empty() {
                previews.insert(*message_id, preview);
            }
        }
    }
    Ok(previews)
}

pub fn clear_cached_messages(cache_dir: &Path, account_id: Uuid) -> Result<u64, MessageCacheError> {
    let path = account_database_path(cache_dir, account_id);
    if !path.exists() {
        remove_account_cache(cache_dir, account_id)?;
        return Ok(0);
    }

    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    let cached = connection.query_row("SELECT COUNT(*) FROM messages", [], |row| {
        row.get::<_, i64>(0)
    })?;
    let cached = u64::try_from(cached).map_err(|_| MessageCacheError::InvalidRowCount)?;
    drop(connection);
    remove_account_cache(cache_dir, account_id)?;
    Ok(cached)
}

pub fn remove_account_cache(cache_dir: &Path, account_id: Uuid) -> Result<(), MessageCacheError> {
    for suffix in [
        ".sqlite3",
        ".sqlite3-journal",
        ".sqlite3-wal",
        ".sqlite3-shm",
    ] {
        let path = cache_dir.join(format!("{account_id}{suffix}"));
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn open_account_database(
    cache_dir: &Path,
    account_id: Uuid,
) -> Result<Connection, MessageCacheError> {
    fs::create_dir_all(cache_dir)?;
    let mut connection = Connection::open(account_database_path(cache_dir, account_id))?;
    connection.busy_timeout(Duration::from_secs(2))?;
    migrate(&mut connection)?;
    Ok(connection)
}

fn account_database_path(cache_dir: &Path, account_id: Uuid) -> PathBuf {
    cache_dir.join(format!("{account_id}.sqlite3"))
}

fn fts_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|term| {
            let term: String = term
                .chars()
                .filter(|character| character.is_alphanumeric() || *character == '_')
                .collect();
            (!term.is_empty()).then(|| format!("\"{term}\"*"))
        })
        .flatten()
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn update_message_search_index(
    transaction: &rusqlite::Transaction<'_>,
    message_id: &str,
) -> Result<(), MessageCacheError> {
    let row_id = transaction
        .query_row(
            "SELECT rowid FROM messages WHERE id = ?1",
            [message_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let Some(row_id) = row_id else {
        return Ok(());
    };
    let body = transaction
        .query_row(
            "SELECT content FROM message_bodies WHERE message_id = ?1",
            [message_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let searchable_body = match body {
        Some(body) => {
            let message: PrintableMessage = serde_json::from_str(&body)?;
            let mut parts = vec![message.markdown];
            for reply in message.replies {
                if let Some(subject) = reply.subject {
                    parts.push(subject);
                }
                if let Some(sender) = reply.sender {
                    parts.push(sender);
                }
                parts.push(reply.markdown);
            }
            parts.join("\n")
        }
        None => String::new(),
    };
    transaction.execute("DELETE FROM message_search WHERE rowid = ?1", [row_id])?;
    transaction.execute(
        "INSERT INTO message_search (rowid, message_id, subject, sender, content)
         SELECT messages.rowid, messages.id, COALESCE(messages.subject, ''),
                COALESCE(messages.sender, ''), ?1
         FROM messages
         WHERE messages.rowid = ?2",
        params![searchable_body, row_id],
    )?;
    Ok(())
}

fn reindex_cached_messages(
    transaction: &rusqlite::Transaction<'_>,
) -> Result<(), MessageCacheError> {
    let message_ids = {
        let mut statement = transaction.prepare("SELECT id FROM messages ORDER BY rowid")?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for message_id in message_ids {
        update_message_search_index(transaction, &message_id)?;
    }
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<(), MessageCacheError> {
    let mut version =
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
    while version < SCHEMA_VERSION {
        match version {
            0 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                transaction.execute_batch(
                    "CREATE TABLE messages (
                       id TEXT PRIMARY KEY NOT NULL,
                       sender TEXT,
                       subject TEXT,
                       timestamp TEXT,
                       is_read INTEGER CHECK (is_read IS NULL OR is_read IN (0, 1))
                     );
                     PRAGMA user_version = 1;",
                )?;
                transaction.commit()?;
                version = 1;
            }
            1 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                transaction.execute_batch(
                    "CREATE TABLE cache_state (
                       key TEXT PRIMARY KEY NOT NULL,
                       value TEXT NOT NULL
                     );
                     INSERT INTO cache_state (key, value)
                     SELECT 'messages_initialized',
                       CASE WHEN EXISTS (SELECT 1 FROM messages) THEN '1' ELSE '0' END;
                     PRAGMA user_version = 2;",
                )?;
                transaction.commit()?;
                version = 2;
            }
            2 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                transaction.execute_batch(
                    "INSERT INTO cache_state (key, value)
                     VALUES ('messages_new_since_view', '0');
                     PRAGMA user_version = 3;",
                )?;
                transaction.commit()?;
                version = 3;
            }
            3 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                transaction.execute_batch(
                    "CREATE TABLE message_bodies (
                       message_id TEXT PRIMARY KEY NOT NULL,
                       content TEXT NOT NULL
                     );
                     PRAGMA user_version = 4;",
                )?;
                transaction.commit()?;
                version = 4;
            }
            4 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                transaction.execute_batch(
                    "CREATE VIRTUAL TABLE message_search USING fts5(
                       message_id UNINDEXED,
                       subject,
                       sender,
                       content,
                       tokenize = 'unicode61'
                     );
                     PRAGMA user_version = 5;",
                )?;
                transaction.commit()?;
                version = 5;
            }
            5 => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                reindex_cached_messages(&transaction)?;
                transaction.execute_batch("PRAGMA user_version = 6;")?;
                transaction.commit()?;
                version = 6;
            }
            unsupported => {
                return Err(MessageCacheError::UnsupportedSchemaVersion(unsupported));
            }
        }
    }
    if version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(MessageCacheError::UnsupportedSchemaVersion(version))
    }
}

fn read_badge_count(connection: &Connection) -> Result<u64, MessageCacheError> {
    let value: String = connection.query_row(
        "SELECT value FROM cache_state WHERE key = 'messages_new_since_view'",
        [],
        |row| row.get(0),
    )?;
    value
        .parse()
        .map_err(|_| MessageCacheError::InvalidBadgeCount)
}

fn parse_message_list(body: &str) -> Result<ParsedMessageList, MessageCacheError> {
    let value: Value = serde_json::from_str(body)?;
    let Some(messages) = value
        .as_object()
        .and_then(|object| object.get("Messages"))
        .and_then(Value::as_array)
    else {
        return Err(MessageCacheError::UnexpectedSchema);
    };

    let mut parsed = ParsedMessageList {
        received: messages.len(),
        ..ParsedMessageList::default()
    };
    for value in messages {
        let Some(object) = value.as_object() else {
            parsed.skipped += 1;
            continue;
        };
        let Some(id) = object.get("Id").and_then(parse_message_id) else {
            parsed.skipped += 1;
            continue;
        };
        let sender = optional_text(object, "Sender", &mut parsed.invalid_optional_fields);
        let subject = optional_text(object, "Subject", &mut parsed.invalid_optional_fields);
        let timestamp = optional_text(object, "TimeStamp", &mut parsed.invalid_optional_fields);

        parsed.messages.push(CachedMessage {
            id,
            sender,
            subject,
            timestamp,
        });
    }
    Ok(parsed)
}

fn parse_message_id(value: &Value) -> Option<String> {
    let id = match value {
        Value::Number(number) => number
            .as_i64()
            .map(|id| id.to_string())
            .or_else(|| number.as_u64().map(|id| id.to_string()))?,
        Value::String(id) => id.clone(),
        _ => return None,
    };
    if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return None;
    }
    Some(id)
}

fn optional_text(
    object: &Map<String, Value>,
    key: &str,
    invalid_fields: &mut usize,
) -> Option<String> {
    match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(value.clone()),
        Some(_) => {
            *invalid_fields += 1;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clear_cached_messages, clear_new_since_view_count, read_cached_message,
        read_cached_message_previews, read_new_since_view_count, remove_account_cache,
        search_cached_messages, store_message, upsert_message_list,
    };
    use rusqlite::Connection;
    use std::{fs, path::PathBuf};
    use uuid::Uuid;
    use wilma_core::{PrintableMessage, PrintableMessageReply};

    fn test_directory() -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("wilma-message-cache-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create test cache directory");
        directory
    }

    #[test]
    fn stores_only_whitelisted_message_metadata_and_leaves_read_unknown() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let body = r#"{
          "Status": 0,
          "Messages": [
            {
              "Id": 123,
              "Sender": "Teacher",
              "Subject": "Assignment",
              "TimeStamp": "2026-12-03 17:25",
              "Body": "Do not store this",
              "IsRead": true,
              "UnknownField": {"value": "ignored"}
            },
            {"Id": "124"},
            {"Subject": "Missing required id"}
          ]
        }"#;

        let summary =
            upsert_message_list(&directory, account_id, body).expect("cache valid messages");
        let connection = Connection::open(directory.join(format!("{account_id}.sqlite3")))
            .expect("open test database");
        let schema_version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("read database schema version");
        let message = connection
            .query_row(
                "SELECT sender, subject, timestamp, is_read FROM messages WHERE id = '123'",
                [],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                    ))
                },
            )
            .expect("read cached metadata");
        let columns = {
            let mut statement = connection
                .prepare("PRAGMA table_info(messages)")
                .expect("inspect cached table");
            statement
                .query_map([], |row| row.get::<_, String>(1))
                .expect("read column names")
                .collect::<Result<Vec<_>, _>>()
                .expect("collect column names")
        };

        assert_eq!(
            message,
            (
                Some("Teacher".to_owned()),
                Some("Assignment".to_owned()),
                Some("2026-12-03 17:25".to_owned()),
                None
            )
        );
        assert_eq!(summary.received, 3);
        assert_eq!(summary.stored, 2);
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.total_cached, 2);
        assert_eq!(schema_version, 6);
        assert_eq!(summary.new_messages, 0);
        assert_eq!(summary.new_since_view, 0);
        assert!(summary.baseline);
        assert!(!columns.iter().any(|column| column == "body"));
        drop(connection);
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn missing_optional_metadata_is_accepted_and_unknown_schema_is_reported() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let summary = upsert_message_list(
            &directory,
            account_id,
            r#"{"Messages":[{"Id":1,"Subject":false}]}"#,
        )
        .expect("cache message with missing optional data");

        assert_eq!(summary.invalid_optional_fields, 1);
        assert_eq!(summary.new_messages, 0);
        assert!(summary.baseline);
        let next = upsert_message_list(
            &directory,
            account_id,
            r#"{"Messages":[{"Id":1},{"Id":2}]}"#,
        )
        .expect("count new message IDs");
        assert_eq!(next.new_messages, 1);
        assert_eq!(next.new_since_view, 1);
        assert_eq!(
            read_new_since_view_count(&directory, account_id).unwrap(),
            1
        );
        assert_eq!(
            clear_new_since_view_count(&directory, account_id).unwrap(),
            1
        );
        assert_eq!(
            read_new_since_view_count(&directory, account_id).unwrap(),
            0
        );
        assert!(!next.baseline);
        assert!(upsert_message_list(&directory, account_id, r#"{"items":[]}"#).is_err());
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn cache_is_per_account_clearable_and_removable() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let other_account_id = Uuid::new_v4();
        upsert_message_list(&directory, account_id, r#"{"Messages":[{"Id":1}]}"#)
            .expect("cache account messages");
        upsert_message_list(&directory, other_account_id, r#"{"Messages":[{"Id":2}]}"#)
            .expect("cache other account messages");

        assert_eq!(
            clear_cached_messages(&directory, account_id).expect("clear messages"),
            1
        );
        assert!(!directory.join(format!("{account_id}.sqlite3")).exists());
        assert!(directory
            .join(format!("{other_account_id}.sqlite3"))
            .exists());
        fs::write(
            directory.join(format!("{other_account_id}.sqlite3-wal")),
            b"stale sidecar",
        )
        .expect("create stale SQLite sidecar");
        remove_account_cache(&directory, other_account_id).expect("remove other account cache");
        assert!(!directory
            .join(format!("{other_account_id}.sqlite3"))
            .exists());
        assert!(!directory
            .join(format!("{other_account_id}.sqlite3-wal"))
            .exists());
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn caches_printable_content_per_account_for_offline_reading_and_previews() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let other_account_id = Uuid::new_v4();
        let message = PrintableMessage {
            subject: "Example subject".to_owned(),
            sender: Some("Teacher".to_owned()),
            recipients: vec!["Student".to_owned()],
            sent_at: Some("3.12.2026 17:25".to_owned()),
            markdown: "A cached message body for offline reading.".to_owned(),
            replies: Vec::new(),
        };
        store_message(&directory, account_id, 42, &message).expect("cache message content");

        assert_eq!(
            read_cached_message(&directory, account_id, 42).expect("read cached message"),
            Some(message)
        );
        assert_eq!(
            read_cached_message(&directory, other_account_id, 42)
                .expect("other account has no message"),
            None
        );
        assert_eq!(
            read_cached_message_previews(&directory, account_id, &[42, 43])
                .expect("read cached preview"),
            [(42, "A cached message body for offline reading.".to_owned())]
                .into_iter()
                .collect()
        );

        clear_cached_messages(&directory, account_id).expect("clear cached messages");
        assert_eq!(
            read_cached_message(&directory, account_id, 42).expect("message cache was cleared"),
            None
        );
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn searches_cached_message_metadata_and_printable_content_per_account() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let other_account_id = Uuid::new_v4();
        upsert_message_list(
            &directory,
            account_id,
            r#"{"Messages":[{"Id":42,"Sender":"Teacher","Subject":"Biology project","TimeStamp":"2026-12-10"}]}"#,
        )
        .expect("cache message metadata");
        store_message(
            &directory,
            account_id,
            42,
            &PrintableMessage {
                subject: "Biology project".to_owned(),
                sender: Some("Teacher".to_owned()),
                recipients: vec!["Student".to_owned()],
                sent_at: Some("2026-12-10".to_owned()),
                markdown: "Describe the cell membrane and its function.".to_owned(),
                replies: vec![PrintableMessageReply {
                    subject: Some("Follow-up".to_owned()),
                    sender: Some("Teacher".to_owned()),
                    sent_at: None,
                    markdown: "The phospholipid bilayer protects the cell.".to_owned(),
                }],
            },
        )
        .expect("cache full message body");

        let results = search_cached_messages(&directory, account_id, "cell membrane")
            .expect("search cached body");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "42");
        assert_eq!(results[0].subject, "Biology project");
        assert_eq!(results[0].sender, "Teacher");
        assert!(results[0].excerpt.contains("cell membrane"));
        assert!(!results[0].excerpt.contains("\"markdown\""));
        assert!(
            search_cached_messages(&directory, account_id, "phospholipid")
                .expect("search cached reply")
                .iter()
                .any(|result| result.excerpt.contains("phospholipid"))
        );
        assert!(
            search_cached_messages(&directory, account_id, "unknown phrase")
                .expect("search missing message")
                .is_empty()
        );
        assert!(
            search_cached_messages(&directory, other_account_id, "cell membrane")
                .expect("search another account")
                .is_empty()
        );

        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn rebuilds_legacy_json_search_index_with_readable_message_text() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let message = PrintableMessage {
            subject: "Biology project".to_owned(),
            sender: Some("Teacher".to_owned()),
            markdown: "The cell membrane is a phospholipid bilayer.".to_owned(),
            ..PrintableMessage::default()
        };
        let serialized_message = serde_json::to_string(&message).expect("serialize message");
        let connection = Connection::open(directory.join(format!("{account_id}.sqlite3")))
            .expect("create schema-five cache");
        connection
            .execute_batch(
                "CREATE TABLE messages (
                   id TEXT PRIMARY KEY NOT NULL,
                   sender TEXT,
                   subject TEXT,
                   timestamp TEXT,
                   is_read INTEGER CHECK (is_read IS NULL OR is_read IN (0, 1))
                 );
                 CREATE TABLE message_bodies (
                   message_id TEXT PRIMARY KEY NOT NULL,
                   content TEXT NOT NULL
                 );
                 CREATE VIRTUAL TABLE message_search USING fts5(
                   message_id UNINDEXED, subject, sender, content, tokenize = 'unicode61'
                 );
                 INSERT INTO messages (id, sender, subject) VALUES ('42', 'Teacher', 'Biology project');",
            )
            .expect("initialize legacy tables");
        connection
            .execute(
                "INSERT INTO message_bodies (message_id, content) VALUES ('42', ?1)",
                [&serialized_message],
            )
            .expect("store legacy printable message");
        connection
            .execute(
                "INSERT INTO message_search (rowid, message_id, subject, sender, content)
                 VALUES (1, '42', 'Biology project', 'Teacher', ?1)",
                [&serialized_message],
            )
            .expect("index legacy serialized message");
        connection
            .pragma_update(None, "user_version", 5)
            .expect("set legacy schema version");
        drop(connection);

        let results = search_cached_messages(&directory, account_id, "phospholipid")
            .expect("search after reindexing legacy cache");
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].excerpt,
            "The cell membrane is a phospholipid bilayer."
        );
        assert!(!results[0].excerpt.contains("\"markdown\""));
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn upgrades_existing_cache_without_counting_old_messages_as_new() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let path = directory.join(format!("{account_id}.sqlite3"));
        let connection = Connection::open(&path).expect("create version-one cache");
        connection
            .execute_batch(
                "CREATE TABLE messages (
                   id TEXT PRIMARY KEY NOT NULL,
                   sender TEXT,
                   subject TEXT,
                   timestamp TEXT,
                   is_read INTEGER CHECK (is_read IS NULL OR is_read IN (0, 1))
                 );
                 INSERT INTO messages (id, sender) VALUES ('old-message', 'Existing sender');
                 PRAGMA user_version = 1;",
            )
            .expect("initialize version-one schema");
        drop(connection);

        let summary = upsert_message_list(
            &directory,
            account_id,
            r#"{"Messages":[{"Id":"old-message"},{"Id":"new-message"}]}"#,
        )
        .expect("upgrade and ingest list");

        assert!(!summary.baseline);
        assert_eq!(summary.new_messages, 1);
        assert_eq!(summary.total_cached, 2);
        let connection = Connection::open(path).expect("open upgraded cache");
        let schema_version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("read upgraded schema version");
        assert_eq!(schema_version, 6);
        drop(connection);
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn upgrades_version_two_cache_with_an_empty_new_message_badge() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let path = directory.join(format!("{account_id}.sqlite3"));
        let connection = Connection::open(&path).expect("create version-two cache");
        connection
            .execute_batch(
                "CREATE TABLE messages (
                   id TEXT PRIMARY KEY NOT NULL,
                   sender TEXT,
                   subject TEXT,
                   timestamp TEXT,
                   is_read INTEGER CHECK (is_read IS NULL OR is_read IN (0, 1))
                 );
                 CREATE TABLE cache_state (
                   key TEXT PRIMARY KEY NOT NULL,
                   value TEXT NOT NULL
                 );
                 INSERT INTO cache_state (key, value)
                   VALUES ('messages_initialized', '1');
                 PRAGMA user_version = 2;",
            )
            .expect("initialize version-two schema");
        drop(connection);

        assert_eq!(
            read_new_since_view_count(&directory, account_id).expect("read migrated badge"),
            0
        );
        let connection = Connection::open(path).expect("open migrated cache");
        let version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("read migrated schema version");
        assert_eq!(version, 6);
        drop(connection);
        fs::remove_dir_all(directory).expect("remove test cache");
    }

    #[test]
    fn refuses_to_open_a_database_from_a_newer_schema_version() {
        let directory = test_directory();
        let account_id = Uuid::new_v4();
        let connection = Connection::open(directory.join(format!("{account_id}.sqlite3")))
            .expect("create future-version database");
        connection
            .pragma_update(None, "user_version", 7)
            .expect("set future schema version");
        drop(connection);

        assert!(upsert_message_list(&directory, account_id, r#"{"Messages":[]}"#).is_err());
        fs::remove_dir_all(directory).expect("remove test cache");
    }
}
