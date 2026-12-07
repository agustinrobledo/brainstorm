fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let store = brain_core::Store::open(&dir)?;
    let n = store.create_link(&std::env::args().nth(2).expect("url"), None, "", None)?;
    brain_core::run_capture_worker(&dir)?;
    println!("{:#?}", store.node(&n.id)?.unwrap());
    Ok(())
}
