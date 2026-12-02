//! Row helpers every store family shares: rows read by column name, the parse of a stored enum
//! text, Python's `str()` of a stored JSON scalar, and the active-campaign guard.
//!
//! A leaf: it uses only [`crate::error`] and [`crate::pytext`], so any family can use it without
//! depending on another family.

use crate::error::{rejected, StoreError, StoreResult};
use crate::pytext::{py_int, py_str};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row};
use sylvia_base::Json;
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

    pub(crate) fn text(&self, column: &str) -> StoreResult<String> {
        Ok(py_str(self.get(column)?))
    }

    pub(crate) fn optional_text(&self, column: &str) -> StoreResult<Option<String>> {
        Ok(match self.get(column)? {
            Value::Null => None,
            value => Some(py_str(value)),
        })
    }

    pub(crate) fn int(&self, column: &str) -> StoreResult<i64> {
        py_int(self.get(column)?)
            .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))
    }
}

/// Every row of a query, by column name.
pub(crate) fn named_rows(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<(Vec<String>, Vec<Vec<Value>>)> {
    let mut statement = connection.prepare(query)?;
    let columns: Vec<String> = statement.column_names().iter().map(|name| (*name).to_owned()).collect();
    let width = columns.len();
    let rows = statement
        .query_map(values, |row: &Row<'_>| (0..width).map(|index| row.get::<_, Value>(index)).collect())?;
    let rows = rows.collect::<Result<Vec<Vec<Value>>, _>>()?;
    Ok((columns, rows))
}

pub(crate) fn parse<T>(text: &str, parse: fn(&str) -> Option<T>, name: &str) -> StoreResult<T> {
    parse(text).ok_or_else(|| crate::error::value_error(format!("'{text}' is not a valid {name}")))
}

/// Python's `str(item)` of a parsed JSON value, exact for the strings stored here.
pub(crate) fn json_str(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        Json::Bool(true) => "True".into(),
        Json::Bool(false) => "False".into(),
        Json::Null => "None".into(),
        Json::Number(number) => number.as_i64().map_or_else(
            || number.as_f64().map_or_else(|| number.to_string(), sylvia_base::pyjson::float_repr),
            |integer| integer.to_string(),
        ),
        // Python would print its own repr of a container; no stored capability or scope is one.
        other => sylvia_base::pyjson::dumps(other, sylvia_base::pyjson::Dump::DEFAULT),
    }
}

/// `sqlite_session.require_active_campaign`.
pub(crate) fn require_active_campaign(connection: &Connection, campaign_id: &str) -> StoreResult<()> {
    let lifecycle: Option<Value> = connection
        .query_row("SELECT lifecycle FROM campaigns WHERE campaign_id = ?", [campaign_id], |row| row.get(0))
        .optional()?;
    match lifecycle {
        Some(value) if py_str(&value) == LifecycleState::Active.as_str() => Ok(()),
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
