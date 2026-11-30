//! Write the twelve synthetic Word documents (pc_core::docx::compare::fixtures)
//! into a folder: `cargo run -p pc-core --example docx_fixtures -- <dir>`.

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: docx_fixtures <dir>"));
    std::fs::create_dir_all(&dir).expect("folder");
    for (name, bytes) in pc_core::docx::compare::fixtures::all() {
        std::fs::write(dir.join(name), bytes).expect("write");
    }
    println!("{}", dir.display());
}
