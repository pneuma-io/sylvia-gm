//! One row of a portable campaign archive, typed by its table.
//!
//! An `authority.jsonl` line is `{"table": <name>, "row": {<column>: <value>, ...}}`. Its table is
//! one of [`TABLES`], parsed where the line is read, so a row always knows its table's columns and
//! key. Column values stay JSON: they are whatever the table stores, and nothing here reads one
//! by meaning except the campaign id.

use crate::campaign_archive::{
    canonical_authority_record, closure_index, json_bytes, ArchiveTable, CapturedRows, FORMAT_VERSION,
    MANIFEST_FIELDS, PRIVATE_FORMAT_VERSION, PRIVATE_MEMBER_NAME, TABLES,
};
use sylvia_base::{json, Json, JsonMap};

#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveRow {
    table: &'static ArchiveTable,
    columns: JsonMap,
}

impl ArchiveRow {
    /// One authority line without its newline. `None` unless it is an object naming a known table
    /// with an object row.
    pub fn parse_line(line: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(line).ok()?;
        let Json::Object(mut item) = json::loads(text).ok()? else { return None };
        let table =
            TABLES.iter().find(|table| item.get("table").and_then(Json::as_str) == Some(table.name))?;
        let Some(Json::Object(columns)) = item.shift_remove("row") else { return None };
        Some(Self { table, columns })
    }

    pub fn table(&self) -> &'static ArchiveTable {
        self.table
    }

    /// The line the archive holds for this row, without its newline, columns in their order here.
    pub fn line(&self) -> Vec<u8> {
        let mut line = canonical_authority_record(self.table.name, &self.columns);
        line.pop();
        line
    }

    /// The values of the table's key columns, in key order; a missing column is null.
    pub fn key(&self) -> Vec<&Json> {
        self.table.keys.iter().map(|column| self.columns.get(*column).unwrap_or(&Json::Null)).collect()
    }

    /// The campaign this row belongs to, for a table with a `campaign_id` column.
    pub fn campaign_id(&self) -> Option<&str> {
        self.columns.get("campaign_id").and_then(Json::as_str)
    }

    pub fn column(&self, name: &str) -> Option<&Json> {
        self.columns.get(name)
    }

    pub fn columns(&self) -> impl Iterator<Item = (&str, &Json)> {
        self.columns.iter().map(|(name, value)| (name.as_str(), value))
    }

    /// The row with each column's value replaced by `change(column, value)`, in the same order.
    #[must_use]
    pub fn map_columns(self, mut change: impl FnMut(&str, Json) -> Json) -> Self {
        let columns = self
            .columns
            .into_iter()
            .map(|(name, value)| {
                let value = change(&name, value);
                (name, value)
            })
            .collect();
        Self { table: self.table, columns }
    }

    /// The row with its columns in its table's order, which the archive's canonical bytes use. A
    /// column the table doesn't declare follows them, in its order here.
    #[must_use]
    pub fn in_table_order(self) -> Self {
        let order = self.table.columns;
        let mut columns: Vec<(String, Json)> = self.columns.into_iter().collect();
        columns
            .sort_by_key(|(name, _)| order.iter().position(|column| column == name).unwrap_or(order.len()));
        Self { table: self.table, columns: columns.into_iter().collect() }
    }

    /// The row's columns as one JSON object, to deserialize the columns a caller reads.
    pub fn to_value(&self) -> Json {
        Json::Object(self.columns.clone())
    }
}

impl CapturedRows {
    /// `rows` grouped by table in [`TABLES`] order, each table's rows in the order given.
    pub fn from_rows(rows: impl IntoIterator<Item = ArchiveRow>) -> Self {
        let mut grouped: Vec<(&'static str, Vec<JsonMap>)> =
            TABLES.iter().map(|table| (table.name, Vec::new())).collect();
        for row in rows {
            let index = TABLES.iter().position(|table| table.name == row.table.name).expect("a known table");
            grouped[index].1.push(row.columns);
        }
        Self(grouped)
    }

    /// How many rows each table has, in [`TABLES`] order.
    pub fn counts(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        self.0.iter().map(|(table, rows)| (*table, rows.len()))
    }
}

/// One `non_manifest_members` entry: an archive member other than the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveMember {
    pub name: String,
    pub byte_count: i64,
    pub sha256: String,
}

/// The manifest for `rows` and `members`, written in [`MANIFEST_FIELDS`] order. The fields they
/// determine (format version, counts, closure index, members) are recomputed; every other field
/// is `base`'s, and one `base` lacks stays absent for admission to name.
pub fn remade_manifest_bytes(base: &Json, rows: &CapturedRows, members: &[ArchiveMember]) -> Vec<u8> {
    let private = members.iter().any(|member| member.name == PRIVATE_MEMBER_NAME);
    let mut counts = JsonMap::new();
    for (table, count) in rows.counts() {
        counts.insert(table.into(), (count as i64).into());
    }
    let total: i64 = rows.counts().map(|(_, count)| count as i64).sum();
    let mut listed: Vec<Json> = members
        .iter()
        .map(|member| {
            let mut entry = JsonMap::new();
            entry.insert("name".into(), member.name.clone().into());
            entry.insert("byte_count".into(), member.byte_count.into());
            entry.insert("sha256".into(), member.sha256.clone().into());
            Json::Object(entry)
        })
        .collect();
    let mut manifest = JsonMap::new();
    for field in MANIFEST_FIELDS {
        let value = match field {
            "format_version" => Json::from(if private { PRIVATE_FORMAT_VERSION } else { FORMAT_VERSION }),
            "authority_record_count" => Json::from(total),
            "table_row_counts" => Json::Object(counts.clone()),
            "blob_count" => Json::from(rows.get("package_blobs").len() as i64),
            "closure_index" => closure_index(rows),
            "non_manifest_members" => Json::Array(std::mem::take(&mut listed)),
            other => match base.get(other) {
                Some(value) => value.clone(),
                None => continue,
            },
        };
        manifest.insert(field.into(), value);
    }
    json_bytes(&Json::Object(manifest))
}
