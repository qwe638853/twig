//! The outside-world settings twig runs with.

use std::ffi::OsString;

/// How twig talks to git and reads ignore files.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// Extra environment variables for every git process.
    git_vars: Vec<(OsString, OsString)>,
    /// Whether the user's global gitignore applies.
    pub global_gitignore: bool,
    /// Whether files and folders get Nerd Font icons (`TWIG_ICONS=0` or `--no-icons` turn them off).
    pub icons: bool,
}

impl Env {
    /// The user's real environment.
    pub fn from_user() -> Self {
        let icons = std::env::var("TWIG_ICONS").map_or(true, |v| v != "0");
        Env { git_vars: Vec::new(), global_gitignore: true, icons }
    }

    /// An environment that ignores the user's global and system git config.
    pub fn isolated() -> Self {
        Env {
            git_vars: vec![
                ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ],
            global_gitignore: false,
            icons: false,
        }
    }

    pub fn git_vars(&self) -> &[(OsString, OsString)] {
        &self.git_vars
    }
}
