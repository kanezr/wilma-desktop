use std::{
    collections::{HashMap, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
};

use tauri::{
    webview::{DownloadEvent, NewWindowResponse},
    AppHandle, Emitter, EventTarget, Manager, WebviewBuilder, Window,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use url::Url;
use uuid::Uuid;

const TRUSTED_PROVIDER_DOMAINS: [&str; 2] = ["suomi.fi", "visma.com"];

type SharedDownloads = Arc<StdMutex<DownloadState>>;

#[derive(Default)]
struct DownloadState {
    by_path: HashMap<PathBuf, PendingDownload>,
    by_url: HashMap<String, VecDeque<PathBuf>>,
}

#[derive(Default)]
struct PendingDownload {
    destination: Option<PathBuf>,
    finished: Option<bool>,
    cancelled: bool,
}

enum DownloadAction {
    Move {
        source: PathBuf,
        destination: PathBuf,
    },
    Discard(PathBuf),
    Failed(PathBuf),
}

pub fn attach_handlers(
    builder: WebviewBuilder<tauri::Wry>,
    window: &Window,
    webview_label: String,
    wilma_origin: String,
) -> WebviewBuilder<tauri::Wry> {
    let app = window.app_handle().clone();
    let navigation_app = app.clone();
    let navigation_origin = wilma_origin.clone();
    let new_window_app = app.clone();
    let new_window_origin = wilma_origin.clone();
    let new_window = window.clone();
    let download_window = window.clone();
    let downloads = Arc::new(StdMutex::new(DownloadState::default()));

    builder
        .on_navigation(move |url| {
            if is_allowed_url(url, &navigation_origin) {
                true
            } else {
                open_external_url(&navigation_app, url);
                false
            }
        })
        .on_new_window(move |url, _features| {
            if is_allowed_url(&url, &new_window_origin) {
                if let Some(webview) = new_window.get_webview(&webview_label) {
                    if webview.navigate(url).is_err() {
                        report_status(
                            &new_window_app,
                            "Could not open this Wilma page in the current view.",
                        );
                    }
                } else {
                    report_status(
                        &new_window_app,
                        "Could not open this Wilma page in the current view.",
                    );
                }
            } else {
                open_external_url(&new_window_app, &url);
            }
            NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| match event {
            DownloadEvent::Requested { url, destination } => begin_download(
                &app,
                &download_window,
                &downloads,
                &wilma_origin,
                &url,
                destination,
            ),
            DownloadEvent::Finished { url, path, success } => {
                finish_download(&app, &downloads, url.as_str(), path, success);
                true
            }
            _ => false,
        })
}

fn is_allowed_url(url: &Url, wilma_origin: &str) -> bool {
    if url.scheme() != "https" || has_embedded_credentials(url) {
        return false;
    }

    let Some(host) = url.host_str() else {
        return false;
    };
    if url.origin().ascii_serialization() == wilma_origin {
        return true;
    }

    url.port_or_known_default() == Some(443)
        && TRUSTED_PROVIDER_DOMAINS
            .iter()
            .any(|domain| is_domain_or_subdomain(host, domain))
}

fn is_domain_or_subdomain(host: &str, domain: &str) -> bool {
    host.eq_ignore_ascii_case(domain)
        || host
            .to_ascii_lowercase()
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn open_external_url(app: &AppHandle, url: &Url) {
    if has_embedded_credentials(url) {
        report_status(
            app,
            "This link contains embedded credentials and was blocked.",
        );
    } else if matches!(url.scheme(), "http" | "https" | "mailto" | "tel")
        && app.opener().open_url(url.as_str(), None::<&str>).is_err()
    {
        report_status(app, "Could not open this link in your default browser.");
    }
}

fn has_embedded_credentials(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

fn begin_download(
    app: &AppHandle,
    window: &Window,
    downloads: &SharedDownloads,
    wilma_host: &str,
    url: &Url,
    destination: &mut PathBuf,
) -> bool {
    if !is_allowed_url(url, wilma_host) {
        open_external_url(app, url);
        return false;
    }

    let suggested_name = suggested_filename(destination);
    let staging_dir = match app.path().app_cache_dir() {
        Ok(path) => path.join("download-staging"),
        Err(_) => {
            report_status(app, "Could not prepare this download.");
            return false;
        }
    };
    if fs::create_dir_all(&staging_dir).is_err() {
        report_status(app, "Could not prepare this download.");
        return false;
    }

    let staging_path = staging_dir.join(format!("{}-{suggested_name}", Uuid::new_v4()));
    *destination = staging_path.clone();
    let url_key = url.as_str().to_owned();
    let mut state = match downloads.lock() {
        Ok(state) => state,
        Err(_) => {
            report_status(app, "Could not prepare this download.");
            return false;
        }
    };
    state
        .by_path
        .insert(staging_path.clone(), PendingDownload::default());
    state
        .by_url
        .entry(url_key.clone())
        .or_default()
        .push_back(staging_path.clone());
    drop(state);

    let callback_app = app.clone();
    let callback_downloads = downloads.clone();
    let callback_path = staging_path.clone();
    let dialog = app
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Save Wilma attachment")
        .set_file_name(suggested_name);
    dialog.save_file(move |selected| {
        let destination = match selected {
            Some(path) => match path.into_path() {
                Ok(path) => Some(path),
                Err(_) => {
                    report_status(&callback_app, "Could not use the selected save location.");
                    None
                }
            },
            None => None,
        };
        complete_save_dialog(
            &callback_app,
            &callback_downloads,
            &url_key,
            &callback_path,
            destination,
        );
    });

    true
}

fn finish_download(
    app: &AppHandle,
    downloads: &SharedDownloads,
    url: &str,
    finished_path: Option<PathBuf>,
    success: bool,
) {
    let mut state = match downloads.lock() {
        Ok(state) => state,
        Err(_) => {
            report_status(app, "Could not finish processing this download.");
            return;
        }
    };
    let staging_path = finished_path
        .filter(|path| state.by_path.contains_key(path))
        .or_else(|| next_staging_path(&mut state, url));
    let Some(staging_path) = staging_path else {
        return;
    };

    let Some(pending) = state.by_path.get_mut(&staging_path) else {
        return;
    };
    pending.finished = Some(success);
    let action = if pending.cancelled {
        Some(DownloadAction::Discard(staging_path.clone()))
    } else if !success {
        Some(DownloadAction::Failed(staging_path.clone()))
    } else {
        pending
            .destination
            .clone()
            .map(|destination| DownloadAction::Move {
                source: staging_path.clone(),
                destination,
            })
    };
    if action.is_some() {
        remove_pending(&mut state, url, &staging_path);
    }
    drop(state);
    if let Some(action) = action {
        process_download_action(app, action);
    }
}

fn complete_save_dialog(
    app: &AppHandle,
    downloads: &SharedDownloads,
    url: &str,
    staging_path: &Path,
    destination: Option<PathBuf>,
) {
    let mut state = match downloads.lock() {
        Ok(state) => state,
        Err(_) => {
            report_status(app, "Could not finish processing this download.");
            return;
        }
    };
    let Some(pending) = state.by_path.get_mut(staging_path) else {
        return;
    };
    if let Some(destination) = destination {
        pending.destination = Some(destination);
    } else {
        pending.cancelled = true;
    }

    let action = match (
        pending.finished,
        pending.cancelled,
        pending.destination.clone(),
    ) {
        (Some(_), true, _) => Some(DownloadAction::Discard(staging_path.to_path_buf())),
        (Some(false), false, _) => Some(DownloadAction::Failed(staging_path.to_path_buf())),
        (Some(true), false, Some(destination)) => Some(DownloadAction::Move {
            source: staging_path.to_path_buf(),
            destination,
        }),
        _ => None,
    };
    if action.is_some() {
        remove_pending(&mut state, url, staging_path);
    }
    drop(state);
    if let Some(action) = action {
        process_download_action(app, action);
    }
}

fn next_staging_path(state: &mut DownloadState, url: &str) -> Option<PathBuf> {
    let queue = state.by_url.get_mut(url)?;
    while let Some(path) = queue.pop_front() {
        if state.by_path.contains_key(&path) {
            return Some(path);
        }
    }
    state.by_url.remove(url);
    None
}

fn remove_pending(state: &mut DownloadState, url: &str, path: &Path) {
    state.by_path.remove(path);
    if let Some(queue) = state.by_url.get_mut(url) {
        queue.retain(|queued_path| queued_path != path);
        if queue.is_empty() {
            state.by_url.remove(url);
        }
    }
}

fn process_download_action(app: &AppHandle, action: DownloadAction) {
    match action {
        DownloadAction::Move {
            source,
            destination,
        } => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let open_destination = destination.clone();
                let move_result = tauri::async_runtime::spawn_blocking(move || {
                    move_download(&source, &destination)
                })
                .await;
                match move_result {
                    Ok(Ok(())) => {
                        if app
                            .opener()
                            .open_path(open_destination.to_string_lossy().to_string(), None::<&str>)
                            .is_err()
                        {
                            report_status(
                                &app,
                                "The attachment was saved but could not be opened.",
                            );
                        }
                    }
                    _ => report_status(&app, "Could not save this attachment."),
                }
            });
        }
        DownloadAction::Discard(path) => discard_download(app, path, false),
        DownloadAction::Failed(path) => discard_download(app, path, true),
    }
}

fn discard_download(app: &AppHandle, path: PathBuf, report_failure: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = tauri::async_runtime::spawn_blocking(move || match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        })
        .await;
        if matches!(result, Ok(Err(_)) | Err(_)) {
            report_status(&app, "Could not clear temporary download data.");
        } else if report_failure {
            report_status(&app, "The attachment download failed.");
        }
    });
}

fn move_download(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::rename(source, destination) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(source, destination)?;
            fs::remove_file(source)
        }
    }
}

fn suggested_filename(destination: &Path) -> String {
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "download".into());
    let safe_name: String = name
        .chars()
        .filter(|character| !character.is_control() && *character != '/' && *character != '\\')
        .take(180)
        .collect();
    if safe_name.trim().is_empty() {
        "download".to_owned()
    } else {
        safe_name
    }
}

fn report_status(app: &AppHandle, message: &str) {
    if app
        .emit_to(
            EventTarget::webview("shell"),
            "native-status",
            message.to_owned(),
        )
        .is_err()
    {
        eprintln!("Could not report a browser action status to the shell.");
    }
}

#[cfg(test)]
mod tests {
    use super::{is_allowed_url, move_download};
    use std::fs;
    use url::Url;
    use uuid::Uuid;

    #[test]
    fn allows_wilma_and_login_provider_hosts_over_https() {
        assert!(is_allowed_url(
            &Url::parse("https://school.inschool.fi/messages").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(is_allowed_url(
            &Url::parse("https://tunnistus.suomi.fi/auth").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(is_allowed_url(
            &Url::parse("https://connect.visma.com/login").expect("valid URL"),
            "https://school.inschool.fi",
        ));
    }

    #[test]
    fn rejects_insecure_and_lookalike_hosts() {
        assert!(!is_allowed_url(
            &Url::parse("http://school.inschool.fi").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(!is_allowed_url(
            &Url::parse("https://school.inschool.fi.attacker.test").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(!is_allowed_url(
            &Url::parse("https://visma.com.attacker.test").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(!is_allowed_url(
            &Url::parse("https://school.inschool.fi:8443").expect("valid URL"),
            "https://school.inschool.fi",
        ));
        assert!(!is_allowed_url(
            &Url::parse("https://user:password@school.inschool.fi").expect("valid URL"),
            "https://school.inschool.fi",
        ));
    }

    #[test]
    fn moves_a_download_to_the_selected_destination() {
        let directory = std::env::temp_dir().join(format!("wilma-download-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create download test directory");
        let source = directory.join("staged.pdf");
        let destination = directory.join("attachment.pdf");
        fs::write(&source, b"attachment").expect("write staged download");
        fs::write(&destination, b"older file").expect("write existing destination");

        move_download(&source, &destination).expect("move staged download");

        assert_eq!(
            fs::read(&destination).expect("read selected destination"),
            b"attachment"
        );
        assert!(!source.exists());
        fs::remove_dir_all(directory).expect("remove download test directory");
    }
}
