#[test]
fn desktop_usage_exits_before_opening_a_window() {
    let home = tempfile::tempdir().unwrap();
    let standard = env!("CARGO_BIN_EXE_agentciv-desktop");
    let demo = env!("CARGO_BIN_EXE_agentciv-desktop-demo");
    for (exe, flag, expected) in [
        (standard, "--help", "--demo"),
        (standard, "-h", "saved"),
        (standard, "--version", env!("CARGO_PKG_VERSION")),
        (demo, "--help", "fictional offline board"),
        (demo, "-h", "choose Servers"),
        (demo, "--version", env!("CARGO_PKG_VERSION")),
    ] {
        let output = std::process::Command::new(exe)
            .arg(flag)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("APPDATA", home.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8(output.stdout).unwrap().contains(expected));
        assert!(output.stderr.is_empty());
    }
    assert_eq!(home.path().read_dir().unwrap().count(), 0);
}
