//! The outside-world settings twig runs with.

use std::ffi::OsString;

/// How twig talks to git and reads ignore files.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// Extra environment variables for every git process.
    git_vars: Vec<(OsString, OsString)>,
    /// Whether the user's global gitignore applies.
    pub global_gitignore: bool,
}

impl Env {
    /// The user's real environment.
    pub fn from_user() -> Self {
        Env { git_vars: Vec::new(), global_gitignore: true }
    }

    /// An environment that ignores the user's global and system git config.
    pub fn isolated() -> Self {
        Env {
            git_vars: vec![
                ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ],
            global_gitignore: false,
        }
    }

    pub fn git_vars(&self) -> &[(OsString, OsString)] {
        &self.git_vars
    }
}
