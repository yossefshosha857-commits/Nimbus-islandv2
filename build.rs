// Puts the icon and the file details (name, author, version) into the exe.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.o");
    let done = Command::new("windres")
        .args(["assets/app.rc", "-O", "coff", "-o"])
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    if done {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=windres was not found, so the exe has no icon");
    }
}
