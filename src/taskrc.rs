//! The taskrc file: `name=value` lines, `#` comments and `include` lines. A change rewrites the
//! lines of one setting and keeps every other byte.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::{Result, fail};

const BOM: &[u8] = b"\xef\xbb\xbf";

/// Adds the settings of the file, and of the files that it includes, to `settings`. Returns
/// whether there is such a file.
pub fn load(path: &Path, settings: &mut BTreeMap<String, String>, depth: usize) -> Result<bool> {
    if depth > 10 {
        return fail("Configuration files may only be nested to 10 levels.");
    }
    let Some(bytes) = read(path)? else {
        return Ok(false);
    };
    for line in String::from_utf8_lossy(strip_bom(&bytes)).lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            let (name, value) = (name.trim(), expand(value.trim()));
            // A Windows path keeps its backslashes, such as that of `C:\temp`.
            let value = if name == "data.location" {
                value
            } else {
                decode(&value)
            };
            settings.insert(name.into(), value);
        } else if let Some((_, included)) = line.split_once("include") {
            include(path, &expand(included.trim()), settings, depth)?;
        } else {
            return fail(format!("Malformed entry '{line}' in config file."));
        }
    }
    Ok(true)
}

/// An included file is looked for from the current directory, then beside the file that names it.
fn include(
    from: &Path,
    name: &str,
    settings: &mut BTreeMap<String, String>,
    depth: usize,
) -> Result<()> {
    let beside = fs::canonicalize(from)
        .ok()
        .and_then(|from| Some(from.parent()?.join(name)));
    for path in [Some(PathBuf::from(name)), beside].into_iter().flatten() {
        if load(&path, settings, depth + 1)? {
            return Ok(());
        }
    }
    // The themes that come with the official program only set colours, which are not used here.
    if name.ends_with(".theme") {
        return Ok(());
    }
    fail(format!(
        "Could not find file in CWD or directory of config file '{name}'."
    ))
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => fail(format!("{}: {error}", path.display())),
    }
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(BOM).unwrap_or(bytes)
}

/// `~` at the start is the home directory: `USERPROFILE` on Windows, `HOME` elsewhere.
pub fn expand_home(path: &str) -> PathBuf {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(rest) = path.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with(['/', '\\']))
        && let Some(home) = env::var_os(home)
    {
        let mut expanded = home;
        expanded.push(rest);
        return expanded.into();
    }
    path.into()
}

/// A value as the official program reads it: `~` at the start and `$NAME` are expanded.
fn expand(value: &str) -> String {
    let value = if value.starts_with('~') {
        expand_home(value).to_string_lossy().into_owned()
    } else {
        value.to_owned()
    };
    let mut parts = value.split('$');
    let mut expanded = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(part.len());
        let (name, rest) = part.split_at(end);
        if name.is_empty() {
            expanded.push('$');
        } else {
            expanded.push_str(&env::var(name).unwrap_or_default());
        }
        expanded.push_str(rest);
    }
    expanded
}

/// The JSON escapes of a value. Any other backslash stays.
fn decode(value: &str) -> String {
    let mut decoded = String::new();
    let mut characters = value.chars();
    while let Some(c) = characters.next() {
        if c != '\\' {
            decoded.push(c);
            continue;
        }
        match characters.next() {
            Some(c @ ('"' | '\\' | '/')) => decoded.push(c),
            Some('b') => decoded.push('\u{8}'),
            Some('f') => decoded.push('\u{c}'),
            Some('n') => decoded.push('\n'),
            Some('r') => decoded.push('\r'),
            Some('t') => decoded.push('\t'),
            Some('u') => {
                let code: String = characters.by_ref().take(4).collect();
                let code = u32::from_str_radix(&code, 16).ok();
                decoded.extend(code.and_then(char::from_u32));
            }
            Some(c) => decoded.extend(['\\', c]),
            None => decoded.push('\\'),
        }
    }
    decoded
}

/// As the official program writes a value.
fn encode(value: &str) -> String {
    let mut encoded = String::new();
    for c in value.chars() {
        match c {
            '"' | '\\' | '/' => encoded.extend(['\\', c]),
            '\t' => encoded.push_str("\\t"),
            _ => encoded.push(c),
        }
    }
    encoded
}

/// Where the line sets `name`: the length of what is before the value.
fn value_start(line: &[u8], name: &str) -> Option<usize> {
    let text = strip_bom(line);
    let indented = text.len() - text.iter().take_while(|&&c| c == b' ').count();
    let rest = &text[text.len() - indented..];
    rest.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
    Some(line.len() - indented + name.len() + 1)
}

/// Sets `name` in every line that sets it, keeping its comment, or in a new line at the end.
pub fn set(path: &Path, name: &str, value: &str) -> Result<()> {
    let bytes = read(path)?.unwrap_or_default();
    let mut written = Vec::new();
    let mut found = false;
    for line in bytes.split_inclusive(|&c| c == b'\n') {
        let Some(start) = value_start(line, name) else {
            written.extend_from_slice(line);
            continue;
        };
        found = true;
        let end = line
            .iter()
            .rposition(|c| !b"\r\n".contains(c))
            .map_or(0, |last| last + 1);
        written.extend_from_slice(&line[..start]);
        written.extend_from_slice(encode(value).as_bytes());
        if let Some(comment) = line[start..end].iter().position(|&c| c == b'#') {
            written.extend_from_slice(b"  ");
            written.extend_from_slice(&line[start + comment..end]);
        }
        written.extend_from_slice(&line[end..]);
    }
    if !found {
        let newline: &[u8] = if bytes.windows(2).any(|pair| pair == b"\r\n") {
            b"\r\n"
        } else {
            b"\n"
        };
        if !written.is_empty() && !written.ends_with(b"\n") {
            written.extend_from_slice(newline);
        }
        written.extend_from_slice(format!("{name}={}", encode(value)).as_bytes());
        written.extend_from_slice(newline);
    }
    write(path, &written)
}

/// Removes the lines that set `name`. Returns whether there were any.
pub fn unset(path: &Path, name: &str) -> Result<bool> {
    let bytes = read(path)?.unwrap_or_default();
    let mut written = Vec::new();
    for line in bytes.split_inclusive(|&c| c == b'\n') {
        if value_start(line, name).is_none() {
            written.extend_from_slice(line);
        } else if line.starts_with(BOM) {
            written.extend_from_slice(BOM);
        }
    }
    if written == bytes {
        return Ok(false);
    }
    write(path, &written)?;
    Ok(true)
}

/// Replaces the file in one step, so that a failure leaves the old one.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    // Through a link, to the file that it names.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let written = match fs::metadata(&path) {
        Ok(old) if !old.is_file() => fs::write(&path, bytes),
        old => {
            let mut temporary = path.clone().into_os_string();
            temporary.push(format!(".{}.tmp", std::process::id()));
            fs::write(&temporary, bytes)
                .and_then(|()| match old {
                    Ok(old) => fs::set_permissions(&temporary, old.permissions()),
                    Err(_) => Ok(()),
                })
                .and_then(|()| fs::rename(&temporary, &path))
                .inspect_err(|_| {
                    let _ = fs::remove_file(&temporary);
                })
        }
    };
    written.or_else(|error| fail(format!("Could not write to '{}': {error}", path.display())))
}
