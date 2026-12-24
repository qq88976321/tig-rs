//! ui.c / ui.h — the file finder.

use crate::string::BString;

/// C `open_file_finder(commit)`: let the user pick a file of `commit`; `None` when
/// cancelled.
pub fn open_file_finder(commit: &[u8]) -> Option<BString> {
    todo!("open_file_finder")
}
