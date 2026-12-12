//! The Windows Internet Settings proxy read through the real registry calls, from a scratch
//! current-user key (deleted afterwards, in both registry views). Nothing reads or changes the
//! real Internet Settings.

#![cfg(windows)]

use sylvia_provider::proxy::{read_internet_settings, Proxies, ProxySettings};
use url::Url;

fn reg(arguments: &[&str]) {
    let output = std::process::Command::new("reg").args(arguments).output().unwrap();
    assert!(output.status.success(), "reg {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// Removes the scratch key even when the test fails part-way.
struct Scratch(String);

impl Drop for Scratch {
    fn drop(&mut self) {
        for view in ["/reg:64", "/reg:32"] {
            let _ = std::process::Command::new("reg")
                .args(["delete", &format!(r"HKCU\{}", self.0), "/f", view])
                .output();
        }
    }
}

#[test]
fn the_internet_settings_proxy_is_read_and_used() {
    let root = format!(r"Software\sylvia-gm-test-internet-settings-{}", std::process::id());
    let scratch = Scratch(root.clone());
    let key = format!(r"HKCU\{root}");
    reg(&["add", &key, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "1", "/f"]);
    reg(&["add", &key, "/v", "ProxyServer", "/t", "REG_SZ", "/d", "corp:8080", "/f"]);
    reg(&["add", &key, "/v", "ProxyOverride", "/t", "REG_SZ", "/d", "*.intranet.example;<local>", "/f"]);

    let (server, bypass) = read_internet_settings(&root).expect("the proxy is enabled");
    assert_eq!((server.as_str(), bypass.as_str()), ("corp:8080", "*.intranet.example;<local>"));
    let proxies = Proxies::new(&ProxySettings::from_internet_settings(&server, &bypass)).unwrap();
    let chosen = |target: &str| proxies.for_url(&Url::parse(target).unwrap()).map(String::from);
    assert_eq!(chosen("https://api.openai.com/v1").as_deref(), Some("http://corp:8080/"));
    assert_eq!(chosen("https://wiki.intranet.example/"), None);
    assert_eq!(chosen("http://127.0.0.1:11434/v1"), None);

    reg(&["add", &key, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "0", "/f"]);
    assert_eq!(read_internet_settings(&root), None, "a disabled proxy is not read");
    assert_eq!(read_internet_settings(&format!(r"{root}\absent")), None);
    drop(scratch);
}
