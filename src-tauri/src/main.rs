use std::error::Error;

mod accounts;
mod injection;

fn main() -> Result<(), Box<dyn Error>> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            accounts::get_accounts,
            accounts::add_account,
            accounts::select_account,
            accounts::remove_account
        ])
        .setup(|app| accounts::setup(app).map_err(|error| Box::new(error) as Box<dyn Error>))
        .run(tauri::generate_context!())?;

    Ok(())
}
