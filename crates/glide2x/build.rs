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
    // link.exe accepts a single .def and rustc already passes its own, so
    // export both names one by one. Listing only the name rustc leaves out
    // would not do: link.exe then drops rustc's export of the same symbol.
    let x86 = var("CARGO_CFG_TARGET_ARCH") == "x86";
    let text = std::fs::read_to_string(&def).expect("read glide2x.def");
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or_default();
        if let Some((decorated, plain)) = line.split_once('=') {
            let (decorated, plain) = (decorated.trim(), plain.trim());
            // Only x86 decorates the symbol itself.
            let symbol = if x86 { decorated } else { plain };
            for name in [decorated, plain] {
                println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={symbol}");
            }
        }
    }
}
