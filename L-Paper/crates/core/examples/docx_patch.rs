//! Carry an edit into the original (pc_core::docx::patch) and write the result:
//! `cargo run -p pc-core --example docx_patch -- <original> <baseline> <edited> <out>`.
//! Prints what was carried, or why it could not be (exit 1).

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() != 4 {
        eprintln!("usage: docx_patch <original> <baseline> <edited> <out>");
        std::process::exit(2);
    }
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| { eprintln!("{p}: {e}"); std::process::exit(2) });
    match pc_core::docx::patch::patch(&read(&a[0]), &read(&a[1]), &read(&a[2])) {
        Ok(p) => {
            std::fs::write(&a[3], &p.bytes).expect("write");
            println!("{}", serde_json::to_string(&p).unwrap());
        }
        Err(r) => {
            println!("refused: {}", r.join(" / "));
            std::process::exit(1);
        }
    }
}
