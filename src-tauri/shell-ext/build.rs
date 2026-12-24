fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // o COM acha `DllGetClassObject` e `DllCanUnloadNow` por nome; o Rust não as declara PRIVATE
        println!("cargo:rustc-cdylib-link-arg=/IGNORE:4104");
    }
}
