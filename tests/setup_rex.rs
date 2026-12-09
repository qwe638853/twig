use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A Rex config directory in a temporary folder, with `init.lua` holding `content`.
struct Config {
    _dir: tempfile::TempDir,
    init: PathBuf,
}

impl Config {
    fn with_init(content: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(&init, content).unwrap();
        Config { _dir: dir, init }
    }

    fn dir(&self) -> &Path {
        self.init.parent().unwrap()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir().join(name)).unwrap_or_else(|e| panic!("read {name}: {e}"))
    }

    fn setup(&self, extra: &[&str]) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_twig"))
            .arg("setup-rex")
            .arg("--no-reload")
            .args(extra)
            .env("REX_CONFIG", &self.init)
            .env_remove("REX_BLOCK")
            .output()
            .unwrap();
        assert!(out.status.success(), "setup-rex failed: {}", String::from_utf8_lossy(&out.stderr));
        out
    }
}

const ORIGINAL: &str = "-- my config\nrequire(\"projects\")\nrex.bind(\"cmd+o\", \"projects\")\n";

#[test]
fn setup_writes_the_module_and_appends_a_marked_require_block() {
    let config = Config::with_init(ORIGINAL);

    config.setup(&[]);

    let init = config.read("init.lua");
    assert!(init.starts_with(ORIGINAL), "existing config is kept as is");
    let block = &init[ORIGINAL.len()..];
    assert!(block.contains("-- >>> twig"));
    assert!(block.contains("require(\"twig\").setup{"));
    assert!(
        block.contains(&format!("bin = \"{}\"", env!("CARGO_BIN_EXE_twig"))),
        "the block points at this binary: {block}"
    );
    assert!(block.trim_end().ends_with("-- <<< twig"));
    assert!(config.read("twig.lua").contains("twig_tree"), "the Lua module defines the toggle action");
    assert_eq!(config.read("init.lua.bak-twig"), ORIGINAL, "init.lua is backed up first");
}

#[test]
fn running_setup_again_keeps_a_single_block() {
    let config = Config::with_init(ORIGINAL);

    config.setup(&[]);
    config.setup(&[]);

    let init = config.read("init.lua");
    assert_eq!(init.matches("-- >>> twig").count(), 1);
    assert_eq!(init.matches("-- <<< twig").count(), 1);
    assert!(init.starts_with(ORIGINAL));
}

#[test]
fn remove_restores_init_lua_exactly_and_deletes_the_module() {
    let original = "-- no trailing newline\nrex.bind(\"cmd+o\", \"projects\")";
    let config = Config::with_init(original);
    config.setup(&[]);

    config.setup(&["--remove"]);

    assert_eq!(config.read("init.lua"), format!("{original}\n"), "only a final newline may be added");
    assert!(!config.dir().join("twig.lua").exists());
}

#[test]
fn remove_leaves_lines_around_the_block_untouched() {
    let config = Config::with_init(ORIGINAL);
    config.setup(&[]);
    let after_setup = config.read("init.lua");
    std::fs::write(&config.init, format!("-- above\n{after_setup}-- below\n")).unwrap();

    config.setup(&["--remove"]);

    assert_eq!(config.read("init.lua"), format!("-- above\n{ORIGINAL}-- below\n"));
}

#[test]
fn remove_without_a_block_changes_nothing() {
    let config = Config::with_init(ORIGINAL);
    std::fs::write(config.dir().join("twig.lua"), "-- someone else's file").unwrap();

    config.setup(&["--remove"]);

    assert_eq!(config.read("init.lua"), ORIGINAL);
    assert_eq!(config.read("twig.lua"), "-- someone else's file", "a module twig didn't write is left alone");
}

/// The shell snippet the Lua module launches the tree through.
fn launch_script() -> String {
    let module = twig::setup::module();
    let start = module.find("local LAUNCH = [[\n").expect("LAUNCH") + "local LAUNCH = [[\n".len();
    let end = start + module[start..].find("]]").expect("end of LAUNCH");
    module[start..end].to_string()
}

fn launch(os: &str, bin: &str, path: &std::path::Path) -> (String, i32) {
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", &launch_script(), "twig", os, bin, "tree", "--width", "0.25"])
        .env("PATH", format!("{}:/usr/bin:/bin", path.display()))
        .output()
        .unwrap();
    (String::from_utf8_lossy(&out.stdout).trim().to_string(), out.status.code().unwrap_or(-1))
}

#[test]
fn the_tree_starts_with_the_configured_twig_only_on_a_host_like_the_one_it_was_built_for() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("configured-twig");
    std::fs::write(&bin, "#!/bin/sh\necho configured \"$@\"\n").unwrap();
    let on_path = dir.path().join("path");
    std::fs::create_dir(&on_path).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let here = std::env::consts::OS;
    let other = if here == "linux" { "macos" } else { "linux" };

    // Same OS and the binary exists: that one, with the tree's arguments.
    assert_eq!(launch(here, bin.to_str().unwrap(), &on_path), ("configured tree --width 0.25".into(), 0));
    // A remote host of another OS has nothing to run there: a clear message.
    let (msg, code) = launch(other, bin.to_str().unwrap(), &on_path);
    assert!(msg.starts_with("twig isn't installed on "), "{msg}");
    assert_eq!(code, 127);
    // ...and once twig is on that host's PATH, that one.
    std::fs::write(on_path.join("twig"), "#!/bin/sh\necho from-path \"$@\"\n").unwrap();
    std::fs::set_permissions(on_path.join("twig"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(launch(other, bin.to_str().unwrap(), &on_path), ("from-path tree --width 0.25".into(), 0));
    // A configured path that doesn't exist on this host falls back to PATH too.
    assert_eq!(launch(here, "/nowhere/twig", &on_path), ("from-path tree --width 0.25".into(), 0));
}

#[test]
fn the_written_module_knows_which_os_its_twig_is_for() {
    let module = twig::setup::module();
    assert!(module.contains(&format!("local BUILT_FOR = \"{}\"", std::env::consts::OS)));
    assert!(!module.contains("@TWIG_OS@"));
}

/// A Homebrew-style prefix in a temporary folder: `Cellar/twig/0.1.0/bin/twig`, and
/// `bin/twig` linked to `link_to` (relative to the prefix) when given.
fn brew_prefix(link_to: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().canonicalize().unwrap();
    let cellar_bin = prefix.join("Cellar/twig/0.1.0/bin");
    std::fs::create_dir_all(&cellar_bin).unwrap();
    std::fs::write(cellar_bin.join("twig"), "").unwrap();
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    if let Some(target) = link_to {
        std::os::unix::fs::symlink(prefix.join(target), prefix.join("bin/twig")).unwrap();
    }
    (dir, prefix)
}

#[test]
fn a_homebrew_binary_is_recorded_by_its_link_that_survives_upgrades() {
    let (_dir, prefix) = brew_prefix(Some("Cellar/twig/0.1.0/bin/twig"));
    let cellar = prefix.join("Cellar/twig/0.1.0/bin/twig");
    assert_eq!(twig::setup::stable_bin(&cellar), prefix.join("bin/twig"));
}

#[test]
fn a_homebrew_binary_keeps_its_own_path_when_the_link_is_missing_or_elsewhere() {
    let (_dir, prefix) = brew_prefix(None);
    let cellar = prefix.join("Cellar/twig/0.1.0/bin/twig");
    assert_eq!(twig::setup::stable_bin(&cellar), cellar);

    let (_dir, prefix) = brew_prefix(Some("Cellar/twig/0.1.0/bin"));
    let cellar = prefix.join("Cellar/twig/0.1.0/bin/twig");
    assert_eq!(twig::setup::stable_bin(&cellar), cellar);
}

#[test]
fn a_binary_outside_homebrew_keeps_its_path() {
    let path = Path::new("/home/me/.cargo/bin/twig");
    assert_eq!(twig::setup::stable_bin(path), path);
}
