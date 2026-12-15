//! Exercises the real process-spawning path against a fake `adb` shell script.
#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use toolkit_core::{
    adb::Adb,
    device,
    icons::IconStore,
    packages::{self, Action, PkgState},
    uad::UadStore,
};

fn fake_adb(dir: &std::path::Path) -> PathBuf {
    let p = dir.join("adb");
    fs::write(
        &p,
        r#"#!/bin/sh
case "$1" in
  start-server) exit 0 ;;
  version) echo "Android Debug Bridge version 1.0.41"; echo "port=$ANDROID_ADB_SERVER_PORT" ;;
  devices) printf 'List of devices attached\nABC123\tdevice usb:1 product:p model:Test_Phone transport_id:1\n\n' ;;
  -s)
    shift 2
    if [ "$1" = "shell" ]; then
      case "$2" in
        *"echo @@all"*)
          printf '@@all\npackage:com.google.android.youtube\npackage:com.android.chrome\npackage:com.removed.app\n@@installed\npackage:com.google.android.youtube\npackage:com.android.chrome\n@@disabled\npackage:com.android.chrome\n@@system\npackage:com.google.android.youtube\npackage:com.removed.app\n@@versions\npackage:com.google.android.youtube versionCode:7\n' ;;
        *"echo @@com."*)
          printf '@@com.google.android.youtube\nSuccess\n@@com.android.chrome\nFailure [NOPE]\n' ;;
        *) echo "unexpected: $2" >&2; exit 1 ;;
      esac
    fi ;;
  *) echo "unexpected args: $*" >&2; exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[tokio::test]
async fn devices_and_apps_through_real_process() {
    let d = tempfile::tempdir().unwrap();
    let adb = Adb::new(Some(fake_adb(d.path())));
    adb.start_server().await.unwrap();

    let devs = device::list(&adb).await.unwrap();
    assert_eq!(devs.len(), 1);
    assert_eq!(devs[0].serial, "ABC123");

    let uad = UadStore::load(d.path().join("uad"));
    let icons = IconStore::open(d.path().join("icons"));
    let apps = packages::load_apps(&adb, "ABC123", 0, &uad.current(), &icons).await.unwrap();
    assert_eq!(apps.len(), 3);
    let yt = apps.iter().find(|a| a.package == "com.google.android.youtube").unwrap();
    assert_eq!(yt.version_code, 7);
    assert_eq!(yt.state, PkgState::Enabled);
    assert_eq!(apps.iter().find(|a| a.package == "com.removed.app").unwrap().state, PkgState::Uninstalled);
    assert_eq!(apps.iter().find(|a| a.package == "com.android.chrome").unwrap().state, PkgState::Disabled);

    let pk = vec!["com.google.android.youtube".to_string(), "com.android.chrome".to_string()];
    let mut seen = 0;
    let res = packages::run_actions(&adb, "ABC123", 0, Action::Uninstall, &pk, |r| seen += r.len())
        .await
        .unwrap();
    assert_eq!(seen, 2);
    assert!(res[0].ok);
    assert!(!res[1].ok);

    // injection attempts never reach the shell
    let bad = vec!["com.a; reboot".to_string()];
    assert!(packages::run_actions(&adb, "ABC123", 0, Action::Disable, &bad, |_| {}).await.is_err());
}

#[tokio::test]
async fn missing_adb_gives_clear_error() {
    let adb = Adb::new(Some(PathBuf::from("/nonexistent/adb")));
    // Falls through the search chain; in CI there may be no adb on PATH either.
    if let Err(e) = adb.run(&["devices"]).await {
        assert!(e.to_string().contains("adb"));
    }
}

#[tokio::test]
async fn app_uses_private_server_port() {
    let d = tempfile::tempdir().unwrap();
    let adb = Adb::new(Some(fake_adb(d.path())));
    adb.set_server_port(5038);
    let out = adb.run(&["version"]).await.unwrap();
    assert!(out.stdout.contains("port=5038"), "{}", out.stdout);
    adb.set_server_port(0);
    let out = adb.run(&["version"]).await.unwrap();
    assert!(out.stdout.contains("port=\n") || out.stdout.trim_end().ends_with("port="), "{}", out.stdout);
}
