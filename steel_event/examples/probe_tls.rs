//! Temporary: does the app's own HTTPS client trust a given URL?
fn main() {
    let url = std::env::args().nth(1).expect("usage: probe_tls <url>");
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        match steel_event::http_client::client().get(&url).send().await {
            Ok(r) => println!("OK {} {}", r.status(), r.text().await.unwrap_or_default()),
            Err(e) => println!("ERR {e}\nsource chain:\n{:?}", std::error::Error::source(&e)),
        }
    });
}
