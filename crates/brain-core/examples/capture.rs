fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let store = brain_core::Store::open(&dir)?;
    let n = store.create_link(&std::env::args().nth(2).expect("url"), None, "", None)?;
    brain_core::run_capture_worker(&dir)?;
    let mut node = store.node(&n.id)?.unwrap();
    let content = node.content.take();
    println!("{node:#?}");
    match content {
        Some(text) => println!("content: {} chars, starts {:?}", text.chars().count(), text.chars().take(200).collect::<String>()),
        None => println!("content: none"),
    }
    Ok(())
}
