use std::error::Error;

use thiserror::Error;

const INITIAL_WILMA_URL: &str = "https://helsinki.inschool.fi";

#[derive(Debug, Error)]
enum StartupError {
    #[error("Invalid initial Wilma URL: {0}")]
    InvalidWilmaUrl(#[from] url::ParseError),
    #[error("Could not create the Wilma window: {0}")]
    CreateWindow(#[from] tauri::Error),
}

fn main() -> Result<(), Box<dyn Error>> {
    tauri::Builder::default()
        .setup(|app| {
            let url = INITIAL_WILMA_URL
                .parse::<tauri::Url>()
                .map_err(StartupError::from)?;

            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(url))
                .title("Wilma Desktop")
                .inner_size(1200.0, 800.0)
                .build()
                .map_err(StartupError::from)?;

            Ok(())
        })
        .run(tauri::generate_context!())?;

    Ok(())
}
