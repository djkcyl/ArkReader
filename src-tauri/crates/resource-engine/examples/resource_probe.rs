use anyhow::{ensure, Result};
use arkreader_resource_engine::engine::Engine;
use std::{path::PathBuf, time::Duration};
#[tokio::main]
async fn main() -> Result<()> {
    let data = PathBuf::from(std::env::args().nth(1).expect("library path"));
    let root = PathBuf::from(std::env::args().nth(2).expect("runtime directory"));
    std::fs::create_dir_all(&root)?;
    let engine = Engine::new(data, root)?;
    let job = engine.start(false)?;
    while job.running() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let result = job.snapshot(false);
    ensure!(result["state"] == "completed", "{result}");
    println!("Resource verification server ready");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:59280").await?;
    axum::serve(listener, arkreader_resource_engine::api::router(engine)).await?;
    Ok(())
}
