//! The env file `scripts/run.sh` loads, read the same way by the CLI:
//! `$PROCON_ENV`, else `~/.config/procon/env`, else `.env` in the working
//! directory. Lines are `KEY=value` (`#` comments, an optional `export `,
//! one pair of surrounding quotes stripped); variables already set in the
//! shell win. Secrets such as `ANTHROPIC_API_KEY` and `DISCORD_BOT_TOKEN`
//! live there, never on the command line or in a config file. So does the
//! user's own browser's `User-Agent` ([`browser_user_agent`]), which every
//! request to a site sends: never a tool's own, never a made-up one.

use alloc::string::String;
use alloc::vec::Vec;
use std::path::PathBuf;

/// The env file to read, if one exists
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PROCON_ENV").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    [
        PathBuf::from(home).join(".config/procon/env"),
        PathBuf::from(".env"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// The `KEY=value` pairs of an env file's text
pub fn parse(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let valid = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            continue;
        }
        let value = match value.as_bytes() {
            [q, .., r] if q == r && (*q == b'"' || *q == b'\'') => &value[1..value.len() - 1],
            _ => value,
        };
        out.push((String::from(key), String::from(value)));
    }
    out
}

/// Sets the variables of the env file that are not set yet; returns the
/// file read, if any. Call it at the start of `main`, before any thread
/// runs, since setting the environment is not thread-safe.
pub fn load() -> Option<PathBuf> {
    let path = path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    for (key, value) in parse(&text) {
        if std::env::var_os(&key).is_none() {
            // SAFETY: called from `main` before any other thread exists
            unsafe { std::env::set_var(key, value) };
        }
    }
    Some(path)
}

/// The user's own browser's `User-Agent`, copied from its DevTools
/// (`navigator.userAgent`) into the env file
pub const BROWSER_USER_AGENT_VAR: &str = "BROWSER_USER_AGENT";
/// Read when [`BROWSER_USER_AGENT_VAR`] is not set: the same browser's
/// `User-Agent`, as the Discord fetcher has long read it
pub const DISCORD_USER_AGENT_VAR: &str = "DISCORD_USER_AGENT";

/// The browser's `User-Agent` among the variables looked up with `var`
/// (trimmed, empty ones skipped), with the variable that gave it
pub fn browser_user_agent_in(
    var: impl Fn(&str) -> Option<String>,
) -> Option<(String, &'static str)> {
    [BROWSER_USER_AGENT_VAR, DISCORD_USER_AGENT_VAR]
        .into_iter()
        .find_map(|name| {
            let value = var(name)?;
            let value = value.trim();
            (!value.is_empty()).then(|| (String::from(value), name))
        })
}

/// The user's browser's `User-Agent` from the environment (the env file,
/// [`load`]); fails, naming the variable to set, when none is given
pub fn browser_user_agent() -> anyhow::Result<String> {
    match browser_user_agent_in(|name| std::env::var(name).ok()) {
        Some((agent, _)) => Ok(agent),
        None => Err(no_browser_user_agent()),
    }
}

/// The error when no browser `User-Agent` is given
pub fn no_browser_user_agent() -> anyhow::Error {
    anyhow::anyhow!(
        "no browser User-Agent: set {BROWSER_USER_AGENT_VAR} (or {DISCORD_USER_AGENT_VAR}) in the env file \
         ($PROCON_ENV, else ~/.config/procon/env) to your own browser's, as its DevTools show it \
         (navigator.userAgent); requests never go out with a made-up one or a tool's own"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_shell_script() {
        let vars = parse(
            "# secrets\nANTHROPIC_API_KEY=sk-1\r\nexport DISCORD_USER_TOKEN=\"abc=def\"\n\nbad key=1\n=2\nX='q'\nNOEQ\n",
        );
        assert_eq!(
            vars,
            [
                (String::from("ANTHROPIC_API_KEY"), String::from("sk-1")),
                (String::from("DISCORD_USER_TOKEN"), String::from("abc=def")),
                (String::from("X"), String::from("q")),
            ]
        );
    }

    #[test]
    fn browser_user_agent_prefers_its_own_variable() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| String::from(*v))
            }
        };
        assert_eq!(browser_user_agent_in(vars(&[])), None);
        assert_eq!(
            browser_user_agent_in(vars(&[(DISCORD_USER_AGENT_VAR, " Mozilla/5.0 D ")])),
            Some((String::from("Mozilla/5.0 D"), DISCORD_USER_AGENT_VAR))
        );
        assert_eq!(
            browser_user_agent_in(vars(&[
                (BROWSER_USER_AGENT_VAR, "Mozilla/5.0 B"),
                (DISCORD_USER_AGENT_VAR, "Mozilla/5.0 D"),
            ])),
            Some((String::from("Mozilla/5.0 B"), BROWSER_USER_AGENT_VAR))
        );
        // An empty one counts as not set
        assert_eq!(
            browser_user_agent_in(vars(&[
                (BROWSER_USER_AGENT_VAR, " "),
                (DISCORD_USER_AGENT_VAR, "Mozilla/5.0 D"),
            ])),
            Some((String::from("Mozilla/5.0 D"), DISCORD_USER_AGENT_VAR))
        );
    }
}
