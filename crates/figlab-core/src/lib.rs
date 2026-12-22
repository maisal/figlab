//! Arrays, coordinates, arithmetic, and fitting for figlab.
//!
//! This crate does no I/O. The browser (wasm) and the command line (native)
//! use the same code, so both give bit-identical results.

pub mod aggregate;
pub mod array;
pub mod data;
pub mod fit;
pub mod line;
pub mod math;
pub mod names;
pub mod shaped;
pub mod store;
