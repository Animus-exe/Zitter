//! Run with `cargo run -p zitter-api --example timeline -- ESA` or pass a post URL.
use zitter_api::{FxTwitter, Reader, Source, reader};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let page = if let Some(id) = reader::id_from_link(&args) {
        FxTwitter::new()?.conversation_page(&id, None).await?
    } else {
        let accounts = reader::handles(&args)?;
        let (page, failed) = Reader::Public.page(Source::Home, &accounts, None).await?;
        if !failed.is_empty() {
            eprintln!("Could not load {}", failed.join(", "));
        }
        page
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&page).map_err(|e| e.to_string())?
    );
    Ok(())
}
