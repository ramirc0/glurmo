//! The busy replay's last state and the miami theme, as the server sends them.

use glurmo_model::Snapshot;
use glurmo_model::theme::Theme;

/// The busy fixture's last snapshot, served by `glurmo serve --replay`.
pub fn busy() -> Snapshot {
    serde_json::from_str(include_str!("../tests/fixtures/busy-snapshot.json")).unwrap()
}

/// The miami theme, as `/api/themes/miami` sends it.
pub fn miami() -> Theme {
    serde_json::from_str(include_str!("../tests/fixtures/miami.json")).unwrap()
}
