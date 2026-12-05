use std::{
    collections::HashSet,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State, Webview};
use tauri_plugin_dialog::DialogExt;
use thiserror::Error;
use uuid::Uuid;

use crate::accounts::{self, AppError, AppState};

const MAX_SOURCE_BYTES: usize = 25 * 1024 * 1024;
const MAX_IMAGE_PIXELS: u64 = 40_000_000;
const MAX_BACKGROUND_WIDTH: u32 = 1920;
const MAX_BACKGROUND_HEIGHT: u32 = 1080;
const MAX_EXPORT_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_PRESET: &str = "aurora";

#[derive(Debug, Error)]
pub enum AppearanceError {
    #[error("Appearance settings are invalid.")]
    InvalidSettings,
    #[error("The selected image is not a supported PNG, JPEG, or WebP image.")]
    InvalidImage,
    #[error("The selected image exceeds the supported size limit.")]
    ImageTooLarge,
    #[error("The appearance JSON file exceeds the supported size limit.")]
    AppearanceFileTooLarge,
    #[error("The background image could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("The appearance file could not be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The appearance file contains invalid image data.")]
    InvalidExportImage,
    #[error("The appearance update failed and temporary image cleanup also failed: {0}")]
    RollbackFailed(String),
    #[error("The background image identifier is invalid.")]
    InvalidImageId,
    #[error("The image dialog returned an invalid path: {0}")]
    InvalidDialogPath(String),
    #[error(
        "All 25 theme slots are in use. Delete a custom theme before editing a built-in theme."
    )]
    ThemeLibraryFull,
}

#[derive(Debug, Error)]
pub enum AppearanceCommandError {
    #[error(transparent)]
    App(#[from] AppError),
    #[error(transparent)]
    Appearance(#[from] AppearanceError),
    #[error("Local appearance file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Appearance JSON could not be processed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Tauri operation failed: {0}")]
    Tauri(#[from] tauri::Error),
}

impl Serialize for AppearanceCommandError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceSettings {
    pub theme: String,
    pub accent: String,
    pub colors: AppearanceColorOverrides,
    pub font_size: String,
    pub density: String,
    pub corner_radius: u8,
    pub surface: String,
    pub tile_opacity: u8,
    pub background: BackgroundSettings,
    pub tiles: Vec<TileSettings>,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_owned(),
            accent: "#6E7BF2".to_owned(),
            colors: AppearanceColorOverrides::default(),
            font_size: "medium".to_owned(),
            density: "comfortable".to_owned(),
            corner_radius: 22,
            surface: "glass".to_owned(),
            tile_opacity: 90,
            background: BackgroundSettings::default(),
            tiles: default_tiles(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceColorOverrides {
    pub page: Option<String>,
    pub surface: Option<String>,
    pub surface_raised: Option<String>,
    pub text: Option<String>,
    pub text_muted: Option<String>,
    pub border: Option<String>,
    pub topbar: Option<String>,
    pub topbar_text: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceThemeSlot {
    pub id: String,
    pub name: String,
    pub built_in: bool,
    pub settings: AppearanceSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceLibrary {
    pub active_theme_id: String,
    pub themes: Vec<AppearanceThemeSlot>,
}

impl AppearanceLibrary {
    pub(crate) fn from_existing(settings: Option<AppearanceSettings>) -> Self {
        let mut themes = vec![builtin_theme("builtin-light", "Light", "light")];
        themes.push(builtin_theme("builtin-dark", "Dark", "dark"));
        let active_theme_id = if let Some(settings) = settings {
            let id = Uuid::new_v4().to_string();
            themes.push(AppearanceThemeSlot {
                id: id.clone(),
                name: "My theme".to_owned(),
                built_in: false,
                settings,
            });
            id
        } else {
            "builtin-light".to_owned()
        };
        Self {
            active_theme_id,
            themes,
        }
    }

    pub(crate) fn active_settings(&self) -> Option<&AppearanceSettings> {
        self.themes
            .iter()
            .find(|theme| theme.id == self.active_theme_id)
            .map(|theme| &theme.settings)
    }

    pub(crate) fn update_active_settings(
        &mut self,
        settings: AppearanceSettings,
    ) -> Result<(), AppearanceError> {
        let Some(index) = self
            .themes
            .iter()
            .position(|theme| theme.id == self.active_theme_id)
        else {
            return Err(AppearanceError::InvalidSettings);
        };
        if self.themes[index].built_in {
            if self.themes.len() >= 25 {
                return Err(AppearanceError::ThemeLibraryFull);
            }
            let id = Uuid::new_v4().to_string();
            let name = format!("{} copy", self.themes[index].name);
            self.themes.push(AppearanceThemeSlot {
                id: id.clone(),
                name,
                built_in: false,
                settings,
            });
            self.active_theme_id = id;
        } else {
            self.themes[index].settings = settings;
        }
        Ok(())
    }
}

impl Default for AppearanceLibrary {
    fn default() -> Self {
        Self::from_existing(None)
    }
}

fn builtin_theme(id: &str, name: &str, mode: &str) -> AppearanceThemeSlot {
    let mut settings = AppearanceSettings::default();
    settings.theme = mode.to_owned();
    settings.background.preset = "none".to_owned();
    settings.background.dim = 0;
    AppearanceThemeSlot {
        id: id.to_owned(),
        name: name.to_owned(),
        built_in: true,
        settings,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundSettings {
    pub preset: String,
    pub image_id: Option<String>,
    pub fit: String,
    pub blur: u8,
    pub dim: u8,
    pub tint: String,
    pub tint_opacity: u8,
}

impl Default for BackgroundSettings {
    fn default() -> Self {
        Self {
            preset: DEFAULT_PRESET.to_owned(),
            image_id: None,
            fit: "cover".to_owned(),
            blur: 0,
            dim: 12,
            tint: "#6E7BF2".to_owned(),
            tint_opacity: 0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TileSettings {
    pub id: String,
    pub visible: bool,
    pub size: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceResponse {
    pub settings: AppearanceSettings,
    pub library: AppearanceLibrary,
    pub background_data_url: Option<String>,
    pub background_error: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppearanceExport {
    version: u8,
    settings: AppearanceSettings,
    background_image_base64: Option<String>,
}

#[tauri::command]
pub async fn get_appearance(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<AppearanceResponse, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    let library = state.appearance_library(id).await?;
    let settings = state.appearance_settings(id).await?;
    let data_dir = app.path().app_local_data_dir()?;
    Ok(read_response(&data_dir, id, settings, library))
}

#[tauri::command]
pub async fn set_appearance(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    settings: AppearanceSettings,
) -> Result<AppearanceResponse, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    validate_settings(&settings)?;
    state.account_url(id).await?;
    let previous = state.appearance_settings(id).await?;
    state.set_appearance_settings(id, settings).await?;
    if let Some(image_id) = previous.background.image_id.as_deref() {
        remove_image_if_unreferenced(&app.path().app_local_data_dir()?, id, image_id, &state)
            .await?;
    }
    let library = state.appearance_library(id).await?;
    let updated = state.appearance_settings(id).await?;
    Ok(read_response(
        &app.path().app_local_data_dir()?,
        id,
        updated,
        library,
    ))
}

#[tauri::command]
pub async fn set_appearance_library(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    library: AppearanceLibrary,
) -> Result<AppearanceResponse, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    state.account_url(id).await?;
    validate_library(&library)?;
    let previous = state.appearance_library(id).await?;
    state.set_appearance_library(id, library.clone()).await?;
    let data_dir = app.path().app_local_data_dir()?;
    for image_id in theme_image_ids(&previous) {
        remove_image_if_unreferenced(&data_dir, id, &image_id, &state).await?;
    }
    let settings = state.appearance_settings(id).await?;
    Ok(read_response(&data_dir, id, settings, library))
}

#[tauri::command]
pub async fn import_background_image(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<AppearanceResponse>, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    state.account_url(id).await?;
    let Some(selected) = app
        .dialog()
        .file()
        .add_filter("Background images", &["png", "jpg", "jpeg", "webp"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|error| AppearanceError::InvalidDialogPath(error.to_string()))?;
    let file_size = fs::metadata(&selected)?.len();
    if file_size > MAX_SOURCE_BYTES as u64 {
        return Err(AppearanceError::ImageTooLarge.into());
    }
    let bytes = fs::read(&selected)?;
    let normalized = normalize_image(&bytes)?;
    let new_image_id = Uuid::new_v4().to_string();
    let data_dir = app.path().app_local_data_dir()?;
    let new_path = image_path(&data_dir, id, &new_image_id)?;
    if let Some(parent) = new_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&new_path, &normalized)?;

    let mut settings = state.appearance_settings(id).await?;
    let old_image_id = settings.background.image_id.replace(new_image_id);
    settings.background.preset = "image".to_owned();
    if let Err(error) = state.set_appearance_settings(id, settings.clone()).await {
        if let Err(cleanup_error) = fs::remove_file(&new_path) {
            if cleanup_error.kind() != std::io::ErrorKind::NotFound {
                return Err(
                    AppearanceError::RollbackFailed(format!("{error}; {cleanup_error}")).into(),
                );
            }
        }
        return Err(error.into());
    }
    if let Some(image_id) = old_image_id.as_deref() {
        remove_image_if_unreferenced(&data_dir, id, image_id, &state).await?;
    }
    let library = state.appearance_library(id).await?;
    let settings = state.appearance_settings(id).await?;
    Ok(Some(read_response(&data_dir, id, settings, library)))
}

#[tauri::command]
pub async fn remove_background_image(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<AppearanceResponse, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    state.account_url(id).await?;
    let mut settings = state.appearance_settings(id).await?;
    let old_image_id = settings.background.image_id.take();
    settings.background.preset = "none".to_owned();
    state.set_appearance_settings(id, settings.clone()).await?;
    let data_dir = app.path().app_local_data_dir()?;
    if let Some(image_id) = old_image_id.as_deref() {
        remove_image_if_unreferenced(&data_dir, id, image_id, &state).await?;
    }
    let library = state.appearance_library(id).await?;
    let settings = state.appearance_settings(id).await?;
    Ok(read_response(&data_dir, id, settings, library))
}

#[tauri::command]
pub async fn export_appearance(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    include_image: bool,
) -> Result<bool, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    state.account_url(id).await?;
    let mut settings = state.appearance_settings(id).await?;
    let data_dir = app.path().app_local_data_dir()?;
    let background_image_base64 = if include_image {
        if let Some(image_id) = settings.background.image_id.as_deref() {
            Some(STANDARD.encode(read_background_bytes(&data_dir, id, image_id)?))
        } else {
            None
        }
    } else {
        settings.background.image_id = None;
        if settings.background.preset == "image" {
            settings.background.preset = DEFAULT_PRESET.to_owned();
        }
        None
    };
    let export = AppearanceExport {
        version: 1,
        settings,
        background_image_base64,
    };
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .set_file_name("wilma-appearance.json")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path
        .into_path()
        .map_err(|error| AppearanceError::InvalidDialogPath(error.to_string()))?;
    let serialized = serde_json::to_vec_pretty(&export)?;
    fs::write(path, serialized)?;
    Ok(true)
}

#[tauri::command]
pub async fn import_appearance(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    include_image: bool,
) -> Result<Option<AppearanceResponse>, AppearanceCommandError> {
    accounts::ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    state.account_url(id).await?;
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Appearance JSON", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = path
        .into_path()
        .map_err(|error| AppearanceError::InvalidDialogPath(error.to_string()))?;
    if fs::metadata(&path)?.len() > MAX_EXPORT_BYTES as u64 {
        return Err(AppearanceError::AppearanceFileTooLarge.into());
    }
    let bytes = fs::read(path)?;
    let mut export: AppearanceExport = serde_json::from_slice(&bytes)?;
    if export.version != 1 {
        return Err(AppearanceError::InvalidSettings.into());
    }
    let data_dir = app.path().app_local_data_dir()?;
    let imported_image = if include_image {
        if let Some(encoded) = export.background_image_base64.take() {
            if encoded.len() > MAX_SOURCE_BYTES.saturating_mul(2) {
                return Err(AppearanceError::ImageTooLarge.into());
            }
            let image_bytes = STANDARD
                .decode(encoded)
                .map_err(|_| AppearanceError::InvalidExportImage)?;
            Some(normalize_image(&image_bytes).map_err(|_| AppearanceError::InvalidExportImage)?)
        } else {
            None
        }
    } else {
        None
    };
    let new_image_id = imported_image.as_ref().map(|_| Uuid::new_v4().to_string());
    if let Some(image_id) = new_image_id.as_ref() {
        export.settings.background.image_id = Some(image_id.clone());
        export.settings.background.preset = "image".to_owned();
    } else {
        export.settings.background.image_id = None;
        if export.settings.background.preset == "image" {
            export.settings.background.preset = "none".to_owned();
        }
    }
    validate_settings(&export.settings)?;
    if let (Some(image_id), Some(image_bytes)) = (new_image_id.as_ref(), imported_image) {
        let destination = image_path(&data_dir, id, image_id)?;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(destination, image_bytes)?;
    }
    let old_settings = state.appearance_settings(id).await?;
    let old_image_id = old_settings.background.image_id;
    if let Err(error) = state
        .set_appearance_settings(id, export.settings.clone())
        .await
    {
        if let Some(image_id) = new_image_id.as_deref() {
            if let Err(cleanup_error) = remove_image(&data_dir, id, image_id) {
                return Err(
                    AppearanceError::RollbackFailed(format!("{error}; {cleanup_error}")).into(),
                );
            }
        }
        return Err(error.into());
    }
    if let Some(image_id) = old_image_id.as_deref() {
        remove_image_if_unreferenced(&data_dir, id, image_id, &state).await?;
    }
    let library = state.appearance_library(id).await?;
    let settings = state.appearance_settings(id).await?;
    Ok(Some(read_response(&data_dir, id, settings, library)))
}

pub(crate) fn remove_account_assets(
    data_dir: &Path,
    account_id: Uuid,
) -> Result<(), AppearanceError> {
    let account_dir = data_dir.join("appearance").join(account_id.to_string());
    match fs::remove_dir_all(account_dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppearanceError::Io(error)),
    }
}

fn default_tiles() -> Vec<TileSettings> {
    [
        "schedule",
        "messages",
        "homework",
        "exams",
        "grades",
        "attendance",
        "announcements",
        "courses",
    ]
    .into_iter()
    .map(|id| TileSettings {
        id: id.to_owned(),
        visible: true,
        size: "medium".to_owned(),
    })
    .collect()
}

pub(crate) fn validate_settings(settings: &AppearanceSettings) -> Result<(), AppearanceError> {
    let valid_color = |color: &str| {
        color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    let tile_ids = [
        "schedule",
        "messages",
        "homework",
        "exams",
        "grades",
        "attendance",
        "announcements",
        "courses",
    ];
    let mut seen = std::collections::HashSet::new();
    if !["light", "dark", "system"].contains(&settings.theme.as_str())
        || !valid_color(&settings.accent)
        || [
            &settings.colors.page,
            &settings.colors.surface,
            &settings.colors.surface_raised,
            &settings.colors.text,
            &settings.colors.text_muted,
            &settings.colors.border,
            &settings.colors.topbar,
            &settings.colors.topbar_text,
        ]
        .into_iter()
        .flatten()
        .any(|color| !valid_color(color))
        || !["small", "medium", "large"].contains(&settings.font_size.as_str())
        || !["compact", "comfortable", "large"].contains(&settings.density.as_str())
        || !(8..=36).contains(&settings.corner_radius)
        || !["glass", "solid"].contains(&settings.surface.as_str())
        || !(78..=100).contains(&settings.tile_opacity)
        || ![
            "aurora", "sunset", "meadow", "ocean", "cream", "slate", "image", "none",
        ]
        .contains(&settings.background.preset.as_str())
        || !["cover", "contain", "tile"].contains(&settings.background.fit.as_str())
        || settings.background.blur > 24
        || settings.background.dim > 60
        || !valid_color(&settings.background.tint)
        || settings.background.tint_opacity > 60
        || settings.tiles.len() != tile_ids.len()
        || settings.tiles.iter().any(|tile| {
            !tile_ids.contains(&tile.id.as_str())
                || !seen.insert(tile.id.as_str())
                || !["small", "medium", "large"].contains(&tile.size.as_str())
        })
    {
        return Err(AppearanceError::InvalidSettings);
    }
    if let Some(image_id) = settings.background.image_id.as_deref() {
        parse_image_id(image_id)?;
    }
    Ok(())
}

pub(crate) fn validate_library(library: &AppearanceLibrary) -> Result<(), AppearanceError> {
    if !(2..=25).contains(&library.themes.len()) {
        return Err(AppearanceError::InvalidSettings);
    }

    let mut ids = HashSet::with_capacity(library.themes.len());
    let mut has_light = false;
    let mut has_dark = false;
    for theme in &library.themes {
        let name = theme.name.trim();
        if name.is_empty()
            || name.chars().count() > 48
            || name.chars().any(char::is_control)
            || theme.id.is_empty()
            || theme.id.len() > 36
            || !theme
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || !ids.insert(theme.id.as_str())
        {
            return Err(AppearanceError::InvalidSettings);
        }

        match theme.id.as_str() {
            "builtin-light" => {
                has_light = true;
                if theme != &builtin_theme("builtin-light", "Light", "light") {
                    return Err(AppearanceError::InvalidSettings);
                }
            }
            "builtin-dark" => {
                has_dark = true;
                if theme != &builtin_theme("builtin-dark", "Dark", "dark") {
                    return Err(AppearanceError::InvalidSettings);
                }
            }
            _ if theme.built_in => return Err(AppearanceError::InvalidSettings),
            _ => {}
        }
        validate_settings(&theme.settings)?;
    }

    if !has_light || !has_dark || !ids.contains(library.active_theme_id.as_str()) {
        return Err(AppearanceError::InvalidSettings);
    }
    Ok(())
}

fn normalize_image(bytes: &[u8]) -> Result<Vec<u8>, AppearanceError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(AppearanceError::ImageTooLarge);
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| AppearanceError::InvalidImage)?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(AppearanceError::InvalidImage);
    }
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| AppearanceError::InvalidImage)?;
    if u64::from(width).saturating_mul(u64::from(height)) > MAX_IMAGE_PIXELS {
        return Err(AppearanceError::ImageTooLarge);
    }
    let image = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| AppearanceError::InvalidImage)?
        .decode()
        .map_err(|_| AppearanceError::InvalidImage)?;
    let resized = image.thumbnail(MAX_BACKGROUND_WIDTH, MAX_BACKGROUND_HEIGHT);
    let mut output = Cursor::new(Vec::new());
    resized
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| AppearanceError::InvalidImage)?;
    Ok(output.into_inner())
}

fn read_response(
    data_dir: &Path,
    id: Uuid,
    settings: AppearanceSettings,
    library: AppearanceLibrary,
) -> AppearanceResponse {
    let image_id = settings.background.image_id.as_deref();
    let (background_data_url, background_error) = match image_id {
        Some(image_id) => match read_background_bytes(data_dir, id, image_id) {
            Ok(bytes) => (
                Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes))),
                None,
            ),
            Err(error) => (None, Some(error.to_string())),
        },
        None => (None, None),
    };
    AppearanceResponse {
        settings,
        library,
        background_data_url,
        background_error,
    }
}

fn read_background_bytes(
    data_dir: &Path,
    account_id: Uuid,
    image_id: &str,
) -> Result<Vec<u8>, AppearanceError> {
    let path = image_path(data_dir, account_id, image_id)?;
    let bytes = fs::read(path)?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(AppearanceError::ImageTooLarge);
    }
    normalize_image(&bytes).map_err(|_| AppearanceError::InvalidImage)
}

fn image_path(
    data_dir: &Path,
    account_id: Uuid,
    image_id: &str,
) -> Result<PathBuf, AppearanceError> {
    let image_id = parse_image_id(image_id)?;
    Ok(data_dir
        .join("appearance")
        .join(account_id.to_string())
        .join(format!("{image_id}.png")))
}

fn parse_image_id(image_id: &str) -> Result<Uuid, AppearanceError> {
    Uuid::parse_str(image_id).map_err(|_| AppearanceError::InvalidImageId)
}

fn theme_image_ids(library: &AppearanceLibrary) -> HashSet<String> {
    library
        .themes
        .iter()
        .filter_map(|theme| theme.settings.background.image_id.clone())
        .collect()
}

async fn remove_image_if_unreferenced(
    data_dir: &Path,
    account_id: Uuid,
    image_id: &str,
    state: &AppState,
) -> Result<(), AppearanceCommandError> {
    let library = state.appearance_library(account_id).await?;
    if !library
        .themes
        .iter()
        .any(|theme| theme.settings.background.image_id.as_deref() == Some(image_id))
    {
        remove_image(data_dir, account_id, image_id)?;
    }
    Ok(())
}

fn remove_image(data_dir: &Path, account_id: Uuid, image_id: &str) -> Result<(), AppearanceError> {
    let path = image_path(data_dir, account_id, image_id)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppearanceError::Io(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_image, validate_library, validate_settings, AppearanceError, AppearanceLibrary,
        AppearanceSettings, AppearanceThemeSlot,
    };
    use image::{DynamicImage, GenericImageView, ImageFormat, Rgba};
    use std::io::Cursor;

    #[test]
    fn default_settings_pass_validation() {
        validate_settings(&AppearanceSettings::default()).expect("defaults are valid");
    }

    #[test]
    fn default_theme_library_has_immutable_light_and_dark_presets() {
        let library = AppearanceLibrary::default();
        validate_library(&library).expect("default theme library is valid");
        assert_eq!(library.themes.len(), 2);
        assert_eq!(library.active_theme_id, "builtin-light");
        assert!(library.themes.iter().all(|theme| theme.built_in));
    }

    #[test]
    fn editing_a_builtin_theme_creates_a_custom_copy() {
        let mut library = AppearanceLibrary::default();
        let mut settings = AppearanceSettings::default();
        settings.accent = "#336699".to_owned();
        library
            .update_active_settings(settings.clone())
            .expect("editing the built-in creates a slot");

        assert_ne!(library.active_theme_id, "builtin-light");
        assert!(library.themes[0].built_in);
        assert_eq!(library.themes[0].settings.accent, "#6E7BF2");
        assert_eq!(
            library
                .active_settings()
                .expect("active custom theme")
                .accent,
            settings.accent
        );
        validate_library(&library).expect("built-in remains valid");
    }

    #[test]
    fn theme_library_is_limited_to_twenty_five_slots() {
        let mut library = AppearanceLibrary::default();
        for index in 0..23 {
            library.themes.push(AppearanceThemeSlot {
                id: format!("custom-{index}"),
                name: format!("Custom {index}"),
                built_in: false,
                settings: AppearanceSettings::default(),
            });
        }
        validate_library(&library).expect("25 slots are supported");
        assert!(matches!(
            library.update_active_settings(AppearanceSettings::default()),
            Err(AppearanceError::ThemeLibraryFull)
        ));
        library.themes.push(AppearanceThemeSlot {
            id: "custom-overflow".to_owned(),
            name: "Overflow".to_owned(),
            built_in: false,
            settings: AppearanceSettings::default(),
        });
        assert!(matches!(
            validate_library(&library),
            Err(AppearanceError::InvalidSettings)
        ));
    }

    #[test]
    fn validation_rejects_duplicate_tiles_and_weak_tile_opacity() {
        let mut settings = AppearanceSettings::default();
        settings.tiles[1].id = settings.tiles[0].id.clone();
        assert!(matches!(
            validate_settings(&settings),
            Err(AppearanceError::InvalidSettings)
        ));

        let mut settings = AppearanceSettings::default();
        settings.tile_opacity = 65;
        assert!(matches!(
            validate_settings(&settings),
            Err(AppearanceError::InvalidSettings)
        ));

        let mut settings = AppearanceSettings::default();
        settings.colors.topbar = Some("not-a-color".to_owned());
        assert!(matches!(
            validate_settings(&settings),
            Err(AppearanceError::InvalidSettings)
        ));
    }

    #[test]
    fn imported_images_are_downscaled_and_normalized_to_png() {
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2400,
            1200,
            Rgba([30, 60, 90, 255]),
        ));
        let mut input = Cursor::new(Vec::new());
        image
            .write_to(&mut input, ImageFormat::Png)
            .expect("encode fixture");

        let normalized = normalize_image(input.get_ref()).expect("normalize image");
        let decoded = image::load_from_memory_with_format(&normalized, ImageFormat::Png)
            .expect("decode normalized PNG");
        assert_eq!(decoded.dimensions(), (1920, 960));
    }

    #[test]
    fn unsupported_or_invalid_images_are_rejected() {
        assert!(matches!(
            normalize_image(b"<svg></svg>"),
            Err(AppearanceError::InvalidImage)
        ));
        assert!(matches!(
            normalize_image(b""),
            Err(AppearanceError::InvalidImage)
        ));
    }
}
