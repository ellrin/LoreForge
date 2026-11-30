//! Compare two .docx part by part (pc_core::docx::compare) and print the report
//! as JSON: `cargo run -p pc-core --example docx_compare -- <a.docx> <b.docx>`.
//! Exit 0 when the same, 1 when not, 2 on an error.

fn main() {
    let mut a = std::env::args().skip(1);
    let (Some(x), Some(y)) = (a.next(), a.next()) else {
        eprintln!("usage: docx_compare <a.docx> <b.docx>");
        std::process::exit(2);
    };
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| { eprintln!("{p}: {e}"); std::process::exit(2) });
    match pc_core::docx::compare::compare(&read(&x), &read(&y)) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
            std::process::exit(if r.same { 0 } else { 1 });
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}
