//! prompt.c / prompt.h — status line prompts and the `:` command line.

use crate::keys::{Key, RunRequest};
use crate::request::Request;
use crate::string::BString;
use crate::view::V;

/// `enum input_status`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputStatus {
    INPUT_OK,
    INPUT_SKIP,
    INPUT_DELETE,
    INPUT_STOP,
    INPUT_CANCEL,
}
pub use InputStatus::*;

/// `struct menu_item`.  Menus are slices (no `{ 0 }` terminator entry).
#[derive(Clone, Copy, Debug)]
pub struct MenuItem {
    pub hotkey: i32,
    pub text: &'static str,
    /// C `void *data`: only ever a string (the option name of the toggle menu).
    pub data: &'static str,
}

/// `input_handler`: called for every key press.  C passes state through `input->data`
/// (`void *`); here the handler is a closure that captures its state instead.
pub type InputHandler<'a> = &'a mut dyn FnMut(&mut Input, &Key) -> InputStatus;

/// `struct input` (without `handler` and `data`, see [`InputHandler`]).
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub allow_empty: bool,
    /// `char buf[SIZEOF_STR]`: the text typed so far (keep to `SIZEOF_STR - 1` bytes).
    pub buf: BString,
    /// `char context[SIZEOF_STR]`: text shown right aligned in the status line.
    pub context: BString,
}

pub fn prompt_default_handler(input: &mut Input, key: &Key) -> InputStatus {
    todo!("prompt_default_handler")
}

/// C `read_prompt_incremental(prompt, edit_mode, allow_empty, handler, data)`.  Returns the
/// input (C: pointer to the static input buffer), `None` when cancelled.
pub fn read_prompt_incremental(prompt: &[u8], edit_mode: bool, allow_empty: bool, handler: InputHandler<'_>) -> Option<BString> {
    todo!("read_prompt_incremental")
}

pub fn read_prompt(prompt: &[u8]) -> Option<BString> {
    todo!("read_prompt")
}

pub fn prompt_init() {
    todo!("prompt_init")
}

pub fn prompt_yesno(prompt: &[u8]) -> bool {
    todo!("prompt_yesno")
}

/// C `prompt_menu(prompt, items, &selected)`.
pub fn prompt_menu(prompt: &[u8], items: &[MenuItem], selected: &mut i32) -> bool {
    todo!("prompt_menu")
}

/// C `run_prompt_command(view, argv)`; `view` may be `None` (C `NULL`, e.g. commands from
/// the command line `+<cmd>` before any view is open).
pub fn run_prompt_command<S: AsRef<[u8]>>(view: Option<V>, argv: &[S]) -> Request {
    todo!("run_prompt_command")
}

pub fn open_prompt(view: V) -> Request {
    todo!("open_prompt")
}

pub fn exec_run_request(view: V, req: &mut RunRequest) -> Request {
    todo!("exec_run_request")
}
