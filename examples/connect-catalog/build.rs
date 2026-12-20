fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=catalog");
    println!("cargo:rerun-if-changed=buf.yaml");
    connectrpc_build::Config::new()
        .use_buf()
        .files(&["catalog/v1/catalog.proto"])
        .include_file("_connectrpc.rs")
        .compile()?;
    Ok(())
}
