//! Give the figure tests the native export samples without changing the CLI.

use figlab_core::store::{OnConflict, Store};
use figlab_graph::Graph;
use figlab_io::{FileMetadata, import_csv};
use figlab_runner::points::{export_resolution, select_lines};
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let mut store = Store::default();
    let file = FileMetadata {
        name: "fixture.csv",
        modified_ms: 0,
    };
    let csv = import_csv(&mut store, io::stdin().lock(), file, OnConflict::Reject).unwrap();
    let [x, y] = csv.columns.as_slice() else {
        panic!("expected the two M2 columns");
    };
    let graph = Graph::new("fig1", "60mm", "45mm").unwrap();
    let resolution = export_resolution(graph.size.plot_width.pt());
    let lines = select_lines(&store, &[(x, y)], resolution).unwrap();
    let mut output = io::stdout().lock();
    for value in lines[0].as_flattened() {
        output.write_all(&value.to_le_bytes())?;
    }
    Ok(())
}
