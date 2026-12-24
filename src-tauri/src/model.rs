use serde::{Deserialize, Serialize};

pub const MIN_PAUSE_SECONDS: u32 = 1;
pub const MAX_PAUSE_SECONDS: u32 = 30;
pub const DEFAULT_PAUSE_SECONDS: u32 = 30;
pub const EMPTY_FIELD_PLACEHOLDER: &str = "Sin anotar.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub pause_seconds: u32,
    pub books: Vec<Book>,
    pub updated_at: u64,
}

impl Meta {
    pub fn default_at(updated_at: u64) -> Self {
        Self {
            pause_seconds: DEFAULT_PAUSE_SECONDS,
            books: default_books(),
            updated_at,
        }
    }
}

pub fn default_books() -> Vec<Book> {
    vec![
        Book {
            id: "sombra".into(),
            name: "Mi Sombra".into(),
        },
        Book {
            id: "virtud".into(),
            name: "Mi Virtud".into(),
        },
        Book {
            id: "superyo".into(),
            name: "Mi Super Yo".into(),
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fragment {
    pub id: String,
    pub outside: String,
    pub inside: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// Present while the draft is open; cleared (None) in sealed tombstones.
    pub id: Option<String>,
    pub fragments: Vec<Fragment>,
    pub updated_at: u64,
    pub cleared: bool,
}

impl Draft {
    pub fn new_at(updated_at: u64) -> Self {
        Self {
            id: Some(crate::crypto::random_hex(16).unwrap_or_else(|_| fallback_id(updated_at))),
            fragments: Vec::new(),
            updated_at,
            cleared: false,
        }
    }

    pub fn cleared_at(updated_at: u64) -> Self {
        Self {
            id: None,
            fragments: Vec::new(),
            updated_at,
            cleared: true,
        }
    }

    pub fn has_content(&self) -> bool {
        !self.cleared && !self.fragments.is_empty()
    }
}

fn fallback_id(seed: u64) -> String {
    format!("draft-{seed:016x}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub book_id: String,
    pub created_at: u64,
    pub seal_fragment_id: String,
    pub outside: String,
    pub inside: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    pub id: String,
    pub created_at: String,
    pub outside: String,
    pub inside: String,
}

impl From<Entry> for EntryView {
    fn from(entry: Entry) -> Self {
        Self {
            id: entry.id,
            created_at: iso8601_from_millis(entry.created_at),
            outside: entry.outside,
            inside: entry.inside,
        }
    }
}

/// Format Unix epoch milliseconds as a UTC ISO-8601 timestamp
/// (`YYYY-MM-DDTHH:MM:SS.sssZ`) without pulling in a calendar dependency.
pub fn iso8601_from_millis(millis: u64) -> String {
    let total_seconds = millis / 1000;
    let millis_part = millis % 1000;
    let days = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        year, month, day, hour, minute, second, millis_part
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateView {
    pub signed_in: bool,
    pub unlocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub books: Vec<Book>,
    pub pause_seconds: u32,
}

/// Combine append-only draft fragments into the two immutable page fields.
/// Mirrors the visual source: missing fields are stored as "Sin anotar.".
pub fn combine_fragments(fragments: &[Fragment]) -> (String, String) {
    fn join_field(fragments: &[Fragment], pick: impl Fn(&Fragment) -> &str) -> String {
        let parts: Vec<&str> = fragments
            .iter()
            .map(pick)
            .filter(|part| !part.trim().is_empty())
            .collect();
        if parts.is_empty() {
            EMPTY_FIELD_PLACEHOLDER.to_string()
        } else {
            parts.join("\n\n")
        }
    }
    (
        join_field(fragments, |f| f.outside.as_str()),
        join_field(fragments, |f| f.inside.as_str()),
    )
}
