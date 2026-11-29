//! Picking among the server's themes, palettes and layouts by name.

use std::collections::BTreeMap;

/// The entry named `name`, else `fallback`, else the first, with the name it goes by.
///
/// # Examples
///
/// ```
/// use std::collections::BTreeMap;
/// use glurmo_model::library::pick;
///
/// let themes = BTreeMap::from([("dawn".to_owned(), 1), ("moon".to_owned(), 2)]);
/// assert_eq!(pick(&themes, "noon", "moon"), Some((&"moon".to_owned(), &2)));
/// ```
pub fn pick<'a, T>(
    entries: &'a BTreeMap<String, T>,
    name: &str,
    fallback: &str,
) -> Option<(&'a String, &'a T)> {
    entries
        .get_key_value(name)
        .or_else(|| entries.get_key_value(fallback))
        .or_else(|| entries.iter().next())
}

/// The name after `name` in name order, or `None` past the last. `name` need not be among them.
///
/// # Examples
///
/// ```
/// use std::collections::BTreeMap;
/// use glurmo_model::library::after;
///
/// let themes = BTreeMap::from([("dawn".to_owned(), 1), ("moon".to_owned(), 2)]);
/// assert_eq!(after(&themes, "dusk").map(String::as_str), Some("moon"));
/// assert_eq!(after(&themes, "moon"), None);
/// ```
pub fn after<'a, T>(entries: &'a BTreeMap<String, T>, name: &str) -> Option<&'a String> {
    entries.keys().find(|entry| entry.as_str() > name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_names_the_entry_it_settles_on() {
        let entries = BTreeMap::from([("dawn".to_owned(), 1), ("moon".to_owned(), 2)]);
        let named =
            |name: &str, fallback| pick(&entries, name, fallback).map(|(name, _)| name.as_str());
        assert_eq!(named("moon", "dawn"), Some("moon"));
        assert_eq!(named("noon", "moon"), Some("moon"));
        assert_eq!(named("noon", "dusk"), Some("dawn"));
        assert_eq!(pick(&BTreeMap::<String, u8>::new(), "noon", "dusk"), None);
    }

    #[test]
    fn after_steps_through_names_from_one_not_among_them() {
        let entries = BTreeMap::from([("dawn".to_owned(), 1), ("moon".to_owned(), 2)]);
        let next = |name| after(&entries, name).map(String::as_str);
        assert_eq!(next(""), Some("dawn"), "the empty name comes first");
        assert_eq!(next("dawn"), Some("moon"));
        assert_eq!(next("moon"), None);
    }
}
