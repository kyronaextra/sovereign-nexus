//! Writes Rust prost/tonic code for nexus.proto and lumina.proto into shared-proto/generated/rust.
//! Server stubs use JANUS's strict W4Roman codec (crate::parser::StrictCodec), so every gRPC request
//! JANUS receives goes through the strict deserializer before any handler runs.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::args().nth(1).unwrap_or_else(|| "../..".into());
    let out = format!("{root}/generated/rust");
    std::fs::create_dir_all(&out)?;
    tonic_build::configure()
        .build_server(true)
        .build_client(false)
        .codec_path("crate::parser::StrictCodec")
        .out_dir(&out)
        .compile_protos(
            &[
                format!("{root}/nexus.proto"),
                format!("{root}/lumina.proto"),
            ],
            std::slice::from_ref(&root),
        )?;
    println!("wrote {out}");
    Ok(())
}
