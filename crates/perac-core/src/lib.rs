//! Pure domain library for the PerAc control plane and harness manager.

pub mod budget;
pub mod catalog;
pub mod checks;
pub mod index;
pub mod profiles;
pub mod text;
pub mod workspace;

pub use budget::{BudgetItem, Collision, ProfileBudget};
pub use catalog::{Asset, AssetType, Catalog};
pub use checks::{CheckReport, Finding, Severity};
pub use index::{IndexRow, IndexTable, Status};
pub use profiles::Profile;
pub use workspace::{HARNESS_NAMES, Workspace, parse_frontmatter};

/// Errors returned by `perac-core` operations.
#[derive(Debug, thiserror::Error)]
pub enum PeracError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml decode error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("toml encode error: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("path \"{0}\" escapes workspace root or is invalid")]
    PathConfinement(String),
    #[error("unknown status \"{0}\" — expected active, trial, deprecated")]
    InvalidStatus(String),
    #[error("{0}")]
    Profile(String),
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    Provider(String),
    #[error("{0}")]
    Other(String),
}
