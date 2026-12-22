//! File input and output for figlab: CSV detection and import, `.npy`, and
//! the project storage format.

mod import;

pub use import::{FileMetadata, ImportError, ImportedCsv, import_csv};
