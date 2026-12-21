use std::env;
use std::fs;
use std::path::Path;

fn collect(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect(&p, base, out);
            } else if p.is_file() {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                out.push((rel, p.to_string_lossy().replace('\\', "/")));
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap();
    let assets = Path::new(&manifest).join("assets");
    let mut files = Vec::new();
    collect(&assets, &assets, &mut files);
    files.sort();
    let mut code = String::from("pub fn asset_bytes(path: &str) -> Option<&'static [u8]> {\n    match path {\n");
    for (rel, abs) in &files {
        code.push_str(&format!("        {:?} => Some(include_bytes!({:?})),\n", rel, abs));
    }
    code.push_str("        _ => None,\n    }\n}\n");
    let out_dir = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out_dir).join("assets_gen.rs"), code).unwrap();
}
