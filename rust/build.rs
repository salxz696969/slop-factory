//! Packs the page that shows files, `viewer/built`, so that the program has it in itself without growing much.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=viewer/built");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("viewer/built");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut files = Vec::new();
    find(&root, &mut files);
    let name_of = |file: &PathBuf| {
        file.strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/")
    };
    files.sort_by_key(name_of);
    let mut table = String::from("&[\n");
    for (number, file) in files.iter().enumerate() {
        let name = name_of(file);
        let packed = std::fs::File::create(out.join(format!("viewer-{number}.gz"))).unwrap();
        let mut packed = flate2::write::GzEncoder::new(packed, flate2::Compression::new(8));
        packed.write_all(&std::fs::read(file).unwrap()).unwrap();
        packed.finish().unwrap();
        let place = format!("concat!(env!(\"OUT_DIR\"), \"/viewer-{number}.gz\")");
        writeln!(table, "    ({name:?}, include_bytes!({place})),").unwrap();
    }
    table.push_str("]\n");
    std::fs::write(out.join("viewer.rs"), table).unwrap();
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            find(&path, files)
        } else {
            files.push(path)
        }
    }
}
