// Copyright (c) 2026 qq88976321
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! What the reader has to know about the repository.
//!
//! Git finds the repository, decides whether it may be read, and evaluates the settings: only the
//! objects and the commit-graph are read without it.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use gix_hash::ObjectId;

use super::{first_line, Error, FORMAT};

/// Variables that change what `git log` shows or where it reads.
const UNSUPPORTED_ENVIRONMENT: [&str; 6] =
    ["GIT_REPLACE_REF_BASE", "GIT_NOTES_REF", "GIT_NOTES_DISPLAY_REF", "GIT_GRAFT_FILE", "GIT_SHALLOW_FILE", "GIT_NAMESPACE"];

/// Settings that change what `git log` prints for some commits.
const UNSUPPORTED_SETTINGS: [&str; 6] =
    ["core.notesref", "mailmap.blob", "i18n.commitencoding", "i18n.logoutputencoding", "extensions.compatobjectformat", "core.graftfile"];

pub struct Repository {
    pub worktree: PathBuf,
    /// The object directory of the repository, then its alternates.
    pub object_directories: Vec<PathBuf>,
    pub tip: ObjectId,
    pub mailmap_file: Option<PathBuf>,
    pub may_have_commit_graph: bool,
}

/// A git command that runs in the background until its output is asked for.
struct Git {
    command: &'static str,
    child: Child,
}

impl Git {
    fn start(command: &'static str, arguments: &[&str]) -> Result<Git, Error> {
        let mut process = Command::new("git");
        process.arg(command).args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Ok(Git { command, child: process.spawn()? })
    }

    fn output(self) -> Result<Vec<u8>, Error> {
        let output = self.child.wait_with_output()?;

        if !output.status.success() {
            return Err(format!("git {}: {}", self.command, first_line(&output.stderr)).into());
        }
        Ok(output.stdout)
    }
}

/// What `git log` prints for a single commit.
pub fn show_commit(id: ObjectId) -> Result<Vec<u8>, Error> {
    let id = id.to_string();
    Git::start("log", &["--no-walk", "--encoding=UTF-8", "--date=raw", "--parents", "--no-color", "--show-notes", FORMAT, &id, "--"])?.output()
}

/// Fails if `git log` would, because of its settings for example.  `git show` reads the same ones,
/// and does not even look for the files of the commit if it has to show none.
fn start_check() -> Result<Git, Error> {
    Git::start("show", &["--max-count=0", "--encoding=UTF-8", "--date=raw", "--parents", "--no-color", "--show-notes", FORMAT, "HEAD", "--"])
}

fn is_true(value: Option<&str>) -> bool {
    value.is_none_or(|value| matches!(value.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"))
}

fn is_false(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "false" | "no" | "off" | "0" | ""))
}

/// The last value of each setting; `None` for one without `=`.
fn parse_settings(output: &[u8]) -> BTreeMap<String, Option<String>> {
    let settings = output.split(|&c| c == 0).filter(|setting| !setting.is_empty()).map(|setting| {
        let setting = String::from_utf8_lossy(setting);
        match setting.split_once('\n') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (setting.into_owned(), None),
        }
    });
    settings.collect()
}

fn check_settings(settings: &BTreeMap<String, Option<String>>) -> Result<(), Error> {
    let unsupported = |name: &str| name.starts_with("notes.") || UNSUPPORTED_SETTINGS.contains(&name);

    if let Some(name) = settings.keys().find(|name| unsupported(name)) {
        return Err(format!("the setting {name}").into());
    }
    match settings.get("log.showsignature") {
        Some(value) if !is_false(value.as_deref()) => Err("the setting log.showSignature".into()),
        _ => Ok(()),
    }
}

/// `mailmap.file` as git reads it, from the top directory of the work tree.
fn mailmap_file(settings: &BTreeMap<String, Option<String>>, worktree: &Path) -> Result<Option<PathBuf>, Error> {
    let Some(Some(value)) = settings.get("mailmap.file") else { return Ok(None) };

    if value.contains(char::REPLACEMENT_CHARACTER) || value.starts_with([':', '%']) {
        return Err("the setting mailmap.file".into());
    }
    let path = match value.strip_prefix('~') {
        Some(rest) => match (rest.strip_prefix('/'), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => Path::new(&home).join(rest),
            _ => return Err("the setting mailmap.file".into()),
        },
        None => worktree.join(value),
    };
    Ok((!value.is_empty()).then_some(path))
}

/// The object directories in `$GIT_ALTERNATE_OBJECT_DIRECTORIES`, which git searches first, and
/// those that the repository names itself.
fn alternates(objects: &Path) -> Result<Vec<PathBuf>, Error> {
    let current = std::env::current_dir()?;
    let variable = std::env::var_os("GIT_ALTERNATE_OBJECT_DIRECTORIES").unwrap_or_default();
    let mut directories = Vec::new();

    for directory in variable.as_bytes().split(|&c| c == b':').filter(|directory| !directory.is_empty()) {
        if directory.starts_with(b"\"") {
            return Err("quotes in GIT_ALTERNATE_OBJECT_DIRECTORIES".into());
        }
        let directory = Path::new(OsStr::from_bytes(directory));
        if !directory.is_absolute() {
            return Err("a relative path in GIT_ALTERNATE_OBJECT_DIRECTORIES".into());
        }
        if directory.is_dir() {
            directories.push(directory.to_path_buf());
            directories.extend(gix_odb::alternate::resolve(directory.to_path_buf(), &current).map_err(|error| error.to_string())?);
        }
    }
    directories.extend(gix_odb::alternate::resolve(objects.to_path_buf(), &current).map_err(|error| error.to_string())?);
    Ok(directories)
}

struct Place {
    worktree: PathBuf,
    objects: PathBuf,
    tip: ObjectId,
}

fn start_finding_place() -> Result<Git, Error> {
    Git::start("rev-parse", &[
        "--path-format=absolute", "--show-object-format", "--is-shallow-repository", "--is-inside-work-tree", "--show-toplevel",
        "--git-path", "objects", "--git-path", "info/grafts", "HEAD^{commit}", "--glob=refs/notes", "--glob=refs/replace",
    ])
}

fn parse_place(output: &[u8]) -> Result<Place, Error> {
    let lines: Vec<&[u8]> = output.split(|&c| c == b'\n').collect();
    let path = |line: &[u8]| PathBuf::from(OsStr::from_bytes(line));

    /* The output ends with a newline.  Newlines in the paths make more lines, too. */
    let [format, shallow, inside, worktree, objects, grafts, tip, b""] = lines[..] else {
        return Err("notes, replaced objects, or a path with a newline".into());
    };
    if format != b"sha1" {
        return Err("the object format".into());
    }
    if shallow != b"false" {
        return Err("a shallow history".into());
    }
    if inside != b"true" {
        return Err("a directory outside of the work tree".into());
    }
    if path(grafts).symlink_metadata().is_ok() {
        return Err("grafts".into());
    }
    Ok(Place { worktree: path(worktree), objects: path(objects), tip: ObjectId::from_hex(tip).map_err(|error| error.to_string())? })
}

impl Repository {
    /// Fails if git cannot read it, or if the reader does not support it.
    pub fn open() -> Result<Repository, Error> {
        if let Some(name) = UNSUPPORTED_ENVIRONMENT.iter().find(|name| std::env::var_os(name).is_some()) {
            return Err(format!("the variable {name}").into());
        }

        let check = start_check()?;
        let place = start_finding_place()?;
        let settings = Git::start("config", &["--list", "-z"])?;
        let (place, settings, checked) = (place.output(), settings.output(), check.output());
        let (place, settings) = (parse_place(&place?)?, parse_settings(&settings?));
        checked?;

        check_settings(&settings)?;
        let mut object_directories = vec![place.objects];
        object_directories.extend(alternates(&object_directories[0])?);

        Ok(Repository {
            mailmap_file: mailmap_file(&settings, &place.worktree)?,
            worktree: place.worktree,
            object_directories,
            tip: place.tip,
            may_have_commit_graph: settings.get("core.commitgraph").is_none_or(|value| is_true(value.as_deref())),
        })
    }
}
