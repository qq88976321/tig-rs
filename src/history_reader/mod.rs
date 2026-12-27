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

//! `set history-reader = builtin`: read the history for the main view without `git log`.
//!
//! The reader prints what
//!
//! ```text
//! git log --encoding=UTF-8 --topo-order --date=raw --parents --no-color --show-notes \
//!     --pretty=format:<the format of the main view> --
//! ```
//!
//! prints for `HEAD`, in less time and memory, as it reads the objects in several threads.  What
//! it may not be able to reproduce it leaves to git: the whole history, or single commits with
//! unusual contents.  `test/history-reader/SPEC.md` says what it has to do.
//!
//! It is a process of its own, which tig-rs starts instead of git and reads in the same way.  So
//! whatever happens to it, tig-rs is still there to load the history with git.

pub mod commit;
mod commit_graph;
mod history;
pub mod mailmap;
mod objects;
mod repository;

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Mutex;

use crate::argv::Argv;
use crate::options::opt;
use crate::string::cstr;
use crate::types::HistoryReader;
use commit_graph::IndexFiles;
use history::History;
use mailmap::Mailmap;
use objects::Objects;
use repository::{show_commit, Repository};

type Error = Box<dyn std::error::Error + Send + Sync>;

/// The first argument of tig-rs when it runs itself as the reader.
pub const READER_ARGUMENT: &str = "--history-reader";

/// Nothing was printed: git has to do it.
const EXIT_UNSUPPORTED: i32 = 3;
/// Something was printed, but not everything.
const EXIT_FAILED: i32 = 4;

const MAX_JOBS: usize = 8;

/// The first screenful is there sooner without starting threads for it.
const WITHOUT_THREADS: usize = 64;

/// Commits per piece of work: few at first, to have something to show soon.
const FIRST_CHUNK: usize = 64;
const CHUNK: usize = 2048;

const FORMAT: &str = "--pretty=format:commit %m %H %P%x00%aN <%aE> %ad%x00%cN <%cE> %cd%x00%s%x00%N%x03";
/// The only command line that is supported, in any order.
const ARGUMENTS: [&str; 8] =
    ["--encoding=UTF-8", "--topo-order", "--date=raw", "--parents", "--no-color", "--show-notes", FORMAT, "--"];

static OUTPUT_HAS_BEGUN: AtomicBool = AtomicBool::new(false);

fn first_line(text: &[u8]) -> String {
    String::from_utf8_lossy(text.split(|&c| c == b'\n').next().unwrap_or_default()).into_owned()
}

/// Whether the reader knows the arguments that follow `git log`.
pub fn supports_arguments<S: AsRef<[u8]>>(arguments: &[S]) -> bool {
    let is_known = |argument: &[u8]| argument == b"HEAD" || ARGUMENTS.iter().any(|known| known.as_bytes() == argument);

    arguments.iter().all(|argument| is_known(argument.as_ref()))
        && ARGUMENTS.iter().all(|known| arguments.iter().any(|argument| argument.as_ref() == known.as_bytes()))
        && arguments.iter().position(|argument| argument.as_ref() == b"--") == Some(arguments.len() - 1)
}

fn format_commits(objects: &Objects, history: &History, mailmap: &Mailmap, commits: &[u32]) -> Result<Vec<u8>, Error> {
    let mut text = Vec::with_capacity(commits.len() * 300);
    for &commit in commits {
        let id = history.id(commit);
        if id != history.tip_id() {
            text.push(b'\n');
        }
        let read;
        let data = match history.first_data.get(&id) {
            Some(data) => data,
            None => {
                read = objects.read_commit(id)?;
                &read
            }
        };
        let parents = commit::parse_parents(data)?;
        if !history.has_parents(commit, &parents)? {
            return Err(format!("the commit-graph has other parents for {id}").into());
        }
        /* Some versions of git end there.  Without the commit-graph all have been read before. */
        if history.has_commit_graph() {
            if let Some(missing) = parents.iter().find(|&&parent| !objects.has(parent)) {
                return Err(format!("{missing} is missing").into());
            }
        }
        let before = text.len();
        if !commit::format(&mut text, id, data, mailmap) {
            text.truncate(before);
            text.extend(show_commit(id)?);
        }
    }
    Ok(text)
}

type Text = Result<Vec<u8>, Error>;

/// Print the history.
fn print(objects: &Objects, history: &History, mailmap: &Mailmap, jobs: usize) -> Result<(), Error> {
    let (work_sender, work) = sync_channel::<(Vec<u32>, SyncSender<Text>)>(jobs);
    /* The texts in the order of the history; bounded, not to run ahead of a slow reader. */
    let (text_sender, texts) = sync_channel::<Receiver<Text>>(2 * jobs);
    let work = &Mutex::new(work);

    let format_work = move |objects: Objects| {
        loop {
            let received = work.lock().unwrap().recv();
            let Ok((commits, text)) = received else { break };
            let _ = text.send(format_commits(&objects, history, mailmap, &commits));
        }
    };
    let write_texts = move || -> Result<(), Error> {
        for text in texts {
            write_or_exit(&text.recv()??);
        }
        Ok(())
    };

    std::thread::scope(|scope| {
        let (mut total, mut size, mut commits) = (0, FIRST_CHUNK, Vec::new());
        let (mut write_texts, mut writer, mut failed) = (Some(write_texts), None, None);
        let submit = move |commits: Vec<u32>| {
            let (sender, text) = sync_channel(1);
            text_sender.send(text).is_ok() && work_sender.send((commits, sender)).is_ok()
        };

        history.for_each_in_topological_order(|commit| {
            total += 1;
            if total <= WITHOUT_THREADS {
                return match format_commits(objects, history, mailmap, &[commit]) {
                    Ok(text) => {
                        write_or_exit(&text);
                        true
                    }
                    Err(error) => {
                        failed = Some(error);
                        false
                    }
                };
            }
            if let Some(write_texts) = write_texts.take() {
                writer = Some(scope.spawn(write_texts));
                for _ in 0..jobs {
                    let objects = objects.clone();
                    scope.spawn(move || format_work(objects));
                }
            }
            commits.push(commit);
            if commits.len() < size {
                return true;
            }
            size = (size * 2).min(CHUNK);
            submit(std::mem::take(&mut commits))
        })?;
        if let Some(error) = failed {
            return Err(error);
        }
        if writer.is_some() {
            submit(commits);
        }
        drop(submit); // ends the threads
        writer.map_or(Ok(()), |writer| writer.join().unwrap())
    })
}

fn write_or_exit(text: &[u8]) {
    OUTPUT_HAS_BEGUN.store(true, Ordering::Relaxed);
    let mut out = std::io::stdout().lock();
    if let Err(error) = out.write_all(text).and_then(|()| out.flush()) {
        /* Nobody is interested in the rest, e.g. because the view was closed. */
        std::process::exit(if error.kind() == std::io::ErrorKind::BrokenPipe { 0 } else { EXIT_FAILED });
    }
}

fn print_history() -> Result<(), Error> {
    let jobs = std::thread::available_parallelism().map_or(1, usize::from).min(MAX_JOBS);
    let repository = Repository::open()?;
    let objects = Objects::open(&repository)?;
    let mailmap = Mailmap::load(&repository)?;
    let files = IndexFiles::find(&repository)?;

    if files.are_small() {
        files.check()?;
        return print(&objects, &History::load(&repository, &files, &objects, jobs)?, &mailmap, jobs);
    }
    std::thread::scope(|scope| {
        let checked = scope.spawn(|| files.check());
        print(&objects, &History::load(&repository, &files, &objects, jobs)?, &mailmap, jobs)?;
        checked.join().unwrap()
    })
}

/// Print what `git log ARGUMENTS...` prints, or fail with the exit status of the reader.
pub fn run(arguments: &[OsString]) -> i32 {
    use std::os::unix::ffi::OsStrExt;

    let arguments: Vec<&[u8]> = arguments.iter().map(|argument| argument.as_bytes()).collect();
    let result = if supports_arguments(&arguments) { print_history() } else { Err("the arguments".into()) };
    let Err(error) = result else { return 0 };
    let has_begun = OUTPUT_HAS_BEGUN.load(Ordering::Relaxed);

    eprintln!("history-reader: {}: {}", if has_begun { "failed" } else { "not supported" }, first_line(error.to_string().as_bytes()));
    if has_begun { EXIT_FAILED } else { EXIT_UNSUPPORTED }
}

/// Like [`run`], but become `git log` if nothing has been printed.
pub fn run_or_git(arguments: &[OsString]) -> i32 {
    let status = run(arguments);

    if status == EXIT_UNSUPPORTED {
        let error = std::process::Command::new("git").arg("log").args(arguments).exec();
        eprintln!("git log: {error}");
    }
    status
}

/// With `history-reader = builtin`, turn a `git log` command line that the reader supports into
/// one that runs the reader.
pub fn use_reader(argv: &mut Argv) -> bool {
    let is_supported = opt().history_reader == HistoryReader::BUILTIN
        && matches!(argv.get(..2), Some([git, log]) if cstr(git) == b"git" && cstr(log) == b"log")
        && supports_arguments(&argv[2..].iter().map(|argument| cstr(argument)).collect::<Vec<_>>());

    let Some(executable) = is_supported.then(crate::platform::own_executable).flatten() else {
        return false;
    };
    argv[0] = executable;
    argv[1] = READER_ARGUMENT.as_bytes().to_vec();
    true
}

/// Whether there is no point in loading the history again after the reader, or git in its place,
/// has ended like this: everything was printed, or git has failed.
pub fn is_final(status: ExitStatus) -> bool {
    matches!(status.code(), Some(0 | 1 | 128..))
}
