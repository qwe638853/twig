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
