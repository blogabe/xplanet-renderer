fn main() {
    println!("cargo:rerun-if-env-changed=CSPICE_LIB_DIR");
    if let Some(path) = std::env::var_os("CSPICE_LIB_DIR") {
        println!(
            "cargo:rustc-link-search=native={}",
            std::path::Path::new(&path).display()
        );
    }
    println!("cargo:rustc-link-lib=static=cspice");
}
