// Glide 2.x games import stdcall-decorated names (`_grXxx@N`). Rust exports the
// plain symbols; glide2x.def lists the decorated names to export as well. Only
// relevant for the Windows/Wine PE build.
fn main() {
    println!("cargo:rerun-if-changed=glide2x.def");
    let def = format!("{}/glide2x.def", env!("CARGO_MANIFEST_DIR"));
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    if var("CARGO_CFG_TARGET_ENV") != "msvc" {
        // MinGW's linker takes the .def as an input file.
        println!("cargo:rustc-cdylib-link-arg={def}");
        return;
    }
    // link.exe accepts a single .def and rustc already passes its own, so add
    // the missing names one by one. On x86 rustc exports only the decorated
    // name, which is the symbol itself; elsewhere only the plain one.
    let x86 = var("CARGO_CFG_TARGET_ARCH") == "x86";
    let text = std::fs::read_to_string(&def).expect("read glide2x.def");
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or_default();
        if let Some((decorated, plain)) = line.split_once('=') {
            let (decorated, plain) = (decorated.trim(), plain.trim());
            let (name, symbol) = if x86 {
                (plain, decorated)
            } else {
                (decorated, plain)
            };
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={symbol}");
        }
    }
}
