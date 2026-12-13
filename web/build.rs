//! Compile games/*.ring to bytecode at build time, so the wasm carries no compiler.
use std::{env, fs, path::Path};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../games");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<_> = fs::read_dir(&dir).expect("games dir").filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ring")).collect();
    names.sort();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    let mut list = String::from("pub const GAMES: &[(&str, &[u8])] = &[\n");
    for p in names {
        println!("cargo:rerun-if-changed={}", p.display());
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        let prog = ringcc::compile(&fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        fs::write(out.join(format!("{name}.bin")), prog.to_bytes()).unwrap();
        list += &format!("    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.bin\"))),\n");
    }
    list += "];\n";
    fs::write(out.join("games.rs"), list).unwrap();
}
