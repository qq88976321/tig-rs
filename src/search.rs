//! search.c / search.h — searching in views.

use crate::request::Request;
use crate::view::V;

pub fn reset_search(view: V) {
    todo!("reset_search")
}

pub fn search_view(view: V, request: Request) {
    todo!("search_view")
}

pub fn find_next(view: V, request: Request) {
    todo!("find_next")
}

pub fn find_merge(view: V, request: Request) {
    todo!("find_merge")
}

/// C `grep_text(view, text)`: does any of the strings match the view's search regex
/// (C: NULL terminated array of strings).
pub fn grep_text(view: V, text: &[&[u8]]) -> bool {
    todo!("grep_text")
}
