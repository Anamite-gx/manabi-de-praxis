fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    // Adds the icon and version details with whichever resource compiler the toolchain has.
    embed_resource::compile("assets/app.rc", embed_resource::NONE).manifest_optional().unwrap();
}
