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

/// Why `name` cannot be a file name, if it cannot. Names stay to letters, digits, `-` and `_`, so
/// they need no quoting in an address or a shell.
///
/// # Examples
///
/// ```
/// use glurmo_model::library::file_name_problem;
///
/// assert_eq!(file_name_problem("tv-lab_2"), None);
/// assert!(file_name_problem("../tv").is_some());
/// ```
pub fn file_name_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Give it a file name.".to_owned());
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (!name.chars().all(plain))
        .then(|| format!("{name:?} has characters other than letters, digits, - and _."))
}

/// A file name made from a display name, such as `rose-pine-dawn` from `Rosé Pine Dawn`.
///
/// # Examples
///
/// ```
/// use glurmo_model::library::file_name_for;
///
/// assert_eq!(file_name_for("Rosé Pine Dawn"), "rose-pine-dawn");
/// ```
pub fn file_name_for(name: &str) -> String {
    let mut file = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            file.push(c);
        } else if let Some(plain) = unaccented(c) {
            file.push_str(plain);
        } else if !file.is_empty() && !file.ends_with('-') {
            file.push('-');
        }
    }
    file.trim_end_matches('-').to_owned()
}

/// A lowercase Latin letter with its accent dropped, such as `e` for `é`.
fn unaccented(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' | 'ľ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ß' => "ss",
        'ś' | 'š' | 'ş' => "s",
        'ť' | 'ţ' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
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

    #[test]
    fn file_names_stay_plain() {
        assert_eq!(file_name_problem("tv-lab_2"), None);
        assert!(file_name_problem("").is_some());
        assert!(file_name_problem("../tv").is_some());
        assert!(file_name_problem("my tv").is_some());
    }

    #[test]
    fn display_names_become_file_names() {
        assert_eq!(file_name_for("Rosé Pine Dawn"), "rose-pine-dawn");
        assert_eq!(file_name_for("ÉCOLE Straße"), "ecole-strasse");
        assert_eq!(file_name_for("  Gruvbox (dark)  "), "gruvbox-dark");
        assert_eq!(file_name_for("---"), "");
    }
}
