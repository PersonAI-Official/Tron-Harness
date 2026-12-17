//! Dynamic `IN (...)` predicates without dialect-specific JSON table functions.
//!
//! A list of codes becomes numbered placeholders (`?1,?2,...`) bound one value
//! each, so the SQL text stays plain and portable. Every call site must return
//! early for an empty list: `IN ()` is not valid SQL, and an empty list never
//! matches any row.

use rusqlite::types::Value;

/// Numbered placeholders plus the bound values of one `IN (...)` list.
pub(crate) struct InList {
    placeholders: String,
    values: Vec<Value>,
}

impl InList {
    /// Expands `values` into text placeholders numbered from `first_index`.
    /// Lists stay well below the driver's bound-parameter limit.
    pub(crate) fn new<'a>(first_index: usize, values: impl IntoIterator<Item = &'a str>) -> Self {
        let mut placeholders = String::new();
        let mut bound = Vec::new();
        for (offset, value) in values.into_iter().enumerate() {
            if offset > 0 {
                placeholders.push(',');
            }
            placeholders.push_str(&format!("?{}", first_index + offset));
            bound.push(Value::Text(value.to_owned()));
        }
        Self {
            placeholders,
            values: bound,
        }
    }

    /// Placeholder text to embed after `IN` or `NOT IN`.
    pub(crate) fn placeholders(&self) -> &str {
        &self.placeholders
    }

    /// Values to bind, in placeholder order, for statements that append the
    /// list to parameters of their own.
    pub(crate) fn into_values(self) -> Vec<Value> {
        self.values
    }

    /// Values to bind, in placeholder order.
    pub(crate) fn params(
        &self,
    ) -> rusqlite::ParamsFromIter<std::iter::Cloned<std::slice::Iter<'_, Value>>> {
        rusqlite::params_from_iter(self.values.iter().cloned())
    }
}
