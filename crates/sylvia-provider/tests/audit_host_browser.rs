//! The Python test-suite audit: `test_host_browser.py::test_a_real_opener_is_found_outside_the_bundle_and_started_clean`,
//! ported (Linux and other Unix only, as the Python test is).
//!
//! Inside the packaged application (`APPDIR` set), `open_in_browser` must start the `xdg-open`
//! found outside the bundle, with the bundle's entries gone from its environment. Two stand-in
//! openers, one inside the bundle and one on the host, record which ran, the address, and the two
//! variables a bundle sets; the record must be the one Python's test asserts. This test binary
//! holds this one test, as it changes its own environment.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use sylvia_provider::config::host_browser::open_in_browser;

#[test]
fn a_real_opener_is_found_outside_the_bundle_and_started_clean() {
    let root = std::env::temp_dir().join(format!("audit-host-browser-{}", std::process::id()));
    let bundle = root.join("bundle");
    let host = root.join("host");
    let record = root.join("record.txt");
    for (folder, label) in [(bundle.join("usr/bin"), "bundle"), (host.clone(), "host")] {
        std::fs::create_dir_all(&folder).unwrap();
        let opener = folder.join("xdg-open");
        std::fs::write(
            &opener,
            format!(
                "#!/bin/sh\nprintf \"%s\\n%s\\n%s\\n%s\\n\" {label} \"$1\" \"${{LD_LIBRARY_PATH-unset}}\" \
                 \"${{PYTHONHOME-unset}}\" > \"{}\"\n",
                record.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("APPDIR", &bundle);
    std::env::set_var("PATH", format!("{}/usr/bin:{}:{path}", bundle.display(), host.display()));
    std::env::set_var("LD_LIBRARY_PATH", format!("{}/usr/lib", bundle.display()));
    std::env::set_var("LD_LIBRARY_PATH_ORIG", format!("{}/usr/lib", bundle.display()));
    std::env::set_var("PYTHONHOME", format!("{}/usr", bundle.display()));

    assert!(open_in_browser("https://example.test/a b?c=1&d=2").unwrap());

    let text = std::fs::read_to_string(&record).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        ["host", "https://example.test/a b?c=1&d=2", "unset", "unset"]
    );
    let _ = std::fs::remove_dir_all(&root);
}
