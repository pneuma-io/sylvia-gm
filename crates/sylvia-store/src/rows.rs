//! Row helpers every store family shares: rows read by column name, stored values read as the
//! type their column holds, the parse of a stored enum text, a stored JSON scalar as text, and the
//! active-campaign guard.
//!
//! Stored values are read by type: a text column must hold text and an integer column an integer.
//! A value of another type is a damaged record, refused rather than converted.
//!
//! A leaf: it uses only [`crate::error`], so any family can use it without depending on another
//! family.

use crate::error::{rejected, StoreError, StoreResult};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row};
use sylvia_domain::authority::LifecycleState;

/// One row by column name.
pub(crate) struct Named<'a> {
    pub(crate) columns: &'a [String],
    pub(crate) values: Vec<Value>,
}

impl Named<'_> {
    pub(crate) fn get(&self, column: &str) -> StoreResult<&Value> {
        let index = self
            .columns
            .iter()
            .position(|name| name == column)
            .ok_or_else(|| StoreError::Other(format!("No item with that key: {column}")))?;
        Ok(&self.values[index])
    }

    pub(crate) fn has(&self, column: &str) -> bool {
        self.columns.iter().any(|name| name == column)
    }

    /// A text column's text; any other stored type is a damaged record.
    pub(crate) fn text(&self, column: &str) -> StoreResult<String> {
        value_text(self.get(column)?).map(str::to_owned).ok_or_else(|| not_text(column))
    }

    pub(crate) fn optional_text(&self, column: &str) -> StoreResult<Option<String>> {
        match self.get(column)? {
            Value::Null => Ok(None),
            value => value_text(value).map(|text| Some(text.to_owned())).ok_or_else(|| not_text(column)),
        }
    }

    /// An integer column's integer; any other stored type is refused with the message `int()` gave.
    pub(crate) fn int(&self, column: &str) -> StoreResult<i64> {
        stored_int(self.get(column)?)
    }
}

/// Every row of a query, by column name.
pub(crate) fn named_rows(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<(Vec<String>, Vec<Vec<Value>>)> {
    let mut statement = connection.prepare(query)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let width = columns.len();
    let rows = statement
        .query_map(values, |row: &Row<'_>| (0..width).map(|index| row.get::<_, Value>(index)).collect())?;
    let rows = rows.collect::<Result<Vec<Vec<Value>>, _>>()?;
    Ok((columns, rows))
}

pub(crate) fn parse<T>(text: &str, parse: fn(&str) -> Option<T>, name: &str) -> StoreResult<T> {
    parse(text).ok_or_else(|| crate::error::value_error(format!("'{text}' is not a valid {name}")))
}

pub(crate) fn require_active_campaign(connection: &Connection, campaign_id: &str) -> StoreResult<()> {
    require_lifecycle(connection, campaign_id, &[LifecycleState::Active])
}

/// The campaign is active or archived, not deleted.
pub(crate) fn require_kept_campaign(connection: &Connection, campaign_id: &str) -> StoreResult<()> {
    require_lifecycle(connection, campaign_id, &[LifecycleState::Active, LifecycleState::Archived])
}

fn require_lifecycle(
    connection: &Connection,
    campaign_id: &str,
    allowed: &[LifecycleState],
) -> StoreResult<()> {
    let lifecycle: Option<Value> = connection
        .query_row("SELECT lifecycle FROM campaigns WHERE campaign_id = ?", [campaign_id], |row| row.get(0))
        .optional()?;
    match lifecycle {
        Some(value) if allowed.iter().any(|state| text_is(&value, state.as_str())) => Ok(()),
        _ => Err(rejected("Campaign lifecycle blocks mutation", "lifecycle_inactive")),
    }
}

/// The first row of a query, by column name.
pub(crate) fn first(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<Option<(Vec<String>, Vec<Value>)>> {
    let (columns, mut rows) = named_rows(connection, query, values)?;
    Ok(if rows.is_empty() { None } else { Some((columns, rows.swap_remove(0))) })
}

/// A stored text value; `None` for NULL, a number or bytes.
pub(crate) fn value_text(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

/// Whether a stored value is exactly this text. NULL, a number or bytes never is.
pub(crate) fn text_is(value: &Value, expected: &str) -> bool {
    value_text(value) == Some(expected)
}

/// A stored value that must be text, as an owned string; any other type is a damaged record.
pub(crate) fn stored_text(value: &Value) -> StoreResult<String> {
    value_text(value).map(str::to_owned).ok_or_else(|| not_text("value"))
}

/// A stored integer value; `None` for NULL, text, a real or bytes.
pub(crate) fn value_int(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(number) => Some(*number),
        _ => None,
    }
}

/// A stored value that must be an integer; anything else is a damaged record.
pub(crate) fn stored_int(value: &Value) -> StoreResult<i64> {
    value_int(value).ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))
}

/// A stored value that must be text or NULL.
pub(crate) fn stored_optional_text(value: &Value) -> StoreResult<Option<String>> {
    match value {
        Value::Null => Ok(None),
        other => stored_text(other).map(Some),
    }
}

/// Whether a query returns any row.
pub(crate) fn exists(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<bool> {
    Ok(!named_rows(connection, query, values)?.1.is_empty())
}

fn not_text(column: &str) -> StoreError {
    StoreError::Other(format!("Stored {column} is not text"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: Value) -> Named<'static> {
        static COLUMNS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        Named { columns: COLUMNS.get_or_init(|| vec!["column".to_owned()]), values: vec![value] }
    }

    #[test]
    fn a_text_column_must_hold_text() {
        assert_eq!(row(Value::Text("id-1".into())).text("column").unwrap(), "id-1");
        for damaged in [Value::Null, Value::Integer(5), Value::Real(5.0), Value::Blob(b"id".to_vec())] {
            let error = row(damaged.clone()).text("column").unwrap_err();
            assert!(
                matches!(&error, StoreError::Other(text) if text == "Stored column is not text"),
                "{damaged:?}"
            );
        }
        assert_eq!(row(Value::Null).optional_text("column").unwrap(), None);
        assert!(row(Value::Integer(5)).optional_text("column").is_err());
    }

    #[test]
    fn an_integer_column_must_hold_an_integer() {
        assert_eq!(row(Value::Integer(-3)).int("column").unwrap(), -3);
        // Not integers: refused with the message text has always had.
        for damaged in [Value::Text("8".into()), Value::Text(" 1_2 ".into()), Value::Real(2.9), Value::Null] {
            let coded = row(damaged.clone()).int("column").unwrap_err().rejection().unwrap();
            assert_eq!(coded.message, "invalid literal for int() with base 10", "{damaged:?}");
        }
    }

    #[test]
    fn stored_values_compare_by_type() {
        assert!(text_is(&Value::Text("open".into()), "open"));
        assert!(!text_is(&Value::Null, "None"), "NULL is not the text None");
        assert!(!text_is(&Value::Integer(5), "5"), "an integer is not its digits");
        assert_eq!(value_int(&Value::Integer(7)), Some(7));
        assert_eq!(value_int(&Value::Text("7".into())), None);
        assert_eq!(value_int(&Value::Real(7.0)), None);
        assert!(stored_text(&Value::Blob(vec![1])).is_err());
    }
}
