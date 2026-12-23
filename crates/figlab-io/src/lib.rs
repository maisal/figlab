//! File input and output for figlab: CSV detection and import, `.npy`, and
//! the project storage format.

pub mod detect;
mod import;
pub mod load;
mod names;
pub mod npy;
pub mod project;

pub use import::{FileMetadata, ImportError, ImportedCsv, import_csv};

pub use names::{column_names, file_names};
