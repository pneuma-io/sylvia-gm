//! Which windows and pages may call the host.

use tauri::{Manager, WebviewWindow};
use crate::owner_bridge::OwnerBridge;

// Drop performs no blocking protocol call. Closing the last input drops its pipe;
// the reply reader retains the exact child and Windows job through real collection.
// Abnormal desktop termination closes that kill-on-close job, containing its tree.

pub(crate) fn trusted_asset_url(url: &tauri::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let release_asset_origin = match url.scheme() {
        "http" | "https" => host == "tauri.localhost" && url.port().is_none(),
        "tauri" => matches!(host, "localhost" | "tauri.localhost") && url.port().is_none(),
        _ => false,
    };
    let debug_asset_origin = cfg!(debug_assertions)
        && url.scheme() == "http"
        && host == "127.0.0.1"
        && url.port() == Some(1430);
    (release_asset_origin || debug_asset_origin)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "/" | "/app.html" | "/audit.html")
        && url.query().is_none()
        && url.fragment().is_none()
}

pub(crate) fn trusted_caller(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Sylvia GM command caller is not trusted".to_string());
    }
    let url = window
        .url()
        .map_err(|_| "Sylvia GM command caller URL is unavailable".to_string())?;
    if !trusted_asset_url(&url) {
        return Err("Sylvia GM command caller is not trusted".to_string());
    }
    Ok(())
}

pub(crate) fn trusted_recovery_asset_url(url: &tauri::Url) -> bool {
    if url.path() != "/update-recovery.html" { return false; }
    let mut ordinary = url.clone();
    ordinary.set_path("/app.html");
    trusted_asset_url(&ordinary) // Same exact origin/port/query/fragment restrictions.
}

pub(crate) fn trusted_recovery_caller(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" || !window.state::<OwnerBridge>().recovery_only {
        return Err("Recovery is available only from the main recovery window".into());
    }
    let url = window.url().map_err(|_| "The recovery caller URL is unavailable")?;
    if !trusted_recovery_asset_url(&url) { return Err("The recovery caller is not trusted".into()); }
    Ok(())
}

pub(crate) fn trusted_audit_reader(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        return trusted_caller(window);
    }
    if window.label() != "admin-audit" {
        return Err("Sylvia GM audit caller is not trusted".to_string());
    }
    let url = window
        .url()
        .map_err(|_| "Sylvia GM audit caller URL is unavailable".to_string())?;
    if !trusted_asset_url(&url) || url.path() != "/audit.html" {
        return Err("Sylvia GM audit caller is not trusted".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod trusted_caller_tests {
    use super::trusted_asset_url;
    use crate::commands::updates::application_info_projection;

    #[test]
    fn accepts_exact_debug_and_release_asset_urls() {
        assert!(trusted_asset_url(
            &tauri::Url::parse("http://127.0.0.1:1430/app.html").unwrap()
        ));
        assert!(trusted_asset_url(
            &tauri::Url::parse("http://tauri.localhost/app.html").unwrap()
        ));
        assert!(trusted_asset_url(
            &tauri::Url::parse("tauri://localhost/app.html").unwrap()
        ));
        assert!(trusted_asset_url(
            &tauri::Url::parse("tauri://localhost/audit.html").unwrap()
        ));
    }

    #[test]
    fn rejects_nearby_untrusted_urls() {
        for candidate in [
            "http://127.0.0.1:1431/app.html",
            "http://localhost:1430/app.html",
            "http://127.0.0.1:1430/other.html",
            "http://127.0.0.1:1430/app.html?command=1",
            "https://example.com/app.html",
            "http://tauri.localhost:8080/app.html",
            "http://user@tauri.localhost/app.html",
            "http://user:pass@127.0.0.1:1430/app.html",
            "tauri://localhost:1234/audit.html",
        ] {
            assert!(!trusted_asset_url(&tauri::Url::parse(candidate).unwrap()));
        }
    }

    #[test]
    fn application_info_uses_the_exact_build_version_and_discloses_unsigned_alpha() {
        assert_eq!(
            application_info_projection(),
            serde_json::json!({
                "product_name": "Sylvia GM",
                "version": env!("CARGO_PKG_VERSION"),
                "release_channel": "alpha",
                "signing_status": "unsigned",
                "platform": if cfg!(windows) { "windows" } else { std::env::consts::OS },
            })
        );
    }

    #[test]
    fn application_info_channel_is_declared_and_agrees_with_any_version_prerelease() {
        // A plain X.Y.Z build still reports the declared channel.
        assert_eq!(crate::RELEASE_CHANNEL, "alpha");
        assert_eq!(application_info_projection()["release_channel"], crate::RELEASE_CHANNEL);
        let version = env!("CARGO_PKG_VERSION");
        let precedence = version.split('+').next().unwrap_or(version);
        if let Some((_, prerelease)) = precedence.split_once('-') {
            assert_eq!(prerelease.split('.').next(), Some(crate::RELEASE_CHANNEL));
        }
    }

    #[test]
    fn update_launch_context_binds_native_copy_and_distribution_without_filesystem_writes() {
        let application = std::env::temp_dir().join("sylvia-fixture/sylvia-gm.exe");
        let database = std::env::temp_dir().join("sylvia-fixture/isolated-data/authority.sqlite3");
        let context = crate::commands::updates::desktop_update_launch_context(&application, &database, true).unwrap();
        assert_eq!(context["live"], serde_json::json!(application.parent().unwrap()));
        assert_eq!(context["data_root"], serde_json::json!(database.parent().unwrap()));
        assert_eq!(context["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(context["distribution"], "portable");
        assert_eq!(context.as_object().unwrap().len(), 5);
        assert!(crate::commands::updates::desktop_update_launch_context(
            std::path::Path::new("relative.exe"), &database, false,
        ).is_err());
    }

    #[test]
    fn update_recovery_asset_does_not_expand_the_ordinary_caller_guard() {
        for origin in ["http://tauri.localhost", "tauri://localhost"] {
            let recovery = tauri::Url::parse(&format!("{origin}/update-recovery.html")).unwrap();
            assert!(super::trusted_recovery_asset_url(&recovery));
            assert!(!super::trusted_asset_url(&recovery));
            let ordinary = tauri::Url::parse(&format!("{origin}/app.html")).unwrap();
            assert!(super::trusted_asset_url(&ordinary));
            assert!(!super::trusted_recovery_asset_url(&ordinary));
        }
        for url in [
            "https://example.com/update-recovery.html", "http://tauri.localhost:123/update-recovery.html",
            "http://user@tauri.localhost/update-recovery.html", "tauri://localhost/update-recovery.html?x=1",
            "tauri://localhost/update-recovery.html#command", "tauri://localhost/update-recovery.html/",
        ] {
            assert!(!super::trusted_recovery_asset_url(&tauri::Url::parse(url).unwrap()));
        }
    }

    #[test]
    fn update_start_arguments_bind_only_exact_bounded_normal_or_recovery_restarts() {
        use std::ffi::OsString;
        for flag in ["--sylvia-update-start", "--sylvia-update-recovery-start"] {
            let args: Vec<OsString> = [flag.to_string(), "a".repeat(32), "b".repeat(32), "c".repeat(32)]
                .into_iter().map(Into::into).collect();
            let parsed = crate::commands::updates::desktop_update_start_arguments(&args).unwrap().unwrap();
            assert_eq!(parsed["nonce"], "c".repeat(32));
            assert_eq!(parsed.get("recovery").is_some(), flag.ends_with("recovery-start"));
            for bad in ["../other", "D", "", "c?command"] {
                let mut invalid = args.clone();
                invalid[3] = bad.into();
                assert!(crate::commands::updates::desktop_update_start_arguments(&invalid).is_err());
            }
            assert!(crate::commands::updates::desktop_update_start_arguments(&args[..3]).is_err());
        }
    }
}
