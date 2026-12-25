// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: ported from C to Rust for tig-rs by qq88976321, 2026-12-25.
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

//! help.c / help.h — the help view.

use crate::draw::{draw_field, draw_text, ALIGN_LEFT, ALIGN_RIGHT};
use crate::keys::{
    foreach_key, get_run_request, update_keymap_visibility, Keymap, KeymapRef, RunRequest,
};
use crate::line::{LineType, LINE_DEFAULT, LINE_HEADER, LINE_HELP_ACTION, LINE_HELP_GROUP, LINE_HELP_TOGGLE, LINE_SECTION};
use crate::prompt::MenuItem;
use crate::request::{Request, RequestInfo, REQ_ENTER, REQ_NONE, REQ_REFRESH, REQ_RUN_REQUESTS};
use crate::search::grep_text;
use crate::tig::TOGGLE_MENU_ITEMS;
use crate::types::{enum_name, ViewColumnType};
use crate::util::{Global, StatusCode, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::view::*;

/// `collapse_expand_names`
static COLLAPSE_EXPAND_NAMES: [&str; 2] = ["Collapse all", "Expand all"];

/// `static struct keymap collapse_expand_keymap`
static COLLAPSE_EXPAND_KEYMAP: Global<Keymap> = Global::new(Keymap::new(COLLAPSE_EXPAND_NAMES[0]));

/// `static struct keymap toggle_menu_keymap`
static TOGGLE_MENU_KEYMAP: Global<Keymap> = Global::new(Keymap::new("toggle"));

/// `&collapse_expand_keymap`
#[inline]
fn collapse_expand_keymap() -> KeymapRef {
    KeymapRef(COLLAPSE_EXPAND_KEYMAP.as_ptr())
}

/// `&toggle_menu_keymap`
#[inline]
fn toggle_menu_keymap() -> KeymapRef {
    KeymapRef(TOGGLE_MENU_KEYMAP.as_ptr())
}

/*
 * Help backend
 */

/// `struct help_state`: the help view's private state.
#[derive(Debug, Default)]
pub struct HelpState {
    pub keys_width: i32,
    pub name_width: i32,
}

/// `help.item`: C `union { struct keymap *keymap; struct menu_item *menu; }`.
#[derive(Clone, Copy)]
enum HelpItem {
    /// `NULL`
    None,
    Keymap(KeymapRef),
    Menu(&'static MenuItem),
}

/// `help.data`: C `union { const char *text; const struct request_info *req_info; }`.
#[derive(Clone, Copy)]
enum HelpData {
    /// `NULL`
    None,
    Text(&'static str),
    ReqInfo(&'static RequestInfo),
}

/// `struct help`: the row type of the help view.
#[derive(Clone, Copy)]
struct Help {
    request: Request,
    /// `const char *key`: the key string, cached in the row store's text arena when the
    /// line is added.
    key: TextRef,
    item: HelpItem,
    data: HelpData,
}

impl Help {
    /// `help->data.text`
    #[inline]
    fn text(&self) -> &'static str {
        match self.data {
            HelpData::Text(text) => text,
            _ => "",
        }
    }
}

/// `help_ops`
pub static HELP_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_NO_GIT_DIR.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<HelpState>),
    open: help_open,
    read: None,
    draw: help_draw,
    request: help_request,
    grep: help_grep,
    select: help_select,
    done: None,
    column_bits: 0,
    get_column_data: None,
};

/// `DEFINE_VIEW(help)`: `struct view help_view`.
pub static HELP_VIEW: Global<View> = Global::new(View::new("help", &HELP_OPS));

/// `&help_view`
#[inline]
pub fn help_view() -> V {
    V::from_global(&HELP_VIEW)
}

/// `open_help_view(prev, flags)`
#[inline(never)]
pub fn open_help_view(prev: Option<V>, mut flags: OpenFlags) {
    let prev_view = prev.expect("open_help_view: no previous view");
    if update_keymap_visibility(prev_view.name.as_bytes()) {
        flags |= OPEN_RELOAD;
    }
    open_view(prev, help_view(), flags);
}

/// `help_ops.draw`: Draw one line.
fn help_draw(view: V, line: usize, lineno: u32) -> bool {
    let help = *view.row::<Help>(line);
    let type_ = view.line[line].type_;
    let state = view.private::<HelpState>();

    match help.item {
        HelpItem::Keymap(keymap) if type_ == LINE_SECTION => {
            draw_formatted!(
                view,
                type_,
                "[%c] %s %s",
                if keymap.hidden { '+' } else { '-' },
                keymap.name,
                if keymap == collapse_expand_keymap() { "sections" } else { "bindings" }
            );
        }

        _ if type_ == LINE_HELP_GROUP => {
            draw_text(view, type_, help.text().as_bytes());
        }

        HelpItem::None => {
            draw_text(view, type_, help.text().as_bytes());
        }

        HelpItem::Menu(item) => {
            /* C: `line->type == LINE_HELP_TOGGLE` */
            let key = bformat!("%c", item.hotkey);

            if draw_field(view, LINE_DEFAULT, Some(&key), state.keys_width + 2, ALIGN_RIGHT, false) {
                return true;
            }

            if draw_field(view, LINE_HELP_ACTION, Some(item.data.as_bytes()), state.name_width, ALIGN_LEFT, false) {
                return true;
            }

            draw_formatted!(view, LINE_DEFAULT, "Toggle %s", item.text);
        }

        HelpItem::Keymap(keymap) if help.request > REQ_RUN_REQUESTS => {
            let Some(req) = get_run_request(help.request) else {
                return true;
            };
            let key = help_key(view, &help);
            let name = req.name();

            if draw_field(view, LINE_DEFAULT, Some(key), state.keys_width + 2, ALIGN_RIGHT, false) {
                return true;
            }

            if let Some(text) = req.help() {
                /* If there is req->help text to draw, then first draw req->name as a fixed-width field */
                if draw_field(view, LINE_HELP_ACTION, Some(&name), state.name_width, ALIGN_LEFT, false) {
                    return true;
                }
                draw_text(view, LINE_DEFAULT, text);
            } else {
                /* Else just draw req->name as free-form text */
                draw_text(view, LINE_HELP_ACTION, &name);
            }
        }

        HelpItem::Keymap(_) => {
            let HelpData::ReqInfo(req_info) = help.data else {
                return true;
            };
            let key = help_key(view, &help);

            if draw_field(view, LINE_DEFAULT, Some(key), state.keys_width + 2, ALIGN_RIGHT, false) {
                return true;
            }

            if !req_info.help.is_empty() {
                /* If there is req_info->help text to draw, then first draw req_info->name as a fixed-width field */
                if draw_field(view, LINE_HELP_ACTION, Some(&enum_name(req_info.name)), state.name_width, ALIGN_LEFT, false) {
                    return true;
                }
                draw_text(view, LINE_DEFAULT, req_info.help.as_bytes());
            } else {
                /* Else just draw req_info->name as free-form text */
                draw_text(view, LINE_HELP_ACTION, &enum_name(req_info.name));
            }
        }
    }

    true
}

/// `help_ops.grep`: Search for the view regex in a line.
fn help_grep(view: V, line: usize) -> bool {
    let help = *view.row::<Help>(line);
    let type_ = view.line[line].type_;

    match help.item {
        HelpItem::Keymap(keymap) if type_ == LINE_SECTION => {
            let text: [&[u8]; 1] = [keymap.name.as_bytes()];

            grep_text(view, &text)
        }

        _ if type_ == LINE_HELP_GROUP => {
            let text: [&[u8]; 1] = [help.text().as_bytes()];

            grep_text(view, &text)
        }

        HelpItem::None => {
            let text: [&[u8]; 1] = [help.text().as_bytes()];

            grep_text(view, &text)
        }

        HelpItem::Menu(item) => {
            /* C: `line->type == LINE_HELP_TOGGLE` */
            let key = bformat!("%c", item.hotkey);
            let text: [&[u8]; 4] = [&key, item.data.as_bytes(), b"Toggle", item.text.as_bytes()];

            grep_text(view, &text)
        }

        HelpItem::Keymap(keymap) if help.request > REQ_RUN_REQUESTS => {
            let Some(req) = get_run_request(help.request) else {
                return false;
            };
            let key = help_key(view, &help);
            let name = req.name();
            let text: [&[u8]; 3] = [key, &name, req.help().unwrap_or(b"")];

            grep_text(view, &text)
        }

        HelpItem::Keymap(_) => {
            let HelpData::ReqInfo(req_info) = help.data else {
                return false;
            };
            let key = help_key(view, &help);
            let name = enum_name(req_info.name);
            let text: [&[u8]; 3] = [key, &name, req_info.help.as_bytes()];

            grep_text(view, &text)
        }
    }
}

/// `struct help_request_iterator`
struct HelpRequestIterator {
    view: V,
    keymap: Option<KeymapRef>,
}

/// C `add_help_line(view, &help, keymap, type)`; returns the line index.
fn add_help_line(view: V, item: HelpItem, type_: LineType) -> Option<usize> {
    add_line_alloc(view, Help { request: Request(0), key: TextRef::default(), item, data: HelpData::None }, type_, false)
}

/// `help->key`: the key string cached by [`help_keys_visitor`].
#[inline(always)]
fn help_key(view: V, help: &Help) -> &'static [u8] {
    crate::util::detach(view.rows::<Help>().text(help.key))
}

fn help_keys_visitor(
    iterator: &mut HelpRequestIterator,
    group: Option<&'static str>,
    keymap: KeymapRef,
    request: Request,
    key: &[u8],
    req_info: Option<&'static RequestInfo>,
    run_req: Option<&RunRequest>,
) -> bool {
    let view = iterator.view;
    let state = view.private::<HelpState>();

    if iterator.keymap != Some(keymap) {
        iterator.keymap = Some(keymap);
        if add_help_line(view, HelpItem::Keymap(keymap), LINE_SECTION).is_none() {
            return false;
        }
    }

    if keymap.hidden {
        return true;
    }

    if let Some(group) = group {
        let Some(line) = add_help_line(view, HelpItem::Keymap(keymap), LINE_HELP_GROUP) else {
            return false;
        };
        view.row::<Help>(line).data = HelpData::Text(group);
    }

    let Some(line) = add_help_line(view, HelpItem::Keymap(keymap), LINE_DEFAULT) else {
        return false;
    };
    state.keys_width = state.keys_width.max(key.len() as i32);
    /* Since the key string is available, cache it for when help lines need to be drawn */
    let key = view.rows::<Help>().add_text(key);
    let help = view.row::<Help>(line);

    help.key = key;
    help.request = request;

    if let Some(req_info) = req_info {
        help.data = HelpData::ReqInfo(req_info);
        /* Include req_info->name in the MAX calculation but only if there is help text */
        if !req_info.help.is_empty() {
            state.name_width = state.name_width.max(enum_name(req_info.name).len() as i32);
        }
    }

    if let Some(run_req) = run_req {
        /* Include run_req->name in the MAX calculation but only if there is help text */
        if run_req.help().is_some() {
            state.name_width = state.name_width.max(run_req.name().len() as i32);
        }
    }

    true
}

fn help_collapse_expand_keys_visitor(iterator: &mut HelpRequestIterator, mut keymap: KeymapRef) -> bool {
    if iterator.keymap != Some(keymap) {
        iterator.keymap = Some(keymap);
        keymap.hidden = collapse_expand_keymap().hidden;
    }

    true
}

/// `help_ops.open`: Open and read in all view content.
fn help_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut iterator = HelpRequestIterator { view, keymap: None };

    reset_view(view);

    let Some(line) = add_help_line(view, HelpItem::None, LINE_HEADER) else {
        return ERROR_OUT_OF_MEMORY;
    };
    view.row::<Help>(line).data = HelpData::Text("Quick reference for tig keybindings:");

    if add_help_line(view, HelpItem::Keymap(collapse_expand_keymap()), LINE_SECTION).is_none() {
        return ERROR_OUT_OF_MEMORY;
    }

    let Some(line) = add_help_line(view, HelpItem::None, LINE_DEFAULT) else {
        return ERROR_OUT_OF_MEMORY;
    };
    view.row::<Help>(line).data = HelpData::Text("");

    if !foreach_key(
        &mut |group, keymap, request, key, req_info, run_req| {
            help_keys_visitor(&mut iterator, group, keymap, request, key, req_info, run_req)
        },
        true,
    ) {
        return error!("Failed to render key bindings");
    }

    if add_help_line(view, HelpItem::Keymap(toggle_menu_keymap()), LINE_SECTION).is_none() {
        return ERROR_OUT_OF_MEMORY;
    }
    if !toggle_menu_keymap().hidden {
        let state = view.private::<HelpState>();

        let Some(line) = add_help_line(view, HelpItem::None, LINE_HELP_GROUP) else {
            return ERROR_OUT_OF_MEMORY;
        };
        view.row::<Help>(line).data = HelpData::Text("Toggle keys (enter: o <key>):");

        for item in TOGGLE_MENU_ITEMS.iter() {
            state.name_width = state.name_width.max(item.data.len() as i32);
            if add_help_line(view, HelpItem::Menu(item), LINE_HELP_TOGGLE).is_none() {
                return ERROR_OUT_OF_MEMORY;
            }
        }
    }

    SUCCESS
}

/// `help_ops.request`: Handle a request for the selected line.
fn help_request(view: V, request: Request, line: usize) -> Request {
    match request {
        REQ_ENTER => {
            if view.line[line].type_ == LINE_SECTION {
                if let HelpItem::Keymap(mut keymap) = view.row::<Help>(line).item {
                    keymap.hidden = !keymap.hidden;
                    if keymap == collapse_expand_keymap() {
                        let mut iterator = HelpRequestIterator { view, keymap: None };

                        collapse_expand_keymap().get().name = COLLAPSE_EXPAND_NAMES[keymap.hidden as usize];
                        foreach_key(
                            &mut |group, keymap, request, key, req_info, run_req| {
                                help_collapse_expand_keys_visitor(&mut iterator, keymap)
                            },
                            true,
                        );
                        toggle_menu_keymap().get().hidden = keymap.hidden;
                    }
                }
                refresh_view(view);
            }
            REQ_NONE
        }

        REQ_REFRESH => {
            refresh_view(view);
            REQ_NONE
        }

        _ => request,
    }
}

/// `help_ops.select`: Select a line.
fn help_select(view: V, line: usize) {}
