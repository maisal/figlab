//! Emit the complete reference results as little-endian bytes.
mod suite;
use std::io::Write;

fn main() {
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&suite::reference()).unwrap();
    stdout.write_all(&suite::gaussian()).unwrap();
}
