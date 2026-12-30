fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    #[cfg(feature = "slint-ui")]
    slint_build::compile("ui/app.slint").expect("compile Slint UI");
}
