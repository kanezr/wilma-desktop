use chrono::{DateTime, LocalResult, NaiveDateTime, TimeZone};
use chrono_tz::{Europe::Helsinki, Tz};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct School {
    pub id: Option<u64>,
    pub caption: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Role {
    pub name: String,
    #[serde(rename = "type")]
    pub role_type: String,
    #[serde(rename = "primusId")]
    pub primus_id: Option<u64>,
    pub slug: String,
    pub schools: Vec<School>,
}

impl Role {
    pub fn user_id(&self) -> Option<&str> {
        let value = self.slug.trim_start_matches('/');
        is_valid_user_id(value).then_some(value)
    }

    pub fn is_student_role(&self) -> bool {
        matches!(self.role_type.as_str(), "guardian" | "student")
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageFolder {
    #[default]
    Inbox,
    Archive,
    Outbox,
    Drafts,
    Appointments,
}

impl MessageFolder {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Inbox => "messages/list",
            Self::Archive => "messages/list/archive",
            Self::Outbox => "messages/list/outbox",
            Self::Drafts => "messages/list/drafts",
            Self::Appointments => "messages/list/appointments",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Message {
    #[serde(rename = "Id")]
    pub id: u64,
    #[serde(rename = "Subject", default)]
    pub subject: String,
    #[serde(
        rename = "TimeStamp",
        default,
        deserialize_with = "deserialize_local_timestamp"
    )]
    pub timestamp: Option<NaiveDateTime>,
    #[serde(rename = "Folder", default)]
    pub folder: String,
    #[serde(rename = "Sender", default)]
    pub sender: String,
    #[serde(rename = "Status", default)]
    pub status: Option<i64>,
}

impl Message {
    pub fn is_unread(&self) -> bool {
        self.status == Some(1)
    }

    /// Interpret Wilma's naive timestamp as Europe/Helsinki local time.
    ///
    /// Ambiguous or nonexistent local times during daylight-saving transitions return `None`.
    pub fn timestamp_in_helsinki(&self) -> Option<DateTime<Tz>> {
        match Helsinki.from_local_datetime(self.timestamp.as_ref()?) {
            LocalResult::Single(value) => Some(value),
            LocalResult::Ambiguous(_, _) | LocalResult::None => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MessageList {
    pub messages: Vec<Message>,
    pub skipped_invalid_items: usize,
}

pub(crate) fn is_valid_user_id(user_id: &str) -> bool {
    let Some(suffix) = user_id.strip_prefix('!') else {
        return false;
    };
    !suffix.is_empty()
        && suffix
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn deserialize_local_timestamp<'de, D>(deserializer: D) -> Result<Option<NaiveDateTime>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = match Option::<String>::deserialize(deserializer) {
        Ok(Some(value)) => value,
        Ok(None) | Err(_) => return Ok(None),
    };
    Ok(NaiveDateTime::parse_from_str(&value, "%Y-%m-%d %H:%M").ok())
}
