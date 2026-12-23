// Glide 3.x games import plain names (`grDrawTriangle`). MinGW builds export
// them as they are, but for x86 MSVC rustc exports only the stdcall-decorated
// symbols, so ask link.exe for each plain name in glide3x.def. The linker finds
// the decorated symbol for an undecorated name by itself.
fn main() {
    println!("cargo:rerun-if-changed=glide3x.def");
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_ENV") != "msvc" || var("CARGO_CFG_TARGET_ARCH") != "x86" {
        return;
    }
    let def = format!("{}/glide3x.def", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&def).expect("read glide3x.def");
    let names = text
        .lines()
        .map(|line| line.split(';').next().unwrap_or_default().trim())
        .skip_while(|&line| line != "EXPORTS")
        .skip(1)
        .filter(|line| !line.is_empty());
    for name in names {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
