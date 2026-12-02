fn main() {
    println!(
        "cargo:rustc-env=BEALE_GUEST_TARGET={}",
        std::env::var("TARGET").expect("Cargo target")
    );
}
