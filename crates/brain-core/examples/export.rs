//! Exports the open board of a brain folder, the way the app's board menu does:
//! `cargo run -p brain-core --example export -- <brain dir> <md|png|pdf> <out>`.
//! For md, `out` is the folder the export goes into.
use brain_core::export::{self, Picture};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, dir, format, out] = args.as_slice() else { anyhow::bail!("usage: export <brain dir> <md|png|pdf> <out>") };
    let store = brain_core::Store::open(dir.as_ref())?;
    let graph = store.graph()?;
    let out = std::path::Path::new(out);
    match format.as_str() {
        "md" => println!("{}", export::to_markdown(&graph, "Board", out)?.display()),
        "png" => export::to_picture(&graph, out, Picture::Png)?,
        "pdf" => export::to_picture(&graph, out, Picture::Pdf)?,
        other => anyhow::bail!("unknown format {other}"),
    }
    Ok(())
}
