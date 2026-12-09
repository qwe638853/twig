//! `twig setup-rex`: installs twig's Lua module into the Rex config and wires it up in `init.lua`.

use std::path::{Path, PathBuf};

const MODULE: &str = include_str!("../lua/twig.lua");
const BEGIN: &str = "-- >>> twig (managed by `twig setup-rex`; remove with `twig setup-rex --remove`)";
const END: &str = "-- <<< twig";

/// The Rex config file: `$REX_CONFIG`, else `rex/init.lua` in the XDG config directory.
pub fn init_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("REX_CONFIG").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("rex").join("init.lua"))
}

/// The Lua module, told which OS this twig binary is for.
pub fn module() -> String {
    MODULE.replace("@TWIG_OS@", std::env::consts::OS)
}

/// The path to record for the binary at `bin` (already canonical). Homebrew installs it under
/// `PREFIX/Cellar/twig/VERSION/` and deletes that folder on upgrade, so when `PREFIX/bin/twig`
/// leads to the same file, that link is used: it keeps working after `brew upgrade`.
pub fn stable_bin(bin: &Path) -> PathBuf {
    let parts: Vec<_> = bin.components().collect();
    let link = parts.iter().position(|c| c.as_os_str() == "Cellar").and_then(|i| {
        let prefix: PathBuf = parts[..i].iter().collect();
        Some(prefix.join("bin").join(bin.file_name()?))
    });
    match link {
        Some(link) if link.canonicalize().is_ok_and(|p| p == bin) => link,
        _ => bin.to_path_buf(),
    }
}

/// Writes the module next to `init` and adds (or refreshes) the marked block that loads it.
pub fn install(init: &Path, bin: &Path) -> std::io::Result<()> {
    let dir = init.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("twig.lua"), module())?;

    let current = std::fs::read_to_string(init)
        .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(String::new()) } else { Err(e) })?;
    if init.exists() {
        std::fs::write(backup_path(init), &current)?;
    }
    let mut kept = without_block(&current);
    if !kept.is_empty() && !kept.ends_with('\n') {
        kept.push('\n');
    }
    let bin = bin.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    kept.push_str(&format!("{BEGIN}\nrequire(\"twig\").setup{{ bin = \"{bin}\" }}\n{END}\n"));
    std::fs::write(init, kept)
}

fn backup_path(init: &Path) -> PathBuf {
    let mut name = init.file_name().unwrap_or_default().to_os_string();
    name.push(".bak-twig");
    init.with_file_name(name)
}

/// `text` with the marked twig block, and the line break after it, taken out.
fn without_block(text: &str) -> String {
    let Some(start) = text.find(BEGIN) else { return text.to_string() };
    let Some(end_rel) = text[start..].find(END) else { return text.to_string() };
    let mut end = start + end_rel + END.len();
    if text[end..].starts_with('\n') {
        end += 1;
    }
    format!("{}{}", &text[..start], &text[end..])
}

/// Takes the marked block out of `init` and deletes the module, if twig wrote them.
pub fn uninstall(init: &Path) -> std::io::Result<()> {
    if let Ok(current) = std::fs::read_to_string(init) {
        let kept = without_block(&current);
        if kept != current {
            std::fs::write(backup_path(init), &current)?;
            std::fs::write(init, kept)?;
        }
    }
    let module = init.parent().unwrap_or(Path::new(".")).join("twig.lua");
    let first_line = MODULE.lines().next().unwrap_or_default();
    if std::fs::read_to_string(&module).is_ok_and(|m| m.lines().next() == Some(first_line)) {
        std::fs::remove_file(module)?;
    }
    Ok(())
}
