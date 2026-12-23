fn main() -> Result<(), Box<dyn std::error::Error>> {
    let json = mxr_protocol::ipc_wire_schema_json()?;
    print!("{json}");
    Ok(())
}
