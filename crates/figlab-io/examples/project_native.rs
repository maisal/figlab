//! Emit the native round trip for comparison with the test wasm module.

mod project_fixture;

fn main() {
    println!("{}", project_fixture::round_trip());
}
