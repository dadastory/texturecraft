use serde::Deserialize;

/// A folder the user added in the desktop app's Settings > Libraries: its name and path
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LibraryLocation {
    pub name: String,
    pub path: String,
}
